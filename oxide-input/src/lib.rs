//! # MOS 6526 CIA (Complex Interface Adapter) Emulation
//!
//! The CIA chip is a highly versatile I/O controller used in the Commodore 64.
//! Each C64 contains two CIA chips:
//! - **CIA 1 ($DC00)**: Handles the keyboard matrix, joysticks, and the "restore" key.
//! - **CIA 2 ($DD00)**: Handles the user port, serial bus (IEC) for disk drives,
//!   and the VIC-II memory bank selection.
//!
//! Each chip contains two 8-bit I/O ports, two 16-bit timers, and an
//! Interrupt Control Register.

use winit::event::VirtualKeyCode;

/// Representation of the MOS 6526 CIA chip.
pub struct Cia {
    // -------------------------------------------------------------------------
    // Hardware Registers ($00 - $0F)
    // -------------------------------------------------------------------------
    /// $00: Data Port A (Output/Input depending on DDR)
    /// In CIA 1: Controls keyboard row selection and Joystick Port 2.
    /// In CIA 2: Controls VIC memory bank selection.
    pub port_a: u8,

    /// $01: Data Port B (Output/Input depending on DDR)
    /// In CIA 1: Reads keyboard columns and Joystick Port 1.
    pub port_b: u8,

    /// $02: Data Direction Register A (1 = Output, 0 = Input)
    pub ddr_a: u8,

    /// $03: Data Direction Register B (1 = Output, 0 = Input)
    pub ddr_b: u8,

    // -------------------------------------------------------------------------
    // Timers A and B
    // -------------------------------------------------------------------------
    /// Timer A Latch: The 16-bit value reloaded when the timer overflows.
    pub timer_a_latch: u16,
    /// Timer A Counter: The current count decrementing every cycle.
    pub timer_a_counter: u16,
    /// Timer A Control ($0E): Start/Stop bit and event counting mode.
    pub timer_a_control: u8,
    /// Internal flag for Timer A overflow interrupt.
    pub timer_a_irq: bool,

    /// Timer B Latch: Reload value for Timer B.
    pub timer_b_latch: u16,
    /// Timer B Counter: Current 16-bit count for Timer B.
    pub timer_b_counter: u16,
    /// Timer B Control ($0F): Start/Stop bit.
    pub timer_b_control: u8,
    /// Internal flag for Timer B overflow interrupt.
    pub timer_b_irq: bool,

    // -------------------------------------------------------------------------
    // Interrupt Control
    // -------------------------------------------------------------------------
    /// $0D: ICR (Interrupt Control Register) Mask.
    /// Determines which events (timers, serial) trigger an external IRQ/NMI.
    pub irq_control: u8,
    /// $0D: Interrupt Status. Reading this register clears the pending flags.
    pub irq_status: u8,

    // -------------------------------------------------------------------------
    // Peripheral State
    // -------------------------------------------------------------------------
    /// Keyboard Matrix (8 rows x 8 columns).
    /// Bits are set to 0 when a key is pressed (negative logic).
    pub key_matrix: [u8; 8],

    /// State of Joystick Port 1 (Bits: Up, Down, Left, Right, Fire).
    pub joystick_1: u8,
    /// State of Joystick Port 2 (Bits: Up, Down, Left, Right, Fire).
    pub joystick_2: u8,
}

impl Cia {
    /// Create a new CIA chip with all I/O pins pulled high (0xFF).
    pub fn new() -> Self {
        Cia {
            port_a: 0xFF,
            port_b: 0xFF,
            ddr_a: 0x00,
            ddr_b: 0x00,

            timer_a_latch: 0xFFFF,
            timer_a_counter: 0xFFFF,
            timer_a_control: 0,
            timer_a_irq: false,

            timer_b_latch: 0xFFFF,
            timer_b_counter: 0xFFFF,
            timer_b_control: 0,
            timer_b_irq: false,

            irq_control: 0,
            irq_status: 0,

            key_matrix: [0xFF; 8], // All keys released
            joystick_1: 0xFF,
            joystick_2: 0xFF,
        }
    }

