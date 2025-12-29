//! # C64 Memory Management
//!
//! This module implements the Commodore 64's complex memory architecture.
//! The C64 has 64KB of RAM, but uses a sophisticated banking system to also
//! access 20KB of ROM and I/O chips at overlapping addresses.
//!
//! ## Memory Map Overview
//!
//! ```text
//! Address Range    Default Contents
//! $0000-$00FF      Zero Page (256 bytes, fast access)
//! $0100-$01FF      Stack (256 bytes, grows downward)
//! $0200-$03FF      System variables, screen pointers
//! $0400-$07FF      Screen memory (default location)
//! $0800-$9FFF      BASIC program area (38KB)
//! $A000-$BFFF      BASIC ROM / RAM
//! $C000-$CFFF      RAM (4KB)
//! $D000-$DFFF      I/O chips or Character ROM or RAM
//! $E000-$FFFF      KERNAL ROM / RAM
//! ```
//!
//! ## Bank Switching
//!
//! The CPU port at $01 controls what the CPU sees at various addresses:
//! - Bit 0 (LORAM): Controls BASIC ROM visibility at $A000-$BFFF
//! - Bit 1 (HIRAM): Controls KERNAL ROM visibility at $E000-$FFFF
//! - Bit 2 (CHAREN): Controls I/O vs Character ROM at $D000-$DFFF
//!
//! The VIC-II has a separate view of memory, always seeing RAM except
//! for Character ROM at specific bank locations.

use oxide_cpu::Bus;
use oxide_input::Cia;
use oxide_vic::{VicBus, VicII};

// ============================================================================
// MEMORY SIZE CONSTANTS
// ============================================================================

/// Total RAM size: 64 kilobytes (65536 bytes)
const RAM_SIZE: usize = 64 * 1024;

/// KERNAL ROM size: 8 kilobytes ($E000-$FFFF)
/// Contains the operating system, I/O routines, and interrupt handlers
const KERNAL_SIZE: usize = 8 * 1024;

/// BASIC ROM size: 8 kilobytes ($A000-$BFFF)
/// Contains the BASIC interpreter
const BASIC_SIZE: usize = 8 * 1024;

/// Character ROM size: 4 kilobytes
/// Contains 2 character sets (uppercase/graphics and lowercase/uppercase)
/// 256 characters × 8 bytes each × 2 sets = 4096 bytes
const CHAR_SIZE: usize = 4 * 1024;

/// Color RAM size: 1 kilobyte (1024 nybbles)
/// Each screen position has a 4-bit color value at $D800-$DBFF
const COLOR_RAM_SIZE: usize = 1024;

// ============================================================================
// MAIN MEMORY STRUCTURE
// ============================================================================

/// The C64's memory subsystem.
///
/// This structure encapsulates all memory and connected I/O chips.
/// The CPU accesses everything through this interface, and the memory
/// implementation handles the complex banking logic.
pub struct C64Memory {
    // -------------------------------------------------------------------------
    // Raw Storage
    // -------------------------------------------------------------------------
    /// 64KB of main RAM - the CPU can always write here, even when ROMs are visible
    pub ram: Box<[u8; RAM_SIZE]>,

    /// KERNAL ROM - operating system, loaded from "kernal.bin"
    pub kernal: Box<[u8; KERNAL_SIZE]>,

    /// BASIC ROM - interpreter, loaded from "basic.bin"
    pub basic: Box<[u8; BASIC_SIZE]>,

    /// Character ROM - font data, loaded from "chargen.bin"
    pub char_rom: Box<[u8; CHAR_SIZE]>,

    /// Color RAM - 4-bit values for each screen character position
    pub color_ram: Box<[u8; COLOR_RAM_SIZE]>,

    // -------------------------------------------------------------------------
    // Connected Chips
    // -------------------------------------------------------------------------
    /// VIC-II video chip - handles all graphics
    pub vic: VicII,

    /// CIA 1 ($DC00-$DCFF) - Keyboard matrix, Joystick port 2, Timer A/B
    pub cia1: Cia,

    /// CIA 2 ($DD00-$DDFF) - VIC bank selection, Serial bus, Joystick port 1
    pub cia2: Cia,

    // Note: SID (audio) would be added here in future

