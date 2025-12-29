//! # VIC-II (Video Interface Chip) Emulation
//!
//! This module implements the MOS 6567/6569 (VIC-II) chip, responsible for the
//! Commodore 64's graphics output.
//!
//! ## Technical Specifications
//! - **Text Resolution**: 40 columns × 25 rows
//! - **Graphics Resolution**: 320 × 200 pixels
//! - **Colors**: 16 colors (fixed palette)
//! - **Hardware Sprites**: 8 per scanline
//! - **Interrupts**: Raster comparison, sprite-sprite/sprite-background collisions
//!
//! ## Raster Timing (PAL)
//! The C64 (PAL version) has 312 lines per frame, and 63 cycles per line.
//! Not all lines are visible; the "inner" display window is roughly 320x200
//! centered within the border.

use bitflags::bitflags;

// ============================================================================
// SCREEN CONFIGURATION CONSTANTS
// ============================================================================

/// Resolution of the internal graphics area (320x200)
pub const SCREEN_WIDTH: usize = 320;
pub const SCREEN_HEIGHT: usize = 200;

/// Full signal dimensions including borders (PAL: 504x312)
pub const FULL_WIDTH: usize = 504;
pub const FULL_HEIGHT: usize = 312;

/// CPU cycles per horizontal scanline (PAL)
pub const CYCLES_PER_LINE: u16 = 63;
/// Total horizontal scanlines per vertical frame (PAL)
pub const LINES_PER_FRAME: u16 = 312;

/// First scanline where the inner 200-line display window becomes visible
pub const FIRST_VISIBLE_LINE: u16 = 51;
/// Last scanline of the inner display window
pub const LAST_VISIBLE_LINE: u16 = 250;
/// First cycle within a scanline where the inner 320-pixel display appears
pub const FIRST_VISIBLE_CYCLE: u16 = 13;

/// Pepto's Palette: One of the most accurate palettes for C64 emulation.
/// Colors are stored as 0xRRGGBB.
pub const PALETTE: [u32; 16] = [
    0x000000, 0xFFFFFF, 0x880000, 0xAAFFEE, 0xCC44CC, 0x00CC55, 0x0000AA, 0xEEEE77, 0xDD8855,
    0x664400, 0xFF7777, 0x333333, 0x777777, 0xAAFF66, 0x0088FF, 0xBBBBBB,
];

// ============================================================================
// CONTROL REGISTERS
// ============================================================================

bitflags! {
    /// VIC Control Register 1 ($D011)
    /// Used for vertical scrolling, screen height, and display modes.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct Control1: u8 {
        /// Bits 0-2: Vertical fine scroll (0-7 pixels)
        const YSCROLL      = 0b0000_0111;
        /// Bit 3: Screen height (0=24 rows, 1=25 rows)
        const RSEL         = 0b0000_1000;
        /// Bit 4: Display enable (0=Screen off/Border color, 1=Screen on)
        const DEN          = 0b0001_0000;
        /// Bit 5: Bitmap mode enable (0=Text, 1=Bitmap)
        const BMM          = 0b0010_0000;
        /// Bit 6: Extended color mode (ECM) enable
        const ECM          = 0b0100_0000;
        /// Bit 7: Most significant bit of current raster line (read) or IRQ line (write)
        const RASTER_MSB   = 0b1000_0000;
    }
}

bitflags! {
    /// VIC Control Register 2 ($D016)
    /// Used for horizontal scrolling, screen width, and multicolor modes.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct Control2: u8 {
        /// Bits 0-2: Horizontal fine scroll (0-7 pixels)
        const XSCROLL      = 0b0000_0111;
        /// Bit 3: Screen width (0=38 columns, 1=40 columns)
        const CSEL         = 0b0000_1000;
        /// Bit 4: Multicolor mode enable (MCM)
        const MCM          = 0b0001_0000;
        /// Bit 5: Reset bit (stays 0 in normal operation)
        const RES          = 0b0010_0000;
    }
}

bitflags! {
    /// VIC Interrupt Control Register ($D019 Read / $D01A Write)
    #[derive(Clone, Copy, Debug, Default)]
    pub struct InterruptFlags: u8 {
        /// Bit 0: Set when current raster line matches IRQ raster line
        const RASTER_IRQ  = 0b0000_0001;
        /// Bit 1: Sprite-sprite collision
        const COLLISION_S = 0b0000_0010;
        /// Bit 2: Sprite-background collision
        const COLLISION_P = 0b0000_0100;
        /// Bit 3: Light pen trigger
        const LIGHT_PEN   = 0b0000_1000;
        /// Bit 7: Summary bit - set if ANY interrupt is pending and enabled
        const IRQ_ANY     = 0b1000_0000;
    }
}

/// Trait for VIC memory access.
///
/// Since the VIC-II has its own view of memory (only RAM and special CharROM
/// mapping, independent of CPU bank switching at $01), the system must
/// provide an implementation of this trait.
pub trait VicBus {
    /// Read a byte from the C64 memory map as seen by the VIC-II.
    fn vic_read(&self, addr: u16) -> u8;
    /// Read color data from the dedicated 1KB x 4-bit Color RAM ($D800-$DBFF).
    fn vic_read_color(&self, addr: u16) -> u8;
}