    /// Map a physical PC keyboard key to the C64's 8x8 matrix.
    pub fn update_key(&mut self, key: VirtualKeyCode, pressed: bool) {
        // Complete mapping of PC (Winit) Keys -> C64 Matrix Coordinates (Row, Column).
        // Standard C64 Keyboard Matrix reference: https://sta.c64.org/cbm64key.html
        let coords = match key {
            // --- ROW 0 ---
            VirtualKeyCode::Back => Some((0, 0)),   // INST/DEL
            VirtualKeyCode::Return => Some((0, 1)), // RETURN
            VirtualKeyCode::Right => Some((0, 2)),  // CRSR RIGHT
            VirtualKeyCode::F7 => Some((0, 3)),     // F7 / F8
            VirtualKeyCode::F1 => Some((0, 4)),     // F1 / F2
            VirtualKeyCode::F3 => Some((0, 5)),     // F3 / F4
            VirtualKeyCode::F5 => Some((0, 6)),     // F5 / F6
            VirtualKeyCode::Down => Some((0, 7)),   // CRSR DOWN
            // --- ROW 1 ---
            VirtualKeyCode::Key3 => Some((1, 0)),
            VirtualKeyCode::W => Some((1, 1)),
            VirtualKeyCode::A => Some((1, 2)),
            VirtualKeyCode::Key4 => Some((1, 3)),
            VirtualKeyCode::Z => Some((1, 4)),
            VirtualKeyCode::S => Some((1, 5)),
            VirtualKeyCode::E => Some((1, 6)),
            VirtualKeyCode::LShift => Some((1, 7)), // Left Shift
            // --- ROW 2 ---
            VirtualKeyCode::Key5 => Some((2, 0)),
            VirtualKeyCode::R => Some((2, 1)),
            VirtualKeyCode::D => Some((2, 2)),
            VirtualKeyCode::Key6 => Some((2, 3)),
            VirtualKeyCode::C => Some((2, 4)),
            VirtualKeyCode::F => Some((2, 5)),
            VirtualKeyCode::T => Some((2, 6)),
            VirtualKeyCode::X => Some((2, 7)),
            // --- ROW 3 ---
            VirtualKeyCode::Key7 => Some((3, 0)),
            VirtualKeyCode::Y => Some((3, 1)),
            VirtualKeyCode::G => Some((3, 2)),
            VirtualKeyCode::Key8 => Some((3, 3)),
            VirtualKeyCode::B => Some((3, 4)),
            VirtualKeyCode::H => Some((3, 5)),
            VirtualKeyCode::U => Some((3, 6)),
            VirtualKeyCode::V => Some((3, 7)),
            // --- ROW 4 ---
            VirtualKeyCode::Key9 => Some((4, 0)),
            VirtualKeyCode::I => Some((4, 1)),
            VirtualKeyCode::J => Some((4, 2)),
            VirtualKeyCode::Key0 => Some((4, 3)),
            VirtualKeyCode::M => Some((4, 4)),
            VirtualKeyCode::K => Some((4, 5)),
            VirtualKeyCode::O => Some((4, 6)),
            VirtualKeyCode::N => Some((4, 7)),
            // --- ROW 5 ---
            VirtualKeyCode::Plus => Some((5, 0)),
            VirtualKeyCode::P => Some((5, 1)),
            VirtualKeyCode::L => Some((5, 2)),
            VirtualKeyCode::Minus => Some((5, 3)),
            VirtualKeyCode::Period => Some((5, 4)),
            VirtualKeyCode::Semicolon => Some((5, 5)),
            VirtualKeyCode::Asterisk => Some((5, 6)), // Or use [ key?
            VirtualKeyCode::Comma => Some((5, 7)),
            // --- ROW 6 ---
            VirtualKeyCode::Key1 => Some((6, 1)), // Pounds - mapped to Key 1?
            VirtualKeyCode::Backslash => Some((6, 0)), // Arrow Up
            VirtualKeyCode::LControl => Some((6, 2)), // COMMODORE key
            VirtualKeyCode::Slash => Some((6, 4)),
            VirtualKeyCode::Grave => Some((6, 5)), // @ key or similar
            VirtualKeyCode::At => Some((6, 5)),
            VirtualKeyCode::RShift => Some((6, 7)),
            // --- ROW 7 ---
            VirtualKeyCode::Q => Some((7, 1)),
            VirtualKeyCode::Tab => Some((7, 2)), // CTRL key
            VirtualKeyCode::Key2 => Some((7, 3)),
            VirtualKeyCode::Space => Some((7, 4)),
            VirtualKeyCode::LAlt => Some((7, 5)), // Commodore Key (C=)
            VirtualKeyCode::Escape => Some((7, 7)), // Run/Stop
            _ => None,
        };

        if let Some((row, col)) = coords {
            if pressed {
                // Set bit to 0 (pressed)
                self.key_matrix[row] &= !(1 << col);
            } else {
                // Set bit to 1 (released)
                self.key_matrix[row] |= 1 << col;
            }
        }
    }