    // -------------------------------------------------------------------------
    // Bank Switching State
    // -------------------------------------------------------------------------
    /// CPU Port Register ($01) - controls ROM/RAM/IO visibility
    ///
    /// Bit layout:
    /// ```text
    /// Bit 0 (LORAM):  1 = BASIC ROM visible at $A000-$BFFF
    /// Bit 1 (HIRAM):  1 = KERNAL ROM visible at $E000-$FFFF
    /// Bit 2 (CHAREN): 1 = I/O visible at $D000-$DFFF
    ///                 0 = Character ROM visible at $D000-$DFFF
    /// ```
    /// Default value $37 = 00110111 = all ROMs and I/O visible
    pub port_reg: u8,
}

impl C64Memory {
    /// Create a new C64 memory subsystem.
    ///
    /// All RAM is initialized to zero (a real C64 has random patterns).
    /// ROMs are empty and must be loaded with `load_roms()`.
    pub fn new(vic: VicII) -> Self {
        C64Memory {
            ram: Box::new([0; RAM_SIZE]),
            kernal: Box::new([0; KERNAL_SIZE]),
            basic: Box::new([0; BASIC_SIZE]),
            char_rom: Box::new([0; CHAR_SIZE]),
            color_ram: Box::new([0; COLOR_RAM_SIZE]),
            vic,
            cia1: Cia::new(),
            cia2: Cia::new(),
            port_reg: 0x37, // Default: all ROMs and I/O visible
        }
    }

    /// Load the three system ROMs from byte arrays.
    ///
    /// # Arguments
    /// * `kernal` - 8KB KERNAL ROM (operating system)
    /// * `basic` - 8KB BASIC ROM (interpreter)
    /// * `chargen` - 4KB Character ROM (fonts)
    pub fn load_roms(&mut self, kernal: &[u8], basic: &[u8], chargen: &[u8]) {
        self.kernal.copy_from_slice(kernal);
        self.basic.copy_from_slice(basic);
        self.char_rom.copy_from_slice(chargen);
    }

    /// Update the CPU port register ($01).
    /// Called by the 6510 CPU when writing to address $01.
    pub fn set_cpu_port(&mut self, val: u8) {
        self.port_reg = val;
    }

    /// Check if I/O chips are visible at $D000-$DFFF.
    ///
    /// I/O is visible when:
    /// - CHAREN = 1 (bit 2 set), AND
    /// - At least one of LORAM or HIRAM is set
    fn is_io_visible(&self) -> bool {
        let loram = (self.port_reg & 0x01) != 0;
        let hiram = (self.port_reg & 0x02) != 0;
        let charen = (self.port_reg & 0x04) != 0;

        charen && (loram || hiram)
    }

    /// Check if Character ROM is visible at $D000-$DFFF.
    ///
    /// Character ROM is visible when:
    /// - CHAREN = 0 (bit 2 clear), AND
    /// - At least one of LORAM or HIRAM is set
    fn is_char_rom_visible(&self) -> bool {
        let loram = (self.port_reg & 0x01) != 0;
        let hiram = (self.port_reg & 0x02) != 0;
        let charen = (self.port_reg & 0x04) != 0;

        !charen && (loram || hiram)
    }
}

// ============================================================================
// CPU BUS IMPLEMENTATION
// ============================================================================

/// Implement the Bus trait so the CPU can read/write through this memory system.
///
/// The CPU sees a complex view of memory that depends on the bank switching
/// configuration in the port register ($01).
impl Bus for C64Memory {
    /// Read a byte from memory as seen by the CPU.
    ///
    /// This handles all the bank switching logic to return the correct
    /// data from RAM, ROM, or I/O chips based on the current configuration.
    fn read(&mut self, addr: u16) -> u8 {
        let loram = (self.port_reg & 0x01) != 0;
        let hiram = (self.port_reg & 0x02) != 0;

        match addr {
            // Lower RAM ($0000-$9FFF): Always RAM, no banking here
            0x0000..=0x9FFF => self.ram[addr as usize],

            // BASIC ROM area ($A000-$BFFF)
            // BASIC ROM visible if both LORAM and HIRAM are set
            0xA000..=0xBFFF => {
                if loram && hiram {
                    self.basic[(addr - 0xA000) as usize]
                } else {
                    self.ram[addr as usize]
                }
            }

            // Middle RAM ($C000-$CFFF): Always RAM
            0xC000..=0xCFFF => self.ram[addr as usize],

            // I/O / Character ROM / RAM area ($D000-$DFFF)
            // This is the most complex region with three possibilities
            0xD000..=0xDFFF => {
                if self.is_io_visible() {
                    // I/O chips are visible
                    match addr {
                        0xD000..=0xD3FF => self.vic.read(addr), // VIC-II registers
                        0xD400..=0xD7FF => 0x00,                // SID (placeholder)
                        0xD800..=0xDBFF => self.color_ram[(addr - 0xD800) as usize] & 0x0F,
                        0xDC00..=0xDCFF => self.cia1.read(addr), // CIA 1 (keyboard)
                        0xDD00..=0xDDFF => self.cia2.read(addr), // CIA 2 (VIC bank)
                        0xDE00..=0xDFFF => 0xFF,                 // Expansion I/O
                        _ => 0xFF,                               // Open bus
                    }
                } else if self.is_char_rom_visible() {
                    // Character ROM is visible
                    self.char_rom[(addr - 0xD000) as usize]
                } else {
                    // Plain RAM underneath
                    self.ram[addr as usize]
                }
            }

            // KERNAL ROM area ($E000-$FFFF)
            // KERNAL visible if HIRAM is set

            // KERNAL ROM area ($E000-$FFFF)
            // KERNAL visible if HIRAM is set
            0xE000..=0xFFFF => {
                if hiram {
                    self.kernal[(addr - 0xE000) as usize]
                } else {
                    self.ram[addr as usize]
                }
            }
        }
    }