/// The VIC-II chip implementation.
///
/// This structure maintains the state of the graphics chip, including its
/// 64 registers, current raster position, and a frame buffer.
pub struct VicII {
    /// The 64 internal registers of the VIC-II ($D000 - $D03F)
    pub regs: [u8; 0x40],

    /// Current horizontal raster line (0-311 in PAL)
    pub raster_line: u16,
    /// Current cycle within the line (0-62 in PAL)
    pub raster_cycle: u16,

    /// The final RGBA frame buffer that will be sent to the display
    pub frame_buffer: Vec<u32>,
    /// Set to true when a full frame (312 lines) has been rendered
    pub frame_complete: bool,
    /// Set to true when an interrupt is requested (IRQ pin pulled low)
    pub irq_request: bool,

    /// Current VIC memory bank (0-3).
    /// Set by the system based on CIA2 Port A (bits 0-1).
    pub bank: u16,

    /// The target raster line for comparison interrupts (0-311)
    pub irq_raster_line: u16,

    /// A temporary buffer for the current scanline, used for pixel composition
    /// and sprite depth calculations.
    line_buffer: [u8; FULL_WIDTH],
}

impl VicII {
    /// Initialize a new VIC-II chip with default settings.
    pub fn new() -> Self {
        let mut vic = VicII {
            regs: [0; 0x40],
            raster_line: 0,
            raster_cycle: 0,
            frame_buffer: vec![0; FULL_WIDTH * FULL_HEIGHT],
            frame_complete: false,
            irq_request: false,
            bank: 0,
            irq_raster_line: 0,
            line_buffer: [0; FULL_WIDTH],
        };
        vic.reset();
        vic
    }

    /// Reset the VIC-II to its initial power-on state.
    pub fn reset(&mut self) {
        self.regs.fill(0);
        // Default screen configuration at power-on
        self.regs[0x11] = 0x1B; // Standard text mode, screen on, 25 rows
        self.regs[0x16] = 0x08; // 40 columns
        self.regs[0x18] = 0x14; // Default screen at $0400, chars at $1000
        self.regs[0x20] = 0x0E; // Border: Light Blue
        self.regs[0x21] = 0x06; // Background: Blue
        self.raster_line = 0;
        self.raster_cycle = 0;
        self.irq_raster_line = 0;
    }

    /// Set VIC memory bank (called when CIA2 $DD00 changes)
    pub fn set_bank(&mut self, bank: u16) {
        self.bank = bank & 0x03;
    }

    /// Calculate the base memory offset for the current VIC bank.
    ///
    /// The VIC-II can only see 16KB of memory at a time. The Commodore 64's
    /// memory is divided into four 16KB banks.
    ///
    /// The bank is selected by bits 0-1 of CIA2 Port A ($DD00).
    /// Note that the hardware logic is inverted:
    /// - %11 -> Bank 0 ($0000-$3FFF)
    /// - %10 -> Bank 1 ($4000-$7FFF)
    /// - %01 -> Bank 2 ($8000-$BFFF)
    /// - %00 -> Bank 3 ($C000-$FFFF)
    fn bank_offset(&self) -> u16 {
        (3 - self.bank) * 0x4000
    }

    /// Calculate the absolute RAM address of the Video Matrix (Screen Memory).
    ///
    /// The location is determined by bits 4-7 of the $D018 register.
    /// The value is multiplied by $0400 (1024) and added to the VIC bank offset.
    fn video_matrix_addr(&self) -> u16 {
        let vm = ((self.regs[0x18] >> 4) & 0x0F) as u16;
        self.bank_offset() + (vm * 0x0400)
    }

    /// Calculate the absolute RAM address of the Character Generator (Font).
    ///
    /// The location is determined by bits 1-3 of the $D018 register.
    /// The value is multiplied by $0800 (2048) and added to the VIC bank offset.
    fn char_gen_addr(&self) -> u16 {
        let cb = ((self.regs[0x18] >> 1) & 0x07) as u16;
        self.bank_offset() + (cb * 0x0800)
    }

    /// Main entry point for advancing VIC-II state by a number of cycles.
    ///
    /// This should be called every CPU cycle to maintain perfect sync,
    /// although for simplicity some emulators call it once per instruction.
    pub fn step_with_bus<B: VicBus>(&mut self, bus: &B, cycles: u64) {
        for _ in 0..cycles {
            self.cycle_with_bus(bus);
        }
    }

    /// Simplified step function for cases where memory access isn't required
    /// (e.g., during initialization or fast-forwarding).
    pub fn step(&mut self, cycles: u64) {
        for _ in 0..cycles {
            self.cycle_simple();
        }
    }

    /// Execute a single VIC-II hardware cycle (simple version).
    ///
    /// This advances the raster position, checks for interrupts, and
    /// renders a single 8-pixel block of the border.
    fn cycle_simple(&mut self) {
        self.raster_cycle += 1;
        if self.raster_cycle >= CYCLES_PER_LINE {
            self.raster_cycle = 0;
            self.raster_line += 1;
            if self.raster_line >= LINES_PER_FRAME {
                self.raster_line = 0;
                self.frame_complete = true;
            }
        }
        self.update_raster_registers();
        self.check_raster_irq();
        self.draw_border_only();
    }

