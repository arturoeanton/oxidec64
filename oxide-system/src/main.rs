//! # OxideC64 - Main Application Entry Point
//!
//! This crate serves as the orchestrator for the entire emulator. It:
//! 1. Parses command-line arguments (ROM paths).
//! 2. Assembles the hardware components (CPU, VIC-II, CIA, Memory).
//! 3. Implements the main execution loop (timing and frame synchronization).
//! 4. Handles PRG file loading and auto-execution "hacks".

use clap::Parser;
use log::{error, info};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

// C64 hardware components
use oxide_cpu::{Mos6502, Mos6510};
use oxide_mem::C64Memory;
use oxide_vic::VicII;
use oxide_video::{run_loop, EmulatorCore, VideoConfig};
use winit::event::VirtualKeyCode;

/// Global frame counter for diagnostics (thread-safe).
static FRAME_COUNT: AtomicU64 = AtomicU64::new(0);

/// Command-Line Arguments for the Emulator
#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Path to the KERNAL ROM (8KB). Essential for system OS and I/O.
    #[arg(short, long, default_value = "roms/kernal.bin")]
    kernal: PathBuf,

    /// Path to the BASIC V2 ROM (8KB). The default runtime environment.
    #[arg(short, long, default_value = "roms/basic.bin")]
    basic: PathBuf,

    /// Path to the CHARGEN ROM (4KB). Contains the character glyph definitions.
    #[arg(short, long, default_value = "roms/chargen.bin")]
    chargen: PathBuf,
}

/// The "Motherboard" structure that integrates all hardware components.
struct OxideC64 {
    /// The MOS 6510 CPU (a 6502 variant with an on-chip I/O port).
    cpu: Mos6502<Mos6510>,
    /// The unified memory system, which also owns the VIC-II and CIA chips.
    mem: C64Memory,
}

impl OxideC64 {
    /// Assemble the Commodore 64 from its constituent parts.
    fn new(kernal: &[u8], basic: &[u8], chargen: &[u8]) -> Self {
        // 1. Initialize the Graphics Chip
        let vic = VicII::new();

        // 2. Initialize Memory (which acts as the system bus manager)
        let mut mem = C64Memory::new(vic);
        mem.load_roms(kernal, basic, chargen);

        // 3. Initialize the CPU with the C64-specific 6510 I/O port handler
        let port_6510 = Mos6510::new();
        let mut cpu = Mos6502::new(port_6510);

        // 4. Perform the hardware power-on RESET sequence
        cpu.reset(&mut mem);

        OxideC64 { cpu, mem }
    }

    /// Execute instructions until a full video frame is completed.
    ///
    /// The timing is driven by the VIC-II chip's raster counters.
    /// This method runs the CPU/VIC/CIA in lockstep until the VIC flags
    /// that a full frame (312 lines in PAL) has been rendered.
    fn run_frame(&mut self) {
        self.mem.vic.frame_complete = false;

        // --- Frame Debug Logging ---
        let count = FRAME_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
        // Log system state once per second (approx 50-60 frames)
        if count % 50 == 1 {
            let d011 = self.mem.vic.regs[0x11];
            let d016 = self.mem.vic.regs[0x16];
            let d018 = self.mem.vic.regs[0x18];
            let bank = self.mem.vic.bank;
            let cia2_pa = self.mem.cia2.port_a;

            let bmm = (d011 & 0x20) != 0; // Bitmap Mode
            let mcm = (d016 & 0x10) != 0; // Multicolor Mode
            let vm = ((d018 >> 4) & 0x0F) as u16;
            let cb = ((d018 >> 1) & 0x07) as u16;

            let effective_bank = 3 - bank;
            let video_matrix = effective_bank * 0x4000 + vm * 0x0400;
            let char_base = effective_bank * 0x4000 + cb * 0x0800;

            info!(
                "VIC Frame {}: CIA2=$DD00:{:02X} bank={} (Base addr: ${:04X})",
                count,
                cia2_pa,
                bank,
                effective_bank * 0x4000
            );
            info!(
                "  $D011:{:02X} $D016:{:02X} $D018:{:02X} BMM={} MCM={}",
                d011, d016, d018, bmm, mcm
            );
            info!(
                "  VideoMatrix=${:04X} CharBase=${:04X}",
                video_matrix, char_base
            );

            // Diagnostic: Dump first 16 bytes of the character base.
            // Useful for verifying custom font loading.
            let char_base_usize = char_base as usize;
            if char_base_usize + 16 <= self.mem.ram.len() {
                let bytes: Vec<u8> = (0..16).map(|i| self.mem.ram[char_base_usize + i]).collect();
                info!("  RAM[${:04X}]: {:02X?}", char_base, bytes);
            }
        }

        while !self.mem.vic.frame_complete {
            // 1. Capture the CPU cycle count before instruction execution
            let prev_cycles = self.cpu.cycles;

            // 2. Execute a single CPU instruction
            self.cpu.step(&mut self.mem);

            // 3. Determine how many hardware cycles elapsed
            let cycles_spent = self.cpu.cycles - prev_cycles;

            // 4. Update the VIC-II memory bank selection.
            // This MUST be checked frequently as CIA2 Port A can change at any time.
            let cia2_pa = self.mem.cia2.port_a;
            self.mem.vic.set_bank((cia2_pa & 0x03) as u16);

            // 5. Catch up the VIC-II to the current CPU time.
            // We provide a 'VicMemoryView' which implements the specific memory
            // mapping rules of the VIC chip (RAM vs CharROM).
            let vic_view = VicMemoryView {
                ram: &self.mem.ram,
                char_rom: &self.mem.char_rom,
                color_ram: &self.mem.color_ram,
                bank: self.mem.vic.bank,
            };
            self.mem.vic.step_with_bus(&vic_view, cycles_spent);

            // 6. Advance the CIA timers
            self.mem.cia1.step();
            self.mem.cia2.step();

            // 7. Handle Hardware Interrupts (IRQ)
            // Both the VIC-II and CIA 1 can pull the IRQ line low.
            if self.mem.vic.irq_request || self.mem.cia1.irq_pending() {
                self.cpu.irq(&mut self.mem);
            }
        }
    }
}