    /// Write a byte to memory.
    ///
    /// # Write-Through Behavior
    /// In a real C64, writing to an address where a ROM is currently visible
    /// will "write through" to the RAM hidden underneath. This allows loading
    /// code into RAM even while the KERNAL or BASIC is active.
    ///
    /// The only exception is the I/O area ($D000-$DFFF). When I/O chips are
    /// visible, writes are routed to the chip registers and do NOT affect the RAM.
    fn write(&mut self, addr: u16, data: u8) {
        match addr {
            // Lower RAM: Always writable
            0x0000..=0x9FFF => self.ram[addr as usize] = data,

            // BASIC area: Write through to RAM
            0xA000..=0xBFFF => self.ram[addr as usize] = data,

            // Middle RAM: Always writable
            0xC000..=0xCFFF => self.ram[addr as usize] = data,

            // I/O Area: Special case for registers vs write-through
            0xD000..=0xDFFF => {
                if self.is_io_visible() {
                    // Route to chip registers
                    match addr {
                        0xD000..=0xD3FF => self.vic.write(addr, data),
                        0xD400..=0xD7FF => {} // SID placeholder
                        0xD800..=0xDBFF => self.color_ram[(addr - 0xD800) as usize] = data & 0x0F,
                        0xDC00..=0xDCFF => self.cia1.write(addr, data),
                        0xDD00..=0xDDFF => self.cia2.write(addr, data),
                        _ => {}
                    }
                } else {
                    // I/O not visible: Write through to RAM (underneath CharROM or plain RAM)
                    self.ram[addr as usize] = data;
                }
            }

            // KERNAL area: Write through to RAM
            0xE000..=0xFFFF => self.ram[addr as usize] = data,
        }
    }
}

// ============================================================================
// VIC-II BUS IMPLEMENTATION
// ============================================================================

/// Implement the VicBus trait so the VIC-II can see its own view of memory.
///
/// The VIC-II chip sees memory differently than the CPU:
/// 1. It sees the 64KB RAM as four 16KB banks (selected by CIA2 $DD00).
/// 2. It always sees RAM, never the BIOS ROMs (BASIC/KERNAL).
/// 3. It specially maps the Character ROM font at $1000-$1FFF and $9000-$9FFF
///    only when banks 0 or 2 are active.
impl VicBus for C64Memory {
    /// Read a byte from memory as seen by the VIC-II.
    fn vic_read(&self, addr: u16) -> u8 {
        // Address within the current 16K bank (0-16383)
        let addr_in_bank = addr & 0x3FFF;

        // Character ROM font mapping
        // In the C64, the font ROM is wired to appear in VIC banks 0 and 2
        // at bank-relative addresses $1000-$1FFF.
        if addr_in_bank >= 0x1000 && addr_in_bank < 0x2000 {
            // bank is 0-3 (bits 0-1 of CIA2 $DD00)
            // Note: C64 hardware logic uses these bits to select 16K blocks
            let bank = (3 - self.vic.bank) as u16;
            if bank == 0 || bank == 2 {
                return self.char_rom[(addr_in_bank - 0x1000) as usize];
            }
        }

        // Standard behavior: read from the absolute 16-bit RAM address
        self.ram[addr as usize]
    }

    /// Read a color value from the dedicated 1KB Color RAM.
    /// The VIC-II uses this for character/bitmap colors.
    fn vic_read_color(&self, addr: u16) -> u8 {
        self.color_ram[(addr & 0x3FF) as usize] & 0x0F
    }
}