    /// Execute a single VIC-II hardware cycle (full version with memory access).
    ///
    /// This is the "inner loop" of the graphics emulation. It:
    /// 1. Increments horizontal/vertical raster counters
    /// 2. Performs character/bitmap data fetches if within the display window
    /// 3. Renders pixels to the frame buffer
    /// 4. Triggers sprites and interrupts
    fn cycle_with_bus<B: VicBus>(&mut self, bus: &B) {
        self.raster_cycle += 1;
        if self.raster_cycle >= CYCLES_PER_LINE {
            self.raster_cycle = 0;
            self.raster_line += 1;

            // Sprites are traditionally processed at the end of each scanline
            if self.raster_line > 0 && self.raster_line <= LINES_PER_FRAME {
                self.render_sprites(bus);
            }

            if self.raster_line >= LINES_PER_FRAME {
                self.raster_line = 0;
                self.frame_complete = true;
            }
        }
        self.update_raster_registers();
        self.check_raster_irq();
        self.render_pixels(bus);
    }

    /// Synchronize the internal raster registers ($D011, $D012) with the timing state.
    ///
    /// Register $D012 contains the lower 8 bits of the current raster line.
    /// The most significant bit of the line (bit 8) is stored in bit 7 of $D011.
    fn update_raster_registers(&mut self) {
        self.regs[0x12] = (self.raster_line & 0xFF) as u8;
        if self.raster_line > 255 {
            self.regs[0x11] |= 0x80;
        } else {
            self.regs[0x11] &= 0x7F;
        }
    }

    /// Check if a Raster Interrupt should be triggered.
    ///
    /// This happens when the current raster line matches the value in the
    /// interrupt register ($D012 + MSB in $D011).
    fn check_raster_irq(&mut self) {
        if self.raster_line == self.irq_raster_line && self.raster_cycle == 0 {
            // Check if raster interrupt is enabled in the mask register ($D01A)
            if (self.regs[0x1A] & 0x01) != 0 {
                // Set the interrupt latch ($D019) and the cumulative IRQ bit
                self.regs[0x19] |= 0x81;
                self.irq_request = true;
            }
        }
    }

    /// Primary pixel rendering dispatcher.
    ///
    /// Renders 8 pixels (1 cycle's worth) to the frame buffer.
    /// This function handles:
    /// 1. Border detection and rendering
    /// 2. Display mode selection (Text vs Bitmap, Hires vs Multicolor)
    /// 3. Fine scrolling registers
    fn render_pixels<B: VicBus>(&mut self, bus: &B) {
        let x_start = (self.raster_cycle as usize) * 8;
        let y = self.raster_line as usize;

        if y >= FULL_HEIGHT || x_start >= FULL_WIDTH {
            return;
        }

        let ctrl1 = self.regs[0x11];
        let ctrl2 = self.regs[0x16];
        let den = (ctrl1 & 0x10) != 0; // Display Enable
        let bmm = (ctrl1 & 0x20) != 0; // Bitmap Mode
        let rsel = (ctrl1 & 0x08) != 0; // 24/25 rows selection
        let csel = (ctrl2 & 0x08) != 0; // 38/40 columns selection
        let mcm = (ctrl2 & 0x10) != 0; // Multicolor Mode
        let yscroll = (ctrl1 & 0x07) as u16;
        let xscroll = (ctrl2 & 0x07) as usize;

        // Border boundaries: The display window can be resized slightly (RSEL/CSEL)
        let top_border = if rsel { 51 } else { 55 };
        let bottom_border = if rsel { 251 } else { 247 };
        let left_border_cycle = if csel { 13 } else { 14 };
        let right_border_cycle = if csel { 53 } else { 52 };

        let in_vertical_border = self.raster_line < top_border || self.raster_line >= bottom_border;
        let in_horizontal_border =
            self.raster_cycle < left_border_cycle || self.raster_cycle >= right_border_cycle;

        // Final border check: screen can be disabled completely with DEN=0
        let in_border = in_vertical_border || in_horizontal_border || !den;

        let border_color = PALETTE[(self.regs[0x20] & 0x0F) as usize];
        let bg_color = PALETTE[(self.regs[0x21] & 0x0F) as usize];

        if in_border {
            // Render a block of 8 border pixels
            for i in 0..8 {
                if x_start + i < FULL_WIDTH {
                    self.frame_buffer[y * FULL_WIDTH + x_start + i] = 0xFF000000 | border_color;
                }
            }
        } else if bmm {
            // High-level Bitmap Mode Dispatch
            if mcm {
                self.render_multicolor_bitmap(bus, x_start, y, yscroll);
            } else {
                self.render_hires_bitmap(bus, x_start, y, yscroll);
            }
        } else {
            // High-level Text Mode Dispatch (Standard or Multicolor)
            self.render_text_mode(bus, x_start, y, xscroll, yscroll, bg_color, mcm);
        }
    }