/// A specialized memory bus for the VIC-II chip.
///
/// The VIC-II has a different view of the C64 memory compared to the CPU.
/// Notably, it ignores most I/O mappings and sees the Character ROM
/// at specific addresses depending on the selected bank.
struct VicMemoryView<'a> {
    ram: &'a [u8; 64 * 1024],
    char_rom: &'a [u8; 4 * 1024],
    color_ram: &'a [u8; 1024],
    bank: u16,
}

impl<'a> oxide_vic::VicBus for VicMemoryView<'a> {
    /// Read a byte from the C64 memory map as seen by the VIC-II.
    fn vic_read(&self, addr: u16) -> u8 {
        let addr_in_bank = addr & 0x3FFF;

        // CIA2 $DD00 bits 0-1 control the 16KB bank selection.
        // %11 -> Bank 0 ($0000-$3FFF)
        // %10 -> Bank 1 ($4000-$7FFF)
        // %01 -> Bank 2 ($8000-$BFFF)
        // %00 -> Bank 3 ($C000-$FFFF)
        let effective_bank = 3 - self.bank;

        // The Character ROM is "hardwired" into the VIC's address space.
        // It appears at $1000-$1FFF relative to the start of the bank,
        // but ONLY when bank 0 or bank 2 is selected.
        if addr_in_bank >= 0x1000 && addr_in_bank < 0x2000 {
            if effective_bank == 0 || effective_bank == 2 {
                return self.char_rom[(addr_in_bank - 0x1000) as usize];
            }
        }

        self.ram[addr as usize]
    }

    /// Read color data from the dedicated 1KB x 4-bit Color RAM.
    fn vic_read_color(&self, addr: u16) -> u8 {
        self.color_ram[(addr & 0x3FF) as usize] & 0x0F
    }
}

// Integration with the `oxide-video` crate for windowing and input handlers.
impl EmulatorCore for OxideC64 {
    /// Render the current emulator state into the screen buffer.
    fn draw_frame(&mut self, frame: &mut [u8]) {
        // 1. Run the hardware simulation until one full frame is ready.
        self.run_frame();

        // 2. Transfer the internal VIC-II buffer to the platform-specific RGBA buffer.
        let vic_buffer = &self.mem.vic.frame_buffer;

        for (i, pixel) in frame.chunks_exact_mut(4).enumerate() {
            let color = vic_buffer[i];
            // VIC-II uses 0x00RRGGBB format; Pixels crate expects [R, G, B, A].
            let r = ((color >> 16) & 0xFF) as u8;
            let g = ((color >> 8) & 0xFF) as u8;
            let b = (color & 0xFF) as u8;

            pixel[0] = r;
            pixel[1] = g;
            pixel[2] = b;
            pixel[3] = 0xFF; // Solid alpha
        }
    }

    /// Handle keyboard input from the host OS.
    fn on_key(&mut self, key: VirtualKeyCode, pressed: bool) {
        // Special mapping: F12 triggers a hardware reset.
        if pressed && key == VirtualKeyCode::F12 {
            self.cpu.reset(&mut self.mem);
            info!("HARD RESET TRIGGERED");
            return;
        }

        // Delegate all other keys to CIA 1 for matrix scanning.
        self.mem.cia1.update_key(key, pressed);
    }