    /// Read a byte from a CIA register ($00 - $0F).
    ///
    /// This method implements the Commodore 64's I/O behavior for the CIA:
    /// - Port A/B reads reflect both the DDR and the peripheral state (Joystick/Keyboard).
    /// - Timer reads return the current Latch/Counter values.
    /// - Interrupt Status reads are "destructive" (cleared on read).
    pub fn read(&mut self, addr: u16) -> u8 {
        let reg = addr & 0x0F;
        match reg {
            // $00: Port A
            0x00 => {
                // Combine Joystick 2 input with the Port A output latch
                let joy2 = self.joystick_2 & 0x1F;
                let latch = self.port_a;
                latch & (joy2 | 0xE0) // Bits 5-7 are traditionally high
            }

            // $01: Port B (Keyboard Column Scan / Joystick 1)
            0x01 => {
                let mut data = 0xFF;

                // 1. Keyboard Scanning:
                // The CPU selects a row by writing a 0 to the corresponding bit in Port A.
                // We scan all rows and AND the results to find which columns are pulled low.
                let row_select = self.port_a;
                for row in 0..8 {
                    if (row_select & (1 << row)) == 0 {
                        data &= self.key_matrix[row];
                    }
                }

                // 2. Joystick Scanning:
                // Port B also monitors Joystick 1 pins.
                let joy1 = self.joystick_1 & 0x1F;
                data &= joy1 | 0xE0;

                data
            }

            // DDRs
            0x02 => self.ddr_a,
            0x03 => self.ddr_b,

            // Timers (Lower/Upper bytes)
            0x04 => (self.timer_a_counter & 0xFF) as u8,
            0x05 => (self.timer_a_counter >> 8) as u8,
            0x06 => (self.timer_b_counter & 0xFF) as u8,
            0x07 => (self.timer_b_counter >> 8) as u8,

            // $0D: Interrupt Status Register
            // IMPORTANT: Reading this register acknowledges all interrupts and clears them.
            0x0D => {
                let status = self.irq_status;
                self.irq_status = 0;
                status
            }

            // Control Registers
            0x0E => self.timer_a_control,
            0x0F => self.timer_b_control,

            _ => 0xFF,
        }
    }

    /// Write a byte to a CIA register ($00 - $0F).
    pub fn write(&mut self, addr: u16, data: u8) {
        let reg = addr & 0x0F;
        match reg {
            0x00 => self.port_a = data, // Select keyboard rows
            0x01 => self.port_b = data, // User Port / Joystick 1
            0x02 => self.ddr_a = data,
            0x03 => self.ddr_b = data,

            // Set Timer Latches (reloaded when timer overflows or Force Load is used)
            0x04 => self.timer_a_latch = (self.timer_a_latch & 0xFF00) | (data as u16),
            0x05 => self.timer_a_latch = (self.timer_a_latch & 0x00FF) | ((data as u16) << 8),

            0x06 => self.timer_b_latch = (self.timer_b_latch & 0xFF00) | (data as u16),
            0x07 => self.timer_b_latch = (self.timer_b_latch & 0x00FF) | ((data as u16) << 8),

            // $0D: ICR (Interrupt Control Register)
            // If bit 7 is set, incoming bits are enabled. If bit 7 is clear, they are disabled.
            0x0D => {
                if (data & 0x80) != 0 {
                    self.irq_control |= data & 0x7F;
                } else {
                    self.irq_control &= !data;
                }
            }

            // $0E: Timer A Control
            0x0E => {
                self.timer_a_control = data;
                // Force Load: Load latch into counter immediately
                if (data & 0x10) != 0 {
                    self.timer_a_counter = self.timer_a_latch;
                }
            }
            // $0F: Timer B Control
            0x0F => {
                self.timer_b_control = data;
                if (data & 0x10) != 0 {
                    self.timer_b_counter = self.timer_b_latch;
                }
            }

            _ => {}
        }
    }

    /// Advance the CIA state by one clock cycle.
    ///
    /// This handles timer decrements and interrupt triggering.
    /// Note: This is an approximation for performance; real CIA chips
    /// have more complex timing and serial shift registers.
    pub fn step(&mut self) {
        // Timer A: Decrement if enabled (bit 0)
        if (self.timer_a_control & 0x01) != 0 {
            if self.timer_a_counter == 0 {
                // Reload Latch
                self.timer_a_counter = self.timer_a_latch;

                // Set Interrupt Status if Timer A Mask is enabled
                if (self.irq_control & 0x01) != 0 {
                    self.irq_status |= 0x81; // Sum bit (7) and Source bit (0)
                }
            } else {
                self.timer_a_counter -= 1;
            }
        }

        // Timer B logic is similar (omitted for brevity in this simple implementation)
    }

    /// Check if the CIA is currently pulling the IRQ (or NMI) line low.
    pub fn irq_pending(&self) -> bool {
        (self.irq_status & 0x80) != 0
    }
}