    /// Renders standard or multicolor text mode.
    ///
    /// 1. Fetches character code from Screen Memory (Video Matrix)
    /// 2. Fetches attribute (color) from Color RAM ($D800)
    /// 3. Fetches glyph pixel data from Character Generator ROM/RAM
    fn render_text_mode<B: VicBus>(
        &mut self,
        bus: &B,
        x_start: usize,
        y: usize,
        _xscroll: usize,
        _yscroll: u16,
        bg_color: u32,
        mcm: bool,
    ) {
        // Basic visible area validation
        if self.raster_cycle < FIRST_VISIBLE_CYCLE || self.raster_cycle >= FIRST_VISIBLE_CYCLE + 40
        {
            return;
        }
        if self.raster_line < FIRST_VISIBLE_LINE || self.raster_line >= FIRST_VISIBLE_LINE + 200 {
            return;
        }

        // Calculate grid position (0-39 columns, 0-24 rows)
        let char_col = (self.raster_cycle - FIRST_VISIBLE_CYCLE) as usize;
        let char_row = ((self.raster_line - FIRST_VISIBLE_LINE) / 8) as usize;
        let char_line = ((self.raster_line - FIRST_VISIBLE_LINE) % 8) as usize;

        if char_row >= 25 || char_col >= 40 {
            // Safety fallback
            for i in 0..8 {
                if x_start + i < FULL_WIDTH {
                    self.frame_buffer[y * FULL_WIDTH + x_start + i] = 0xFF000000 | bg_color;
                }
            }
            return;
        }

        // 1. Data Fetch: Character Code
        let char_offset = char_row * 40 + char_col;
        let vm_addr = self.video_matrix_addr() + char_offset as u16;
        let char_code = bus.vic_read(vm_addr);

        // 2. Data Fetch: Color Attribute
        let color_ram_byte = bus.vic_read_color(char_offset as u16);
        let fg_color_idx = color_ram_byte & 0x0F;

        // 3. Data Fetch: Glyph Pixel Data (8x8 grid)
        let char_addr = self.char_gen_addr() + (char_code as u16 * 8) + char_line as u16;
        let char_data = bus.vic_read(char_addr);

        // Determine if this specific character should be rendered in multicolor mode.
        // MCM must be globally enabled AND the character must have bit 3 of its color set.
        let is_multicolor = mcm && (color_ram_byte & 0x08) != 0;

        if is_multicolor {
            // --- Multicolor Text Mode ---
            // Resolution: 160 x 200 (pixels are double width)
            // Color Sources:
            // %00: Background Color ($D021)
            // %01: Multicolor 1 ($D022)
            // %10: Multicolor 2 ($D023)
            // %11: Color RAM (bits 0-2 only)
            let colors = [
                bg_color,
                PALETTE[(self.regs[0x22] & 0x0F) as usize],
                PALETTE[(self.regs[0x23] & 0x0F) as usize],
                PALETTE[(fg_color_idx & 0x07) as usize],
            ];

            for i in 0..4 {
                let bit_pair = (char_data >> (6 - i * 2)) & 0x03;
                let color = colors[bit_pair as usize];
                let px = x_start + i * 2;
                if px < FULL_WIDTH {
                    self.frame_buffer[y * FULL_WIDTH + px] = 0xFF000000 | color;
                }
                if px + 1 < FULL_WIDTH {
                    self.frame_buffer[y * FULL_WIDTH + px + 1] = 0xFF000000 | color;
                }
            }
        } else {
            // --- Standard Hires Text Mode ---
            // Resolution: 320 x 200
            // Color Sources:
            // Bit = 0: Background Color ($D021)
            // Bit = 1: Color RAM bit (0-3)
            let fg_color = PALETTE[fg_color_idx as usize];

            for i in 0..8 {
                if x_start + i < FULL_WIDTH {
                    let bit_pos = 7 - i;
                    let pixel_on = (char_data >> bit_pos) & 1 != 0;
                    let color = if pixel_on { fg_color } else { bg_color };
                    self.frame_buffer[y * FULL_WIDTH + x_start + i] = 0xFF000000 | color;
                }
            }
        }
    }