    /// Handle PRG files dropped onto the emulator window.
    ///
    /// This is a high-level orchestration of:
    /// 1. Reading the program binary.
    /// 2. Injecting it into C64 RAM at the specified load address.
    /// 3. Simulating keyboard input ("RUN" or "SYS") to auto-execute.
    fn on_drop_file(&mut self, path: std::path::PathBuf) {
        info!("Loading file: {:?}", path);

        if let Ok(bytes) = std::fs::read(&path) {
            if bytes.len() < 2 {
                log::warn!("File too short: Not a valid .PRG binary");
                return;
            }

            // 1. Extract the Load Address (First two bytes, Little Endian)
            // Example: $01 $08 -> $0801 (standard BASIC start)
            let load_addr = (bytes[1] as u16) << 8 | (bytes[0] as u16);
            let program_data = &bytes[2..];
            let end_addr = load_addr.wrapping_add(program_data.len() as u16);

            info!(
                "Injecting {} bytes into RAM at ${:04X}...",
                program_data.len(),
                load_addr
            );

            // 2. Direct Memory Access (DMA) injection into RAM
            for (i, &byte) in program_data.iter().enumerate() {
                let addr = load_addr.wrapping_add(i as u16);
                self.mem.ram[addr as usize] = byte;
            }

            // 3. Optional: Trigger auto-execution for common load addresses
            if load_addr == 0x0801 {
                // --- BASIC Auto-Run ---
                // Update BASIC end-of-program pointers at $2D-$2E
                self.mem.ram[0x2D] = (end_addr & 0xFF) as u8;
                self.mem.ram[0x2E] = ((end_addr >> 8) & 0xFF) as u8;

                // Inject "RUN" + [RETURN] into the KERNAL keyboard buffer ($0277)
                // PETSCII: R=82, U=85, N=78, Return=13
                self.mem.ram[0x0277] = 82; // R
                self.mem.ram[0x0278] = 85; // U
                self.mem.ram[0x0279] = 78; // N
                self.mem.ram[0x027A] = 13; // Return
                self.mem.ram[0xC6] = 4; // Set buffer length to 4

                info!("BASIC program injected. Autostart enqueued.");
            } else if load_addr == 0xC000 {
                // --- Machine Code Auto-Run ---
                // Inject "SYS 49152" + [RETURN] for programs starting at $C000
                // PETSCII: S=83, Y=89, S=83, [SPACE]=32, 4=52, 9=57, 1=49, 5=53, 2=50, Return=13
                let keys = [83, 89, 83, 32, 52, 57, 49, 53, 50, 13];
                for (i, &key) in keys.iter().enumerate() {
                    self.mem.ram[0x0277 + i] = key;
                }
                self.mem.ram[0xC6] = keys.len() as u8;

                info!("Machine code injected at $C000. 'SYS 49152' enqueued.");
            } else {
                info!(
                    "Binary loaded. Use 'SYS {}' to execute manually.",
                    load_addr
                );
            }
        } else {
            log::warn!("Failed to read PRG file from disk");
        }
    }
}

fn main() -> anyhow::Result<()> {
    // Initialize standard logger (configured via RUST_LOG env var)
    env_logger::init();

    // 1. Parse CLI Arguments
    let args = Args::parse();

    info!("Starting OxideC64 Emulator...");
    info!("KERNAL: {:?}", args.kernal);
    info!("BASIC:  {:?}", args.basic);

    // 2. Load System ROMs
    let kernal_data = fs::read(&args.kernal).map_err(|e| {
        error!("Could not read KERNAL at {:?}: {}", args.kernal, e);
        e
    })?;

    let basic_data = fs::read(&args.basic).map_err(|e| {
        error!("Could not read BASIC at {:?}: {}", args.basic, e);
        e
    })?;

    let chargen_data = fs::read(&args.chargen).map_err(|e| {
        error!("Could not read CHARGEN at {:?}: {}", args.chargen, e);
        e
    })?;

    // Validate ROM sizes (8KB for Kernal/Basic, 4KB for Chargen)
    if kernal_data.len() != 8192 || basic_data.len() != 8192 || chargen_data.len() != 4096 {
        panic!("Invalid ROM sizes detected. Kernal/Basic must be 8KB, Chargen 4KB.");
    }

    // 3. Initialize the hardware state
    let c64 = OxideC64::new(&kernal_data, &basic_data, &chargen_data);

    // 4. Configure Window and Video Output
    let config = VideoConfig {
        title: "OxideC64 - Rust Emulator Prototype".to_string(),
        width: 504,  // Total PAL width including borders
        height: 312, // Total PAL height
        scale: 2.0,  // Integer scaling factor
    };

    // 5. Start the Graphics and Event Loop
    // This call is blocking and manages the window lifecycle.
    run_loop(config, c64).map_err(|e| anyhow::anyhow!(e.to_string()))?;

    Ok(())
}