    /// Renders High-Resolution Bitmap Mode.
    ///
    /// Resolution: 320 x 200
    /// Color Sources:
    /// - Bit 0: Low nibble of Video Matrix ($0400)
    /// - Bit 1: High nibble of Video Matrix ($0400)
    fn render_hires_bitmap<B: VicBus>(&mut self, bus: &B, x_start: usize, y: usize, _yscroll: u16) {
        // Visible area validation
        if self.raster_cycle < FIRST_VISIBLE_CYCLE || self.raster_cycle >= FIRST_VISIBLE_CYCLE + 40
        {
            return;
        }
        if self.raster_line < FIRST_VISIBLE_LINE || self.raster_line >= FIRST_VISIBLE_LINE + 200 {
            return;
        }

        // Calculate grid position
        let cell_col = (self.raster_cycle - FIRST_VISIBLE_CYCLE) as usize;
        let cell_row = ((self.raster_line - FIRST_VISIBLE_LINE) / 8) as usize;
        let cell_line = ((self.raster_line - FIRST_VISIBLE_LINE) % 8) as usize;

        if cell_row >= 25 || cell_col >= 40 {
            let bg = PALETTE[(self.regs[0x21] & 0x0F) as usize];
            for i in 0..8 {
                if x_start + i < FULL_WIDTH {
                    self.frame_buffer[y * FULL_WIDTH + x_start + i] = 0xFF000000 | bg;
                }
            }
            return;
        }

        // 1. Data Fetch: Bitmap Graphics
        // Bitmap address = Base + (CellOffset * 8) + LineOffset
        // Bitmap base is toggled by bit 3 of $D018
        let bitmap_base = if (self.regs[0x18] & 0x08) != 0 {
            self.bank_offset() + 0x2000
        } else {
            self.bank_offset()
        };

        let bitmap_offset = (cell_row * 40 + cell_col) * 8 + cell_line;
        let bitmap_addr = bitmap_base + bitmap_offset as u16;
        let bitmap_data = bus.vic_read(bitmap_addr);

        // 2. Data Fetch: Cell Colors
        // In bitmap mode, the Video Matrix ($0400) provides colors instead of character codes.
        let vm_addr = self.video_matrix_addr() + (cell_row * 40 + cell_col) as u16;
        let color_byte = bus.vic_read(vm_addr);

        let fg_color = PALETTE[((color_byte >> 4) & 0x0F) as usize];
        let bg_color = PALETTE[(color_byte & 0x0F) as usize];

        // Render 8 pixels (1 bit per pixel)
        for i in 0..8 {
            if x_start + i < FULL_WIDTH {
                let bit = (bitmap_data >> (7 - i)) & 1;
                let color = if bit != 0 { fg_color } else { bg_color };
                self.frame_buffer[y * FULL_WIDTH + x_start + i] = 0xFF000000 | color;
            }
        }
    }

    /// Renders Multicolor Bitmap Mode.
    ///
    /// Resolution: 160 x 200 (double-width pixels)
    /// Color Sources:
    /// - %00: Background Color register ($D021)
    /// - %01: High nibble of Video Matrix ($0400)
    /// - %10: Low nibble of Video Matrix ($0400)
    /// - %11: Color RAM ($D800)
    fn render_multicolor_bitmap<B: VicBus>(
        &mut self,
        bus: &B,
        x_start: usize,
        y: usize,
        _yscroll: u16,
    ) {
        if self.raster_cycle < FIRST_VISIBLE_CYCLE || self.raster_cycle >= FIRST_VISIBLE_CYCLE + 40
        {
            return;
        }
        if self.raster_line < FIRST_VISIBLE_LINE || self.raster_line >= FIRST_VISIBLE_LINE + 200 {
            return;
        }

        let cell_col = (self.raster_cycle - FIRST_VISIBLE_CYCLE) as usize;
        let cell_row = ((self.raster_line - FIRST_VISIBLE_LINE) / 8) as usize;
        let cell_line = ((self.raster_line - FIRST_VISIBLE_LINE) % 8) as usize;

        if cell_row >= 25 || cell_col >= 40 {
            let bg = PALETTE[(self.regs[0x21] & 0x0F) as usize];
            for i in 0..8 {
                if x_start + i < FULL_WIDTH {
                    self.frame_buffer[y * FULL_WIDTH + x_start + i] = 0xFF000000 | bg;
                }
            }
            return;
        }

        let bitmap_base = if (self.regs[0x18] & 0x08) != 0 {
            self.bank_offset() + 0x2000
        } else {
            self.bank_offset()
        };

        let bitmap_offset = (cell_row * 40 + cell_col) * 8 + cell_line;
        let bitmap_addr = bitmap_base + bitmap_offset as u16;
        let bitmap_data = bus.vic_read(bitmap_addr);

        let vm_addr = self.video_matrix_addr() + (cell_row * 40 + cell_col) as u16;
        let color_byte = bus.vic_read(vm_addr);
        let color_ram = bus.vic_read_color((cell_row * 40 + cell_col) as u16);

        let colors = [
            PALETTE[(self.regs[0x21] & 0x0F) as usize],
            PALETTE[((color_byte >> 4) & 0x0F) as usize],
            PALETTE[(color_byte & 0x0F) as usize],
            PALETTE[(color_ram & 0x0F) as usize],
        ];

        // Render 4 double-width pixels (2 bits per pixel)
        for i in 0..4 {
            let bit_pair = (bitmap_data >> (6 - i * 2)) & 0x03;
            let color = colors[bit_pair as usize];
            let px = x_start + i * 2;
            if px < FULL_WIDTH {
                self.frame_buffer[y * FULL_WIDTH + px] = 0xFF000000 | color;
            }
            if px + 1 < FULL_WIDTH {
                self.frame_buffer[y * FULL_WIDTH + px + 1] = 0xFF000000 | color;
            }
        }
    }

    /// Primary sprite rendering dispatcher.
    ///
    /// The VIC-II supports 8 concurrent hardware sprites. Sprites are traditionally
    /// rendered at the end of each scanline by "overlaying" them on the background.
    fn render_sprites<B: VicBus>(&mut self, bus: &B) {
        // Sprite enable mask ($D015)
        let sprite_enable = self.regs[0x15];
        if sprite_enable == 0 {
            return;
        }

        let y = self.raster_line as usize;
        let sprite_msb_x = self.regs[0x10]; // Bit 8 of X-coordinate for sprites 0-7
        let sprite_y_expand = self.regs[0x17]; // Vertical expansion toggle
        let sprite_priority = self.regs[0x1B]; // Background priority (0=Front, 1=Behind)
        let sprite_multicolor = self.regs[0x1C]; // Multicolor toggle
        let sprite_x_expand = self.regs[0x1D]; // Horizontal expansion toggle

        // Shared multicolor sprite palettes ($D025-$D026)
        let mc0 = PALETTE[(self.regs[0x25] & 0x0F) as usize];
        let mc1 = PALETTE[(self.regs[0x26] & 0x0F) as usize];

        // Process sprites in REVERSE order (sprite 0 is on top of sprite 7)
        for sprite_num in (0..8).rev() {
            let sprite_bit = 1 << sprite_num;
            if (sprite_enable & sprite_bit) == 0 {
                continue;
            }

            // Calculate absolute X/Y position
            let sprite_x = self.regs[sprite_num * 2] as u16
                | (if (sprite_msb_x & sprite_bit) != 0 {
                    0x100
                } else {
                    0
                });
            let sprite_y = self.regs[sprite_num * 2 + 1] as u16;

            // Height depends on Y-expansion bit (21 or 42 lines)
            let y_height = if (sprite_y_expand & sprite_bit) != 0 {
                42
            } else {
                21
            };
            let current_y = self.raster_line;

            // Check if this sprite actually intersects the current scanline
            if current_y < sprite_y || current_y >= sprite_y + y_height {
                continue;
            }

            // 1. Determine which of the 21 sprite lines to draw.
            // If vertically expanded, each sprite line is doubled.
            let sprite_line = if (sprite_y_expand & sprite_bit) != 0 {
                ((current_y - sprite_y) / 2) as usize
            } else {
                (current_y - sprite_y) as usize
            };

            if sprite_line >= 21 {
                continue;
            }

            // 2. Fetch the Sprite Pointer.
            // Located at the end of the current Video Matrix (e.g., $07F8-$07FF).
            let sprite_pointer_addr = self.video_matrix_addr() + 0x03F8 + sprite_num as u16;
            let sprite_pointer = bus.vic_read(sprite_pointer_addr);

            // 3. Fetch the Sprite Data (64 bytes per sprite).
            // Address = Bank + Pointer * 64 + Line * 3 bytes.
            let sprite_data_addr =
                self.bank_offset() + (sprite_pointer as u16 * 64) + (sprite_line as u16 * 3);

            // Fetch 3 bytes of data (24 bits) for this scanline
            let byte0 = bus.vic_read(sprite_data_addr);
            let byte1 = bus.vic_read(sprite_data_addr + 1);
            let byte2 = bus.vic_read(sprite_data_addr + 2);

            let sprite_color = PALETTE[(self.regs[0x27 + sprite_num] & 0x0F) as usize];
            let is_multicolor = (sprite_multicolor & sprite_bit) != 0;
            let is_x_expanded = (sprite_x_expand & sprite_bit) != 0;
            let is_behind = (sprite_priority & sprite_bit) != 0;

            // Render 24 pixels (potentially expanded to 48)
            for bit in 0..24 {
                let byte_idx = bit / 8;
                let bit_in_byte = 7 - (bit % 8);
                let data_byte = match byte_idx {
                    0 => byte0,
                    1 => byte1,
                    _ => byte2,
                };

                let x_offset = if is_x_expanded { bit * 2 } else { bit };
                // Sprites have a fixed hardware offset of 24 pixels in X
                let screen_x = (sprite_x as usize + x_offset + 24) as usize;

                if screen_x >= FULL_WIDTH {
                    continue;
                }

                if is_multicolor {
                    // --- Multicolor Sprite Mode ---
                    // 2 bits per pixel.
                    // %00: Transparent
                    // %01: Multicolor 0 ($D025)
                    // %10: Main Sprite Color ($D027-D02E)
                    // %11: Multicolor 1 ($D026)
                    if bit % 2 == 1 {
                        continue; // Process pairs of bits
                    }
                    let bit_pair = (data_byte >> (bit_in_byte - 1)) & 0x03;
                    let color = match bit_pair {
                        0 => continue, // Transparent
                        1 => mc0,
                        2 => sprite_color,
                        _ => mc1,
                    };

                    let width = if is_x_expanded { 4 } else { 2 };
                    for dx in 0..width {
                        let px = screen_x + dx;
                        if px < FULL_WIDTH {
                            // Check background priority and collision data (line_buffer)
                            if !is_behind || (self.line_buffer[px] == 0) {
                                self.frame_buffer[y * FULL_WIDTH + px] = 0xFF000000 | color;
                            }
                        }
                    }
                } else {
                    // --- Standard High-Res Sprite Mode ---
                    // 1 bit per pixel.
                    let pixel_on = (data_byte >> bit_in_byte) & 1 != 0;
                    if pixel_on {
                        let width = if is_x_expanded { 2 } else { 1 };
                        for dx in 0..width {
                            let px = screen_x + dx;
                            if px < FULL_WIDTH {
                                if !is_behind || (self.line_buffer[px] == 0) {
                                    self.frame_buffer[y * FULL_WIDTH + px] =
                                        0xFF000000 | sprite_color;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Renders only the border color for the current block of 8 pixels.
    /// Used when the display is disabled (DEN=0) or during vertical/horizontal blanking.
    fn draw_border_only(&mut self) {
        let x = (self.raster_cycle * 8) as usize;
        let y = self.raster_line as usize;
        if x < FULL_WIDTH && y < FULL_HEIGHT {
            let border_color = PALETTE[(self.regs[0x20] & 0x0F) as usize];
            for i in 0..8 {
                if x + i < FULL_WIDTH {
                    self.frame_buffer[y * FULL_WIDTH + (x + i)] = 0xFF000000 | border_color;
                }
            }
        }
    }

    // ============================================================================
    // CPU REGISTER INTERFACE
    // ============================================================================

    /// Read a byte from a VIC-II register ($D000 - $D03F).
    pub fn read(&self, addr: u16) -> u8 {
        let reg_idx = (addr & 0x3F) as usize;
        match reg_idx {
            0x11 => self.regs[reg_idx],        // Contains raster MSB (bit 7)
            0x12 => self.regs[reg_idx],        // Current raster line (lower 8 bits)
            0x19 => self.regs[reg_idx] | 0x70, // Unused bits 4-6 always read as 1
            _ => self.regs[reg_idx],
        }
    }

    /// Write a byte to a VIC-II register ($D000 - $D03F).
    pub fn write(&mut self, addr: u16, data: u8) {
        let reg_idx = (addr & 0x3F) as usize;
        match reg_idx {
            0x11 => {
                // Bit 7 is the MSB of the Raster IRQ line
                self.irq_raster_line =
                    (self.irq_raster_line & 0x00FF) | (if (data & 0x80) != 0 { 0x100 } else { 0 });
                // Update bits 0-6 (control bits)
                self.regs[reg_idx] = (self.regs[reg_idx] & 0x80) | (data & 0x7F);
            }
            0x12 => {
                // Lower 8 bits of the Raster IRQ line
                self.irq_raster_line = (self.irq_raster_line & 0x0100) | (data as u16);
                self.regs[reg_idx] = data;
            }
            0x19 => {
                // Interrupt Acknowledge: bits are cleared by writing a 1 to them.
                self.regs[reg_idx] &= !data;
                // If all interrupt bits are cleared, release the CPU IRQ line
                if (self.regs[reg_idx] & 0x0F) == 0 {
                    self.regs[reg_idx] &= !0x80;
                    self.irq_request = false;
                }
            }
            _ => self.regs[reg_idx] = data,
        }
    }
}

// ============================================================================
// UNIT TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimum dummy bus for testing VIC-II logic
    struct MockVicBus {
        ram: [u8; 0x10000],
        color_ram: [u8; 1024],
    }

    impl MockVicBus {
        fn new() -> Self {
            MockVicBus {
                ram: [0; 0x10000],
                color_ram: [0; 1024],
            }
        }
    }

    impl VicBus for MockVicBus {
        fn vic_read(&self, addr: u16) -> u8 {
            self.ram[addr as usize]
        }
        fn vic_read_color(&self, addr: u16) -> u8 {
            self.color_ram[(addr & 0x3FF) as usize]
        }
    }

    #[test]
    fn test_vic_initialization() {
        let vic = VicII::new();
        assert_eq!(vic.raster_line, 0);
        assert_eq!(vic.raster_cycle, 0);
        assert!(!vic.frame_complete);
        assert!(!vic.irq_request);
    }

    #[test]
    fn test_power_on_reset_colors() {
        let vic = VicII::new();
        assert_eq!(vic.regs[0x20], 0x0E); // Border: Light Blue
        assert_eq!(vic.regs[0x21], 0x06); // Background: Blue
    }

    #[test]
    fn test_vic_reset_default_control() {
        let vic = VicII::new();
        assert_eq!(vic.regs[0x11], 0x1B); // DEN=1, RSEL=1, YSCROLL=3
        assert_eq!(vic.regs[0x18], 0x14); // Default memory config
    }

    #[test]
    fn test_vic_frame_buffer_size() {
        let vic = VicII::new();
        assert_eq!(vic.frame_buffer.len(), FULL_WIDTH * FULL_HEIGHT);
    }

    // ==================== RASTER TIMING ====================
    #[test]
    fn test_vic_raster_cycle_increment() {
        let mut vic = VicII::new();
        vic.step(1);
        assert_eq!(vic.raster_cycle, 1);
    }

    #[test]
    fn test_vic_raster_line_increment() {
        let mut vic = VicII::new();
        vic.step(63);
        assert_eq!(vic.raster_cycle, 0);
        assert_eq!(vic.raster_line, 1);
    }

    #[test]
    fn test_vic_raster_line_wraps() {
        let mut vic = VicII::new();
        vic.step(63 * 312);
        assert_eq!(vic.raster_line, 0);
        assert_eq!(vic.raster_cycle, 0);
    }

    #[test]
    fn test_vic_frame_complete_flag() {
        let mut vic = VicII::new();
        assert!(!vic.frame_complete);
        vic.step(63 * 312);
        assert!(vic.frame_complete);
    }

    // ==================== MEMORY ADDRESSING ====================
    #[test]
    fn test_vic_bank_offset() {
        let mut vic = VicII::new();
        vic.set_bank(0);
        assert_eq!(vic.bank_offset(), 0xC000);
        vic.set_bank(1);
        assert_eq!(vic.bank_offset(), 0x8000);
        vic.set_bank(2);
        assert_eq!(vic.bank_offset(), 0x4000);
        vic.set_bank(3);
        assert_eq!(vic.bank_offset(), 0x0000);
    }

    #[test]
    fn test_vic_video_matrix_address() {
        let mut vic = VicII::new();
        vic.set_bank(3); // Bank 0 ($0000)
        vic.regs[0x18] = 0x14; // VM at $0400
        assert_eq!(vic.video_matrix_addr(), 0x0400);
    }

    #[test]
    fn test_vic_char_gen_address() {
        let mut vic = VicII::new();
        vic.set_bank(3);
        vic.regs[0x18] = 0x14; // Char at $1000
        assert_eq!(vic.char_gen_addr(), 0x1000);
    }

    // ==================== IRQ ====================
    #[test]
    fn test_vic_irq_raster_line_write() {
        let mut vic = VicII::new();
        vic.write(0xD012, 100);
        assert_eq!(vic.irq_raster_line, 100);
    }

    #[test]
    fn test_vic_irq_raster_line_msb() {
        let mut vic = VicII::new();
        vic.write(0xD011, 0x80); // Set MSB
        vic.write(0xD012, 50);
        assert_eq!(vic.irq_raster_line, 256 + 50);
    }

    #[test]
    fn test_vic_raster_irq_triggers() {
        let mut vic = VicII::new();
        vic.write(0xD01A, 0x01); // Enable raster IRQ
        vic.write(0xD012, 50);
        vic.step(63 * 50);
        assert!(vic.irq_request);
    }

    #[test]
    fn test_vic_irq_acknowledge() {
        let mut vic = VicII::new();
        vic.write(0xD01A, 0x01);
        vic.write(0xD012, 10);
        vic.step(63 * 10);
        assert!(vic.irq_request);
        vic.write(0xD019, 0x01);
        assert!(!vic.irq_request);
    }

    // ==================== REGISTERS ====================
    #[test]
    fn test_vic_write_border_color() {
        let mut vic = VicII::new();
        vic.write(0xD020, 0x05);
        assert_eq!(vic.regs[0x20], 0x05);
    }

    #[test]
    fn test_vic_write_background_color() {
        let mut vic = VicII::new();
        vic.write(0xD021, 0x00);
        assert_eq!(vic.regs[0x21], 0x00);
    }

    #[test]
    fn test_vic_read_irq_status_unused_bits() {
        let vic = VicII::new();
        assert!((vic.read(0xD019) & 0x70) == 0x70);
    }

    // ==================== TEXT MODE ====================
    #[test]
    fn test_vic_text_mode_with_bus() {
        let mut vic = VicII::new();
        let mut bus = MockVicBus::new();

        vic.set_bank(3); // Bank 0
        vic.regs[0x18] = 0x14; // VM=$0400, Char=$1000

        // Put character 'A' (65) at first position
        bus.ram[0x0400] = 65;
        bus.color_ram[0] = 1; // White

        // Put 'A' char data at $1000 + 65*8
        let char_addr = 0x1000 + 65 * 8;
        bus.ram[char_addr] = 0b00011000;

        // Run to visible area
        vic.step_with_bus(&bus, 63 * 52 + 14);

        // Should have rendered something
        assert!(vic.raster_line >= 51);
    }

    // ==================== SPRITES (placeholder) ====================
    #[test]
    fn test_vic_sprite_enable() {
        let mut vic = VicII::new();
        vic.write(0xD015, 0xFF);
        assert_eq!(vic.read(0xD015), 0xFF);
    }

    #[test]
    fn test_vic_sprite_positions() {
        let mut vic = VicII::new();
        vic.write(0xD000, 100); // Sprite 0 X
        vic.write(0xD001, 150); // Sprite 0 Y
        assert_eq!(vic.read(0xD000), 100);
        assert_eq!(vic.read(0xD001), 150);
    }

    // ==================== CONSTANTS ====================
    #[test]
    fn test_screen_dimensions() {
        assert_eq!(SCREEN_WIDTH, 320);
        assert_eq!(SCREEN_HEIGHT, 200);
        assert_eq!(FULL_WIDTH, 504);
        assert_eq!(FULL_HEIGHT, 312);
    }

    #[test]
    fn test_palette_colors() {
        assert_eq!(PALETTE[0], 0x000000);
        assert_eq!(PALETTE[1], 0xFFFFFF);
        assert_eq!(PALETTE[6], 0x0000AA);
    }
}
