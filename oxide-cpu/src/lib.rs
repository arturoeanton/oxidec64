//! # MOS 6502/6510 CPU Emulation
//!
//! This module implements the MOS 6502 CPU, the heart of the Commodore 64.
//! The C64 actually uses the MOS 6510, which is a 6502 with an additional
//! I/O port at addresses $00 and $01 for memory bank switching.
//!
//! ## Architecture Overview
//!
//! The 6502 is an 8-bit processor with:
//! - **Registers**: A (Accumulator), X, Y (Index), SP (Stack Pointer), PC (Program Counter)
//! - **Status Flags**: N (Negative), V (Overflow), B (Break), D (Decimal), I (Interrupt), Z (Zero), C (Carry)
//! - **16-bit address bus**: Can address 64KB of memory ($0000-$FFFF)
//! - **8-bit data bus**: All data transfers are 8 bits
//!
//! ## Memory Map Relevance
//!
//! - `$0000-$00FF`: Zero Page - Fast access, fewer cycles
//! - `$0100-$01FF`: Stack - Grows downward from $01FF
//! - `$FFFA-$FFFB`: NMI vector
//! - `$FFFC-$FFFD`: Reset vector
//! - `$FFFE-$FFFF`: IRQ/BRK vector

pub mod mos6510;

pub use mos6510::Mos6510;

use bitflags::bitflags;

/// The Data and Address Bus interface.
///
/// Any component that connects to the CPU (Memory, Video chip, I/O chips)
/// must implement this trait. This abstraction allows the CPU to communicate
/// with different hardware without knowing the implementation details.
///
/// # Example
/// ```ignore
/// impl Bus for C64Memory {
///     fn read(&mut self, addr: u16) -> u8 {
///         // Handle ROM/RAM banking, I/O chips, etc.
///     }
///     fn write(&mut self, addr: u16, data: u8) {
///         // Route writes to appropriate hardware
///     }
/// }
/// ```
pub trait Bus {
    /// Read a byte from the specified 16-bit address.
    /// The implementation handles memory mapping, ROM/RAM switching, and I/O.
    fn read(&mut self, addr: u16) -> u8;

    /// Write a byte to the specified 16-bit address.
    /// Writes to ROM addresses are typically ignored or routed to RAM underneath.
    fn write(&mut self, addr: u16, data: u8);
}

/// Trait for defining model-specific CPU behavior.
///
/// The MOS 6510 (used in C64) has an internal I/O port at $00-$01 that
/// the standard 6502 doesn't have. This trait allows injecting that
/// hardware-specific logic without modifying the core 6502 implementation.
///
/// # Design Pattern
/// This is the Strategy pattern - we inject behavior at compile time
/// through generics rather than runtime polymorphism for performance.
pub trait CpuModel {
    /// Intercept a read before it goes to the external bus.
    /// Returns `Some(value)` if the model handles this address internally,
    /// or `None` to let the read proceed to the external bus.
    ///
    /// # Use Case
    /// The 6510 uses this to handle reads from $00 (DDR) and $01 (Data Port).
    fn on_read_register(&self, addr: u16) -> Option<u8> {
        let _ = addr;
        None
    }

    /// Intercept a write before it goes to the external bus.
    /// Returns `true` if the model consumed the write (don't send to bus),
    /// or `false` to let the write proceed normally.
    ///
    /// # Use Case
    /// The 6510 uses this to handle writes to $00/$01 for bank switching.
    fn on_write_register(&mut self, addr: u16, data: u8) -> bool {
        let _ = addr;
        let _ = data;
        false
    }
}

bitflags! {
    /// Processor Status Register (P)
    ///
    /// The 6502 status register is an 8-bit register where each bit represents
    /// a different condition or mode flag. These flags are set/cleared by
    /// arithmetic operations and tested by branch instructions.
    ///
    /// ```text
    /// Bit 7 6 5 4 3 2 1 0
    ///     N V - B D I Z C
    /// ```
    ///
    /// - **N (Negative)**: Set if result has bit 7 set (two's complement negative)
    /// - **V (Overflow)**: Set on signed arithmetic overflow
    /// - **U (Unused)**: Always reads as 1
    /// - **B (Break)**: Distinguishes software interrupt (BRK) from hardware (IRQ)
    /// - **D (Decimal)**: Enables BCD mode for ADC/SBC (not used in C64)
    /// - **I (Interrupt Disable)**: When set, IRQ interrupts are ignored
    /// - **Z (Zero)**: Set if result is zero
    /// - **C (Carry)**: Carry out from bit 7, or borrow complement
    #[derive(Clone, Copy, Debug, Default)]
    pub struct StatusFlags: u8 {
        const CARRY             = 0b0000_0001; // C - Bit 0
        const ZERO              = 0b0000_0010; // Z - Bit 1
        const INTERRUPT_DISABLE = 0b0000_0100; // I - Bit 2
        const DECIMAL_MODE      = 0b0000_1000; // D - Bit 3
        const BREAK             = 0b0001_0000; // B - Bit 4
        const UNUSED            = 0b0010_0000; // U - Bit 5 (always 1)
        const OVERFLOW          = 0b0100_0000; // V - Bit 6
        const NEGATIVE          = 0b1000_0000; // N - Bit 7
    }
}

/// The MOS 6502 CPU structure.
///
/// This is the generic 6502 implementation. The type parameter `M` allows
/// specialization for different 6502 variants (like the 6510 with its I/O port).
///
/// # Registers
///
/// | Register | Size | Description |
/// |----------|------|-------------|
/// | A | 8-bit | Accumulator - main arithmetic register |
/// | X | 8-bit | Index X - used for indexed addressing |
/// | Y | 8-bit | Index Y - used for indexed addressing |
/// | SP | 8-bit | Stack Pointer - points into page 1 ($0100-$01FF) |
/// | PC | 16-bit | Program Counter - next instruction address |
/// | P | 8-bit | Status register (flags) |
pub struct Mos6502<M: CpuModel> {
    /// Accumulator register - primary register for arithmetic operations
    pub a: u8,
    /// X index register - often used for loop counters and array indexing
    pub x: u8,
    /// Y index register - similar to X, with different addressing modes available
    pub y: u8,
    /// Program Counter - 16-bit pointer to the next instruction to execute
    pub pc: u16,
    /// Stack Pointer - 8-bit offset into the stack page ($0100-$01FF)
    /// Stack grows downward: push decrements SP, pull increments SP
    pub sp: u8,
    /// Processor status flags (N, V, B, D, I, Z, C)
    pub status: StatusFlags,
    /// Total cycles executed - used for timing synchronization with other chips
    pub cycles: u64,
    /// Model-specific behavior (e.g., 6510 I/O port handling)
    pub model: M,
}

impl<M: CpuModel> Mos6502<M> {
    pub fn new(model: M) -> Self {
        Mos6502 {
            a: 0,
            x: 0,
            y: 0,
            pc: 0,
            sp: 0xFD,
            status: StatusFlags::UNUSED | StatusFlags::INTERRUPT_DISABLE,
            cycles: 0,
            model,
        }
    }

    pub fn reset(&mut self, bus: &mut dyn Bus) {
        self.sp = 0xFD;
        self.status = StatusFlags::UNUSED | StatusFlags::INTERRUPT_DISABLE;
        let lo = self.read(bus, 0xFFFC) as u16;
        let hi = self.read(bus, 0xFFFD) as u16;
        self.pc = (hi << 8) | lo;
        self.cycles = 0;
    }

    /// Maskable Interrupt Request
    /// Called by VIC or CIA when they request an interrupt
    /// Only executes if INTERRUPT_DISABLE flag is clear
    pub fn irq(&mut self, bus: &mut dyn Bus) {
        // Check if interrupts are disabled
        if self.status.contains(StatusFlags::INTERRUPT_DISABLE) {
            return;
        }

        // Push PC high, PC low, and status to stack
        self.push_stack(bus, (self.pc >> 8) as u8);
        self.push_stack(bus, (self.pc & 0xFF) as u8);
        // Push status with BREAK clear (IRQ sets bit 4 to 0)
        let status_to_push =
            (self.status.bits() | StatusFlags::UNUSED.bits()) & !StatusFlags::BREAK.bits();
        self.push_stack(bus, status_to_push);

        // Set interrupt disable flag
        self.status.insert(StatusFlags::INTERRUPT_DISABLE);

        // Load IRQ vector from $FFFE/$FFFF
        let lo = self.read(bus, 0xFFFE) as u16;
        let hi = self.read(bus, 0xFFFF) as u16;
        self.pc = (hi << 8) | lo;

        self.cycles += 7;
    }

    /// Non-Maskable Interrupt
    /// Always executes, cannot be disabled
    pub fn nmi(&mut self, bus: &mut dyn Bus) {
        // Push PC high, PC low, and status to stack
        self.push_stack(bus, (self.pc >> 8) as u8);
        self.push_stack(bus, (self.pc & 0xFF) as u8);
        let status_to_push =
            (self.status.bits() | StatusFlags::UNUSED.bits()) & !StatusFlags::BREAK.bits();
        self.push_stack(bus, status_to_push);

        // Set interrupt disable flag
        self.status.insert(StatusFlags::INTERRUPT_DISABLE);

        // Load NMI vector from $FFFA/$FFFB
        let lo = self.read(bus, 0xFFFA) as u16;
        let hi = self.read(bus, 0xFFFB) as u16;
        self.pc = (hi << 8) | lo;

        self.cycles += 7;
    }

    fn push_stack(&mut self, bus: &mut dyn Bus, data: u8) {
        self.write(bus, 0x0100 | (self.sp as u16), data);
        self.sp = self.sp.wrapping_sub(1);
    }

    /// Peek at a value from the stack without removing it.
    pub fn peek_stack(&self, bus: &mut impl Bus) -> u8 {
        bus.read(0x0100 | (self.sp.wrapping_add(1) as u16))
    }

    #[allow(dead_code)]
    /// Pop a value from the hardware stack ($0101-$01FF).
    pub fn pop_stack(&mut self, bus: &mut impl Bus) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        bus.read(0x0100 | (self.sp as u16))
    }

    // --- HELPER DE LECTURA/ESCRITURA CON MODELO ---
    fn read(&self, bus: &mut dyn Bus, addr: u16) -> u8 {
        if let Some(val) = self.model.on_read_register(addr) {
            return val;
        }
        bus.read(addr)
    }

    fn write(&mut self, bus: &mut dyn Bus, addr: u16, data: u8) {
        if self.model.on_write_register(addr, data) {
            return;
        }
        bus.write(addr, data);
    }

    // --- MODOS DE DIRECCIONAMIENTO ---
    fn addr_immediate(&mut self) -> u16 {
        let addr = self.pc;
        self.pc = self.pc.wrapping_add(1);
        addr
    }

    fn addr_zero_page(&mut self, bus: &mut dyn Bus) -> u16 {
        let addr = self.read(bus, self.pc) as u16;
        self.pc = self.pc.wrapping_add(1);
        addr
    }

    fn addr_zero_page_x(&mut self, bus: &mut dyn Bus) -> u16 {
        let pos = self.read(bus, self.pc);
        self.pc = self.pc.wrapping_add(1);
        let addr = pos.wrapping_add(self.x) as u16;
        addr
    }

    fn addr_zero_page_y(&mut self, bus: &mut dyn Bus) -> u16 {
        let pos = self.read(bus, self.pc);
        self.pc = self.pc.wrapping_add(1);
        let addr = pos.wrapping_add(self.y) as u16;
        addr
    }

    fn addr_absolute(&mut self, bus: &mut dyn Bus) -> u16 {
        let lo = self.read(bus, self.pc) as u16;
        self.pc = self.pc.wrapping_add(1);
        let hi = self.read(bus, self.pc) as u16;
        self.pc = self.pc.wrapping_add(1);
        (hi << 8) | lo
    }

    fn addr_absolute_x(&mut self, bus: &mut dyn Bus) -> u16 {
        let base = self.addr_absolute(bus);
        let addr = base.wrapping_add(self.x as u16);
        if (addr & 0xFF00) != (base & 0xFF00) {
            self.cycles += 1;
        }
        addr
    }

    fn addr_absolute_y(&mut self, bus: &mut dyn Bus) -> u16 {
        let base = self.addr_absolute(bus);
        let addr = base.wrapping_add(self.y as u16);
        if (addr & 0xFF00) != (base & 0xFF00) {
            self.cycles += 1;
        }
        addr
    }

    fn addr_indirect_x(&mut self, bus: &mut dyn Bus) -> u16 {
        let base = self.read(bus, self.pc);
        self.pc = self.pc.wrapping_add(1);
        let ptr = base.wrapping_add(self.x);
        let lo = self.read(bus, ptr as u16) as u16;
        let hi = self.read(bus, ptr.wrapping_add(1) as u16) as u16;
        (hi << 8) | lo
    }

    fn addr_indirect_y(&mut self, bus: &mut dyn Bus) -> u16 {
        let base = self.read(bus, self.pc);
        self.pc = self.pc.wrapping_add(1);
        let lo = self.read(bus, base as u16) as u16;
        let hi = self.read(bus, base.wrapping_add(1) as u16) as u16;
        let deref_base = (hi << 8) | lo;
        let addr = deref_base.wrapping_add(self.y as u16);
        if (addr & 0xFF00) != (deref_base & 0xFF00) {
            self.cycles += 1;
        }
        addr
    }

    // --- LÓGICA DE INSTRUCCIONES ---
    fn update_zn(&mut self, result: u8) {
        self.status.set(StatusFlags::ZERO, result == 0);
        self.status.set(StatusFlags::NEGATIVE, result & 0x80 != 0);
    }

    fn lda(&mut self, val: u8) {
        self.a = val;
        self.update_zn(self.a);
    }
    fn ldx(&mut self, val: u8) {
        self.x = val;
        self.update_zn(self.x);
    }
    fn ldy(&mut self, val: u8) {
        self.y = val;
        self.update_zn(self.y);
    }

    fn tax(&mut self) {
        self.x = self.a;
        self.update_zn(self.x);
    }
    fn tay(&mut self) {
        self.y = self.a;
        self.update_zn(self.y);
    }
    fn txa(&mut self) {
        self.a = self.x;
        self.update_zn(self.a);
    }
    fn tya(&mut self) {
        self.a = self.y;
        self.update_zn(self.a);
    }
    fn tsx(&mut self) {
        self.x = self.sp;
        self.update_zn(self.x);
    }
    fn txs(&mut self) {
        self.sp = self.x;
    }

    fn push(&mut self, bus: &mut dyn Bus, val: u8) {
        self.write(bus, 0x0100 + self.sp as u16, val);
        self.sp = self.sp.wrapping_sub(1);
    }

    fn pop(&mut self, bus: &mut dyn Bus) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        self.read(bus, 0x0100 + self.sp as u16)
    }

    fn pha(&mut self, bus: &mut dyn Bus) {
        self.push(bus, self.a);
    }
    fn php(&mut self, bus: &mut dyn Bus) {
        self.push(bus, self.status.bits() | 0b0011_0000);
    }
    fn pla(&mut self, bus: &mut dyn Bus) {
        self.a = self.pop(bus);
        self.update_zn(self.a);
    }
    fn plp(&mut self, bus: &mut dyn Bus) {
        let flags = self.pop(bus);
        self.status =
            StatusFlags::from_bits_truncate(flags) & !StatusFlags::BREAK | StatusFlags::UNUSED;
    }

    fn adc(&mut self, val: u8) {
        let carry = if self.status.contains(StatusFlags::CARRY) {
            1
        } else {
            0
        };
        let sum = (self.a as u16) + (val as u16) + carry;
        let overflow = (!(self.a ^ val) as u16) & (self.a as u16 ^ sum) & 0x0080 != 0;
        self.status.set(StatusFlags::CARRY, sum > 0xFF);
        self.status.set(StatusFlags::ZERO, (sum & 0xFF) == 0);
        self.status.set(StatusFlags::OVERFLOW, overflow);
        self.status.set(StatusFlags::NEGATIVE, (sum & 0x80) != 0);
        self.a = sum as u8;
    }

    fn sbc(&mut self, val: u8) {
        self.adc(val ^ 0xFF);
    }

    fn compare(&mut self, reg: u8, val: u8) {
        let result = reg.wrapping_sub(val);
        self.status.set(StatusFlags::CARRY, reg >= val);
        self.update_zn(result);
    }

    fn inc(&mut self, val: u8) -> u8 {
        let res = val.wrapping_add(1);
        self.update_zn(res);
        res
    }
    fn dec(&mut self, val: u8) -> u8 {
        let res = val.wrapping_sub(1);
        self.update_zn(res);
        res
    }
    fn inx(&mut self) {
        self.x = self.x.wrapping_add(1);
        self.update_zn(self.x);
    }
    fn iny(&mut self) {
        self.y = self.y.wrapping_add(1);
        self.update_zn(self.y);
    }
    fn dex(&mut self) {
        self.x = self.x.wrapping_sub(1);
        self.update_zn(self.x);
    }
    fn dey(&mut self) {
        self.y = self.y.wrapping_sub(1);
        self.update_zn(self.y);
    }

    fn and(&mut self, val: u8) {
        self.a &= val;
        self.update_zn(self.a);
    }
    fn ora(&mut self, val: u8) {
        self.a |= val;
        self.update_zn(self.a);
    }
    fn eor(&mut self, val: u8) {
        self.a ^= val;
        self.update_zn(self.a);
    }

    fn asl(&mut self, val: u8) -> u8 {
        self.status.set(StatusFlags::CARRY, (val & 0x80) != 0);
        let res = val << 1;
        self.update_zn(res);
        res
    }
    fn lsr(&mut self, val: u8) -> u8 {
        self.status.set(StatusFlags::CARRY, (val & 0x01) != 0);
        let res = val >> 1;
        self.update_zn(res);
        res
    }
    fn rol(&mut self, val: u8) -> u8 {
        let carry = if self.status.contains(StatusFlags::CARRY) {
            1
        } else {
            0
        };
        self.status.set(StatusFlags::CARRY, (val & 0x80) != 0);
        let res = (val << 1) | carry;
        self.update_zn(res);
        res
    }
    fn ror(&mut self, val: u8) -> u8 {
        let carry = if self.status.contains(StatusFlags::CARRY) {
            0x80
        } else {
            0
        };
        self.status.set(StatusFlags::CARRY, (val & 0x01) != 0);
        let res = (val >> 1) | carry;
        self.update_zn(res);
        res
    }

    fn branch(&mut self, bus: &mut dyn Bus, condition: bool) {
        let offset = self.read(bus, self.pc) as i8;
        self.pc = self.pc.wrapping_add(1);
        if condition {
            self.cycles += 1;
            let addr = self.pc.wrapping_add(offset as u16);
            if (self.pc & 0xFF00) != (addr & 0xFF00) {
                self.cycles += 1;
            }
            self.pc = addr;
        }
    }

    // --- DECODER PRINCIPAL (STEP) ---
    pub fn step(&mut self, bus: &mut dyn Bus) {
        let opcode = self.read(bus, self.pc);
        self.pc = self.pc.wrapping_add(1);

        match opcode {
            // Load/Store
            0xA9 => {
                let addr = self.addr_immediate();
                self.lda(self.read(bus, addr));
            }
            0xA5 => {
                let addr = self.addr_zero_page(bus);
                self.lda(self.read(bus, addr));
            }
            0xB5 => {
                let addr = self.addr_zero_page_x(bus);
                self.lda(self.read(bus, addr));
            }
            0xAD => {
                let addr = self.addr_absolute(bus);
                self.lda(self.read(bus, addr));
            }
            0xBD => {
                let addr = self.addr_absolute_x(bus);
                self.lda(self.read(bus, addr));
            }
            0xB9 => {
                let addr = self.addr_absolute_y(bus);
                self.lda(self.read(bus, addr));
            }
            0xA1 => {
                let addr = self.addr_indirect_x(bus);
                self.lda(self.read(bus, addr));
            }
            0xB1 => {
                let addr = self.addr_indirect_y(bus);
                self.lda(self.read(bus, addr));
            }

            0xA2 => {
                let addr = self.addr_immediate();
                self.ldx(self.read(bus, addr));
            }
            0xA6 => {
                let addr = self.addr_zero_page(bus);
                self.ldx(self.read(bus, addr));
            }
            0xB6 => {
                let addr = self.addr_zero_page_y(bus);
                self.ldx(self.read(bus, addr));
            }
            0xAE => {
                let addr = self.addr_absolute(bus);
                self.ldx(self.read(bus, addr));
            }
            0xBE => {
                let addr = self.addr_absolute_y(bus);
                self.ldx(self.read(bus, addr));
            }

            0xA0 => {
                let addr = self.addr_immediate();
                self.ldy(self.read(bus, addr));
            }
            0xA4 => {
                let addr = self.addr_zero_page(bus);
                self.ldy(self.read(bus, addr));
            }
            0xB4 => {
                let addr = self.addr_zero_page_x(bus);
                self.ldy(self.read(bus, addr));
            }
            0xAC => {
                let addr = self.addr_absolute(bus);
                self.ldy(self.read(bus, addr));
            }
            0xBC => {
                let addr = self.addr_absolute_x(bus);
                self.ldy(self.read(bus, addr));
            }

            0x85 => {
                let addr = self.addr_zero_page(bus);
                self.write(bus, addr, self.a);
            }
            0x95 => {
                let addr = self.addr_zero_page_x(bus);
                self.write(bus, addr, self.a);
            }
            0x8D => {
                let addr = self.addr_absolute(bus);
                self.write(bus, addr, self.a);
            }
            0x9D => {
                let addr = self.addr_absolute_x(bus);
                self.write(bus, addr, self.a);
            }
            0x99 => {
                let addr = self.addr_absolute_y(bus);
                self.write(bus, addr, self.a);
            }
            0x81 => {
                let addr = self.addr_indirect_x(bus);
                self.write(bus, addr, self.a);
            }
            0x91 => {
                let addr = self.addr_indirect_y(bus);
                self.write(bus, addr, self.a);
            }

            0x86 => {
                let addr = self.addr_zero_page(bus);
                self.write(bus, addr, self.x);
            }
            0x96 => {
                let addr = self.addr_zero_page_y(bus);
                self.write(bus, addr, self.x);
            }
            0x8E => {
                let addr = self.addr_absolute(bus);
                self.write(bus, addr, self.x);
            }

            0x84 => {
                let addr = self.addr_zero_page(bus);
                self.write(bus, addr, self.y);
            }
            0x94 => {
                let addr = self.addr_zero_page_x(bus);
                self.write(bus, addr, self.y);
            }
            0x8C => {
                let addr = self.addr_absolute(bus);
                self.write(bus, addr, self.y);
            }

            // Transfers
            0xAA => self.tax(),
            0xA8 => self.tay(),
            0x8A => self.txa(),
            0x98 => self.tya(),
            0xBA => self.tsx(),
            0x9A => self.txs(),

            // Arithmetic (ADC/SBC)
            0x69 => {
                let addr = self.addr_immediate();
                self.adc(self.read(bus, addr));
            }
            0x65 => {
                let addr = self.addr_zero_page(bus);
                self.adc(self.read(bus, addr));
            }
            0x75 => {
                let addr = self.addr_zero_page_x(bus);
                self.adc(self.read(bus, addr));
            }
            0x6D => {
                let addr = self.addr_absolute(bus);
                self.adc(self.read(bus, addr));
            }
            0x7D => {
                let addr = self.addr_absolute_x(bus);
                self.adc(self.read(bus, addr));
            }
            0x79 => {
                let addr = self.addr_absolute_y(bus);
                self.adc(self.read(bus, addr));
            }
            0x61 => {
                let addr = self.addr_indirect_x(bus);
                self.adc(self.read(bus, addr));
            }
            0x71 => {
                let addr = self.addr_indirect_y(bus);
                self.adc(self.read(bus, addr));
            }

            0xE9 => {
                let addr = self.addr_immediate();
                self.sbc(self.read(bus, addr));
            }
            0xE5 => {
                let addr = self.addr_zero_page(bus);
                self.sbc(self.read(bus, addr));
            }
            0xF5 => {
                let addr = self.addr_zero_page_x(bus);
                self.sbc(self.read(bus, addr));
            }
            0xED => {
                let addr = self.addr_absolute(bus);
                self.sbc(self.read(bus, addr));
            }
            0xFD => {
                let addr = self.addr_absolute_x(bus);
                self.sbc(self.read(bus, addr));
            }
            0xF9 => {
                let addr = self.addr_absolute_y(bus);
                self.sbc(self.read(bus, addr));
            }
            0xE1 => {
                let addr = self.addr_indirect_x(bus);
                self.sbc(self.read(bus, addr));
            }
            0xF1 => {
                let addr = self.addr_indirect_y(bus);
                self.sbc(self.read(bus, addr));
            }

            // Compare
            0xC9 => {
                let addr = self.addr_immediate();
                self.compare(self.a, self.read(bus, addr));
            }
            0xC5 => {
                let addr = self.addr_zero_page(bus);
                self.compare(self.a, self.read(bus, addr));
            }
            0xD5 => {
                let addr = self.addr_zero_page_x(bus);
                self.compare(self.a, self.read(bus, addr));
            }
            0xCD => {
                let addr = self.addr_absolute(bus);
                self.compare(self.a, self.read(bus, addr));
            }
            0xDD => {
                let addr = self.addr_absolute_x(bus);
                self.compare(self.a, self.read(bus, addr));
            }
            0xD9 => {
                let addr = self.addr_absolute_y(bus);
                self.compare(self.a, self.read(bus, addr));
            }
            0xC1 => {
                let addr = self.addr_indirect_x(bus);
                self.compare(self.a, self.read(bus, addr));
            }
            0xD1 => {
                let addr = self.addr_indirect_y(bus);
                self.compare(self.a, self.read(bus, addr));
            }

            0xE0 => {
                let addr = self.addr_immediate();
                self.compare(self.x, self.read(bus, addr));
            }
            0xE4 => {
                let addr = self.addr_zero_page(bus);
                self.compare(self.x, self.read(bus, addr));
            }
            0xEC => {
                let addr = self.addr_absolute(bus);
                self.compare(self.x, self.read(bus, addr));
            }
            0xC0 => {
                let addr = self.addr_immediate();
                self.compare(self.y, self.read(bus, addr));
            }
            0xC4 => {
                let addr = self.addr_zero_page(bus);
                self.compare(self.y, self.read(bus, addr));
            }
            0xCC => {
                let addr = self.addr_absolute(bus);
                self.compare(self.y, self.read(bus, addr));
            }

            // Inc/Dec
            0xE6 => {
                let addr = self.addr_zero_page(bus);
                let v = self.read(bus, addr);
                let r = self.inc(v);
                self.write(bus, addr, r);
            }
            0xF6 => {
                let addr = self.addr_zero_page_x(bus);
                let v = self.read(bus, addr);
                let r = self.inc(v);
                self.write(bus, addr, r);
            }
            0xEE => {
                let addr = self.addr_absolute(bus);
                let v = self.read(bus, addr);
                let r = self.inc(v);
                self.write(bus, addr, r);
            }
            0xFE => {
                let addr = self.addr_absolute_x(bus);
                let v = self.read(bus, addr);
                let r = self.inc(v);
                self.write(bus, addr, r);
            }
            0xC6 => {
                let addr = self.addr_zero_page(bus);
                let v = self.read(bus, addr);
                let r = self.dec(v);
                self.write(bus, addr, r);
            }
            0xD6 => {
                let addr = self.addr_zero_page_x(bus);
                let v = self.read(bus, addr);
                let r = self.dec(v);
                self.write(bus, addr, r);
            }
            0xCE => {
                let addr = self.addr_absolute(bus);
                let v = self.read(bus, addr);
                let r = self.dec(v);
                self.write(bus, addr, r);
            }
            0xDE => {
                let addr = self.addr_absolute_x(bus);
                let v = self.read(bus, addr);
                let r = self.dec(v);
                self.write(bus, addr, r);
            }
            0xE8 => self.inx(),
            0xC8 => self.iny(),
            0xCA => self.dex(),
            0x88 => self.dey(),

            // Bitwise (AND/ORA/EOR)
            0x29 => {
                let addr = self.addr_immediate();
                self.and(self.read(bus, addr));
            }
            0x25 => {
                let addr = self.addr_zero_page(bus);
                self.and(self.read(bus, addr));
            }
            0x35 => {
                let addr = self.addr_zero_page_x(bus);
                self.and(self.read(bus, addr));
            }
            0x2D => {
                let addr = self.addr_absolute(bus);
                self.and(self.read(bus, addr));
            }
            0x3D => {
                let addr = self.addr_absolute_x(bus);
                self.and(self.read(bus, addr));
            }
            0x39 => {
                let addr = self.addr_absolute_y(bus);
                self.and(self.read(bus, addr));
            }
            0x21 => {
                let addr = self.addr_indirect_x(bus);
                self.and(self.read(bus, addr));
            }
            0x31 => {
                let addr = self.addr_indirect_y(bus);
                self.and(self.read(bus, addr));
            }

            0x09 => {
                let addr = self.addr_immediate();
                self.ora(self.read(bus, addr));
            }
            0x05 => {
                let addr = self.addr_zero_page(bus);
                self.ora(self.read(bus, addr));
            }
            0x15 => {
                let addr = self.addr_zero_page_x(bus);
                self.ora(self.read(bus, addr));
            }
            0x0D => {
                let addr = self.addr_absolute(bus);
                self.ora(self.read(bus, addr));
            }
            0x1D => {
                let addr = self.addr_absolute_x(bus);
                self.ora(self.read(bus, addr));
            }
            0x19 => {
                let addr = self.addr_absolute_y(bus);
                self.ora(self.read(bus, addr));
            }
            0x01 => {
                let addr = self.addr_indirect_x(bus);
                self.ora(self.read(bus, addr));
            }
            0x11 => {
                let addr = self.addr_indirect_y(bus);
                self.ora(self.read(bus, addr));
            }

            0x49 => {
                let addr = self.addr_immediate();
                self.eor(self.read(bus, addr));
            }
            0x45 => {
                let addr = self.addr_zero_page(bus);
                self.eor(self.read(bus, addr));
            }
            0x55 => {
                let addr = self.addr_zero_page_x(bus);
                self.eor(self.read(bus, addr));
            }
            0x4D => {
                let addr = self.addr_absolute(bus);
                self.eor(self.read(bus, addr));
            }
            0x5D => {
                let addr = self.addr_absolute_x(bus);
                self.eor(self.read(bus, addr));
            }
            0x59 => {
                let addr = self.addr_absolute_y(bus);
                self.eor(self.read(bus, addr));
            }
            0x41 => {
                let addr = self.addr_indirect_x(bus);
                self.eor(self.read(bus, addr));
            }
            0x51 => {
                let addr = self.addr_indirect_y(bus);
                self.eor(self.read(bus, addr));
            }

            // Shifts (ASL/LSR/ROL/ROR)
            0x0A => {
                self.a = self.asl(self.a);
            }
            0x06 => {
                let addr = self.addr_zero_page(bus);
                let v = self.read(bus, addr);
                let r = self.asl(v);
                self.write(bus, addr, r);
            }
            0x16 => {
                let addr = self.addr_zero_page_x(bus);
                let v = self.read(bus, addr);
                let r = self.asl(v);
                self.write(bus, addr, r);
            }
            0x0E => {
                let addr = self.addr_absolute(bus);
                let v = self.read(bus, addr);
                let r = self.asl(v);
                self.write(bus, addr, r);
            }
            0x1E => {
                let addr = self.addr_absolute_x(bus);
                let v = self.read(bus, addr);
                let r = self.asl(v);
                self.write(bus, addr, r);
            }
            0x4A => {
                self.a = self.lsr(self.a);
            }
            0x46 => {
                let addr = self.addr_zero_page(bus);
                let v = self.read(bus, addr);
                let r = self.lsr(v);
                self.write(bus, addr, r);
            }
            0x56 => {
                let addr = self.addr_zero_page_x(bus);
                let v = self.read(bus, addr);
                let r = self.lsr(v);
                self.write(bus, addr, r);
            }
            0x4E => {
                let addr = self.addr_absolute(bus);
                let v = self.read(bus, addr);
                let r = self.lsr(v);
                self.write(bus, addr, r);
            }
            0x5E => {
                let addr = self.addr_absolute_x(bus);
                let v = self.read(bus, addr);
                let r = self.lsr(v);
                self.write(bus, addr, r);
            }
            0x2A => {
                self.a = self.rol(self.a);
            }
            0x26 => {
                let addr = self.addr_zero_page(bus);
                let v = self.read(bus, addr);
                let r = self.rol(v);
                self.write(bus, addr, r);
            }
            0x36 => {
                let addr = self.addr_zero_page_x(bus);
                let v = self.read(bus, addr);
                let r = self.rol(v);
                self.write(bus, addr, r);
            }
            0x2E => {
                let addr = self.addr_absolute(bus);
                let v = self.read(bus, addr);
                let r = self.rol(v);
                self.write(bus, addr, r);
            }
            0x3E => {
                let addr = self.addr_absolute_x(bus);
                let v = self.read(bus, addr);
                let r = self.rol(v);
                self.write(bus, addr, r);
            }
            0x6A => {
                self.a = self.ror(self.a);
            }
            0x66 => {
                let addr = self.addr_zero_page(bus);
                let v = self.read(bus, addr);
                let r = self.ror(v);
                self.write(bus, addr, r);
            }
            0x76 => {
                let addr = self.addr_zero_page_x(bus);
                let v = self.read(bus, addr);
                let r = self.ror(v);
                self.write(bus, addr, r);
            }
            0x6E => {
                let addr = self.addr_absolute(bus);
                let v = self.read(bus, addr);
                let r = self.ror(v);
                self.write(bus, addr, r);
            }
            0x7E => {
                let addr = self.addr_absolute_x(bus);
                let v = self.read(bus, addr);
                let r = self.ror(v);
                self.write(bus, addr, r);
            }

            // Bits (BIT) - Me falto antes, importante para status
            0x24 => {
                let addr = self.addr_zero_page(bus);
                let val = self.read(bus, addr);
                self.status.set(StatusFlags::ZERO, (self.a & val) == 0);
                self.status.set(StatusFlags::NEGATIVE, (val & 0x80) != 0);
                self.status.set(StatusFlags::OVERFLOW, (val & 0x40) != 0);
            }
            0x2C => {
                let addr = self.addr_absolute(bus);
                let val = self.read(bus, addr);
                self.status.set(StatusFlags::ZERO, (self.a & val) == 0);
                self.status.set(StatusFlags::NEGATIVE, (val & 0x80) != 0);
                self.status.set(StatusFlags::OVERFLOW, (val & 0x40) != 0);
            }

            // Stack
            0x48 => self.pha(bus),
            0x08 => self.php(bus),
            0x68 => self.pla(bus),
            0x28 => self.plp(bus),

            // Jumps/Calls
            0x4C => {
                self.pc = self.addr_absolute(bus);
            }
            0x6C => {
                let addr = self.addr_absolute(bus);
                let lo = self.read(bus, addr) as u16;
                let hi_addr = if (addr & 0x00FF) == 0x00FF {
                    addr & 0xFF00
                } else {
                    addr + 1
                };
                let hi = self.read(bus, hi_addr) as u16;
                self.pc = (hi << 8) | lo;
            }
            0x20 => {
                let addr = self.addr_absolute(bus);
                let ret = self.pc.wrapping_sub(1);
                self.push(bus, (ret >> 8) as u8);
                self.push(bus, (ret & 0xFF) as u8);
                self.pc = addr;
            }
            0x60 => {
                let lo = self.pop(bus) as u16;
                let hi = self.pop(bus) as u16;
                self.pc = ((hi << 8) | lo).wrapping_add(1);
            }
            0x40 => {
                self.plp(bus);
                let lo = self.pop(bus) as u16;
                let hi = self.pop(bus) as u16;
                self.pc = (hi << 8) | lo;
            }

            // Branches
            0x90 => self.branch(bus, !self.status.contains(StatusFlags::CARRY)),
            0xB0 => self.branch(bus, self.status.contains(StatusFlags::CARRY)),
            0xF0 => self.branch(bus, self.status.contains(StatusFlags::ZERO)),
            0xD0 => self.branch(bus, !self.status.contains(StatusFlags::ZERO)),
            0x10 => self.branch(bus, !self.status.contains(StatusFlags::NEGATIVE)),
            0x30 => self.branch(bus, self.status.contains(StatusFlags::NEGATIVE)),
            0x50 => self.branch(bus, !self.status.contains(StatusFlags::OVERFLOW)),
            0x70 => self.branch(bus, self.status.contains(StatusFlags::OVERFLOW)),

            // Flags
            0x18 => self.status.remove(StatusFlags::CARRY),
            0x38 => self.status.insert(StatusFlags::CARRY),
            0x58 => self.status.remove(StatusFlags::INTERRUPT_DISABLE),
            0x78 => self.status.insert(StatusFlags::INTERRUPT_DISABLE),
            0xB8 => self.status.remove(StatusFlags::OVERFLOW),
            0xD8 => self.status.remove(StatusFlags::DECIMAL_MODE),
            0xF8 => self.status.insert(StatusFlags::DECIMAL_MODE),

            // System
            0xEA => {} // NOP
            0x00 => {
                // BRK
                self.pc = self.pc.wrapping_add(1);
                let ret = self.pc;
                self.push(bus, (ret >> 8) as u8);
                self.push(bus, (ret & 0xFF) as u8);
                self.push(bus, self.status.bits() | 0b0011_0000); // B flag on
                self.status.insert(StatusFlags::INTERRUPT_DISABLE);
                let lo = self.read(bus, 0xFFFE) as u16;
                let hi = self.read(bus, 0xFFFF) as u16;
                self.pc = (hi << 8) | lo;
            }

            _ => {
                // Opcodes ilegales ignorados por ahora
            }
        }
    }
}

// Dummy Model para pruebas rápidas
pub struct Standard6502;
impl CpuModel for Standard6502 {}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockBus {
        memory: [u8; 0x10000],
    }

    impl MockBus {
        fn new() -> Self {
            MockBus {
                memory: [0; 0x10000],
            }
        }
        fn load(&mut self, addr: u16, data: &[u8]) {
            for (i, &byte) in data.iter().enumerate() {
                self.memory[addr as usize + i] = byte;
            }
        }
    }

    impl Bus for MockBus {
        fn read(&mut self, addr: u16) -> u8 {
            self.memory[addr as usize]
        }
        fn write(&mut self, addr: u16, data: u8) {
            self.memory[addr as usize] = data;
        }
    }

    fn cpu() -> Mos6502<Standard6502> {
        Mos6502::new(Standard6502)
    }

    // ==================== LDA ====================
    #[test]
    fn test_lda_imm() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0xA9, 0x42]);
        c.step(&mut b);
        assert_eq!(c.a, 0x42);
        assert!(!c.status.contains(StatusFlags::ZERO));
    }
    #[test]
    fn test_lda_imm_zero() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0xA9, 0x00]);
        c.step(&mut b);
        assert_eq!(c.a, 0);
        assert!(c.status.contains(StatusFlags::ZERO));
    }
    #[test]
    fn test_lda_imm_neg() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0xA9, 0x80]);
        c.step(&mut b);
        assert!(c.status.contains(StatusFlags::NEGATIVE));
    }
    #[test]
    fn test_lda_zp() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0xA5, 0x10]);
        b.memory[0x10] = 0x77;
        c.step(&mut b);
        assert_eq!(c.a, 0x77);
    }
    #[test]
    fn test_lda_zpx() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.x = 5;
        b.load(0, &[0xB5, 0x10]);
        b.memory[0x15] = 0x88;
        c.step(&mut b);
        assert_eq!(c.a, 0x88);
    }
    #[test]
    fn test_lda_abs() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0xAD, 0x00, 0x20]);
        b.memory[0x2000] = 0x99;
        c.step(&mut b);
        assert_eq!(c.a, 0x99);
    }
    #[test]
    fn test_lda_abx() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.x = 3;
        b.load(0, &[0xBD, 0x00, 0x20]);
        b.memory[0x2003] = 0xAA;
        c.step(&mut b);
        assert_eq!(c.a, 0xAA);
    }
    #[test]
    fn test_lda_aby() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.y = 4;
        b.load(0, &[0xB9, 0x00, 0x20]);
        b.memory[0x2004] = 0xBB;
        c.step(&mut b);
        assert_eq!(c.a, 0xBB);
    }
    #[test]
    fn test_lda_indx() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.x = 2;
        b.load(0, &[0xA1, 0x10]);
        b.memory[0x12] = 0x00;
        b.memory[0x13] = 0x30;
        b.memory[0x3000] = 0xCC;
        c.step(&mut b);
        assert_eq!(c.a, 0xCC);
    }
    #[test]
    fn test_lda_indy() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.y = 5;
        b.load(0, &[0xB1, 0x20]);
        b.memory[0x20] = 0x00;
        b.memory[0x21] = 0x40;
        b.memory[0x4005] = 0xDD;
        c.step(&mut b);
        assert_eq!(c.a, 0xDD);
    }

    // ==================== LDX ====================
    #[test]
    fn test_ldx_imm() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0xA2, 0x42]);
        c.step(&mut b);
        assert_eq!(c.x, 0x42);
    }
    #[test]
    fn test_ldx_zp() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0xA6, 0x10]);
        b.memory[0x10] = 0x33;
        c.step(&mut b);
        assert_eq!(c.x, 0x33);
    }
    #[test]
    fn test_ldx_zpy() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.y = 3;
        b.load(0, &[0xB6, 0x10]);
        b.memory[0x13] = 0x44;
        c.step(&mut b);
        assert_eq!(c.x, 0x44);
    }
    #[test]
    fn test_ldx_abs() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0xAE, 0x00, 0x20]);
        b.memory[0x2000] = 0x55;
        c.step(&mut b);
        assert_eq!(c.x, 0x55);
    }
    #[test]
    fn test_ldx_aby() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.y = 2;
        b.load(0, &[0xBE, 0x00, 0x20]);
        b.memory[0x2002] = 0x66;
        c.step(&mut b);
        assert_eq!(c.x, 0x66);
    }

    // ==================== LDY ====================
    #[test]
    fn test_ldy_imm() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0xA0, 0x42]);
        c.step(&mut b);
        assert_eq!(c.y, 0x42);
    }
    #[test]
    fn test_ldy_zp() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0xA4, 0x10]);
        b.memory[0x10] = 0x77;
        c.step(&mut b);
        assert_eq!(c.y, 0x77);
    }
    #[test]
    fn test_ldy_zpx() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.x = 3;
        b.load(0, &[0xB4, 0x10]);
        b.memory[0x13] = 0x88;
        c.step(&mut b);
        assert_eq!(c.y, 0x88);
    }
    #[test]
    fn test_ldy_abs() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0xAC, 0x00, 0x20]);
        b.memory[0x2000] = 0x99;
        c.step(&mut b);
        assert_eq!(c.y, 0x99);
    }
    #[test]
    fn test_ldy_abx() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.x = 2;
        b.load(0, &[0xBC, 0x00, 0x20]);
        b.memory[0x2002] = 0xAA;
        c.step(&mut b);
        assert_eq!(c.y, 0xAA);
    }

    // ==================== STA ====================
    #[test]
    fn test_sta_zp() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x42;
        b.load(0, &[0x85, 0x10]);
        c.step(&mut b);
        assert_eq!(b.memory[0x10], 0x42);
    }
    #[test]
    fn test_sta_zpx() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x43;
        c.x = 5;
        b.load(0, &[0x95, 0x10]);
        c.step(&mut b);
        assert_eq!(b.memory[0x15], 0x43);
    }
    #[test]
    fn test_sta_abs() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x44;
        b.load(0, &[0x8D, 0x00, 0x20]);
        c.step(&mut b);
        assert_eq!(b.memory[0x2000], 0x44);
    }
    #[test]
    fn test_sta_abx() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x45;
        c.x = 3;
        b.load(0, &[0x9D, 0x00, 0x20]);
        c.step(&mut b);
        assert_eq!(b.memory[0x2003], 0x45);
    }
    #[test]
    fn test_sta_aby() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x46;
        c.y = 4;
        b.load(0, &[0x99, 0x00, 0x20]);
        c.step(&mut b);
        assert_eq!(b.memory[0x2004], 0x46);
    }
    #[test]
    fn test_sta_indx() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x47;
        c.x = 2;
        b.load(0, &[0x81, 0x10]);
        b.memory[0x12] = 0x00;
        b.memory[0x13] = 0x30;
        c.step(&mut b);
        assert_eq!(b.memory[0x3000], 0x47);
    }
    #[test]
    fn test_sta_indy() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x48;
        c.y = 5;
        b.load(0, &[0x91, 0x20]);
        b.memory[0x20] = 0x00;
        b.memory[0x21] = 0x40;
        c.step(&mut b);
        assert_eq!(b.memory[0x4005], 0x48);
    }

    // ==================== STX/STY ====================
    #[test]
    fn test_stx_zp() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.x = 0x50;
        b.load(0, &[0x86, 0x10]);
        c.step(&mut b);
        assert_eq!(b.memory[0x10], 0x50);
    }
    #[test]
    fn test_stx_zpy() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.x = 0x51;
        c.y = 3;
        b.load(0, &[0x96, 0x10]);
        c.step(&mut b);
        assert_eq!(b.memory[0x13], 0x51);
    }
    #[test]
    fn test_stx_abs() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.x = 0x52;
        b.load(0, &[0x8E, 0x00, 0x20]);
        c.step(&mut b);
        assert_eq!(b.memory[0x2000], 0x52);
    }
    #[test]
    fn test_sty_zp() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.y = 0x60;
        b.load(0, &[0x84, 0x10]);
        c.step(&mut b);
        assert_eq!(b.memory[0x10], 0x60);
    }
    #[test]
    fn test_sty_zpx() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.y = 0x61;
        c.x = 3;
        b.load(0, &[0x94, 0x10]);
        c.step(&mut b);
        assert_eq!(b.memory[0x13], 0x61);
    }
    #[test]
    fn test_sty_abs() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.y = 0x62;
        b.load(0, &[0x8C, 0x00, 0x20]);
        c.step(&mut b);
        assert_eq!(b.memory[0x2000], 0x62);
    }

    // ==================== TRANSFERS ====================
    #[test]
    fn test_tax() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x42;
        b.load(0, &[0xAA]);
        c.step(&mut b);
        assert_eq!(c.x, 0x42);
    }
    #[test]
    fn test_tay() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x43;
        b.load(0, &[0xA8]);
        c.step(&mut b);
        assert_eq!(c.y, 0x43);
    }
    #[test]
    fn test_txa() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.x = 0x44;
        b.load(0, &[0x8A]);
        c.step(&mut b);
        assert_eq!(c.a, 0x44);
    }
    #[test]
    fn test_tya() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.y = 0x45;
        b.load(0, &[0x98]);
        c.step(&mut b);
        assert_eq!(c.a, 0x45);
    }
    #[test]
    fn test_tsx() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.sp = 0xAB;
        b.load(0, &[0xBA]);
        c.step(&mut b);
        assert_eq!(c.x, 0xAB);
    }
    #[test]
    fn test_txs() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.x = 0xCD;
        b.load(0, &[0x9A]);
        c.step(&mut b);
        assert_eq!(c.sp, 0xCD);
    }

    // ==================== STACK ====================
    #[test]
    fn test_pha() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x42;
        c.sp = 0xFF;
        b.load(0, &[0x48]);
        c.step(&mut b);
        assert_eq!(b.memory[0x01FF], 0x42);
        assert_eq!(c.sp, 0xFE);
    }
    #[test]
    fn test_php() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.sp = 0xFF;
        c.status = StatusFlags::CARRY | StatusFlags::UNUSED;
        b.load(0, &[0x08]);
        c.step(&mut b);
        assert_eq!(b.memory[0x01FF] & 0x31, 0x31);
    }
    #[test]
    fn test_pla() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.sp = 0xFE;
        b.memory[0x01FF] = 0x77;
        b.load(0, &[0x68]);
        c.step(&mut b);
        assert_eq!(c.a, 0x77);
        assert_eq!(c.sp, 0xFF);
    }
    #[test]
    fn test_plp() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.sp = 0xFE;
        b.memory[0x01FF] = 0xFF;
        b.load(0, &[0x28]);
        c.step(&mut b);
        assert!(c.status.contains(StatusFlags::CARRY));
    }

    // ==================== ADC ====================
    #[test]
    fn test_adc_imm() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x10;
        b.load(0, &[0x69, 0x20]);
        c.step(&mut b);
        assert_eq!(c.a, 0x30);
        assert!(!c.status.contains(StatusFlags::CARRY));
    }
    #[test]
    fn test_adc_carry_in() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x10;
        c.status.insert(StatusFlags::CARRY);
        b.load(0, &[0x69, 0x20]);
        c.step(&mut b);
        assert_eq!(c.a, 0x31);
    }
    #[test]
    fn test_adc_carry_out() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0xFF;
        b.load(0, &[0x69, 0x01]);
        c.step(&mut b);
        assert_eq!(c.a, 0x00);
        assert!(c.status.contains(StatusFlags::CARRY));
    }
    #[test]
    fn test_adc_overflow() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x7F;
        b.load(0, &[0x69, 0x01]);
        c.step(&mut b);
        assert!(c.status.contains(StatusFlags::OVERFLOW));
    }
    #[test]
    fn test_adc_zp() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x05;
        b.load(0, &[0x65, 0x10]);
        b.memory[0x10] = 0x03;
        c.step(&mut b);
        assert_eq!(c.a, 0x08);
    }

    // ==================== SBC ====================
    #[test]
    fn test_sbc_imm() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x30;
        c.status.insert(StatusFlags::CARRY);
        b.load(0, &[0xE9, 0x10]);
        c.step(&mut b);
        assert_eq!(c.a, 0x20);
        assert!(c.status.contains(StatusFlags::CARRY));
    }
    #[test]
    fn test_sbc_borrow() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x10;
        c.status.insert(StatusFlags::CARRY);
        b.load(0, &[0xE9, 0x20]);
        c.step(&mut b);
        assert_eq!(c.a, 0xF0);
        assert!(!c.status.contains(StatusFlags::CARRY));
    }

    // ==================== CMP/CPX/CPY ====================
    #[test]
    fn test_cmp_imm_eq() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x42;
        b.load(0, &[0xC9, 0x42]);
        c.step(&mut b);
        assert!(c.status.contains(StatusFlags::ZERO));
        assert!(c.status.contains(StatusFlags::CARRY));
    }
    #[test]
    fn test_cmp_imm_gt() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x50;
        b.load(0, &[0xC9, 0x30]);
        c.step(&mut b);
        assert!(!c.status.contains(StatusFlags::ZERO));
        assert!(c.status.contains(StatusFlags::CARRY));
    }
    #[test]
    fn test_cmp_imm_lt() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x20;
        b.load(0, &[0xC9, 0x30]);
        c.step(&mut b);
        assert!(!c.status.contains(StatusFlags::CARRY));
    }
    #[test]
    fn test_cpx_imm() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.x = 0x42;
        b.load(0, &[0xE0, 0x42]);
        c.step(&mut b);
        assert!(c.status.contains(StatusFlags::ZERO));
    }
    #[test]
    fn test_cpy_imm() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.y = 0x42;
        b.load(0, &[0xC0, 0x42]);
        c.step(&mut b);
        assert!(c.status.contains(StatusFlags::ZERO));
    }

    // ==================== INC/DEC ====================
    #[test]
    fn test_inc_zp() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.memory[0x10] = 0x41;
        b.load(0, &[0xE6, 0x10]);
        c.step(&mut b);
        assert_eq!(b.memory[0x10], 0x42);
    }
    #[test]
    fn test_dec_zp() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.memory[0x10] = 0x43;
        b.load(0, &[0xC6, 0x10]);
        c.step(&mut b);
        assert_eq!(b.memory[0x10], 0x42);
    }
    #[test]
    fn test_inx() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.x = 0x41;
        b.load(0, &[0xE8]);
        c.step(&mut b);
        assert_eq!(c.x, 0x42);
    }
    #[test]
    fn test_iny() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.y = 0x41;
        b.load(0, &[0xC8]);
        c.step(&mut b);
        assert_eq!(c.y, 0x42);
    }
    #[test]
    fn test_dex() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.x = 0x43;
        b.load(0, &[0xCA]);
        c.step(&mut b);
        assert_eq!(c.x, 0x42);
    }
    #[test]
    fn test_dey() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.y = 0x43;
        b.load(0, &[0x88]);
        c.step(&mut b);
        assert_eq!(c.y, 0x42);
    }

    // ==================== AND/ORA/EOR ====================
    #[test]
    fn test_and_imm() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0xFF;
        b.load(0, &[0x29, 0x0F]);
        c.step(&mut b);
        assert_eq!(c.a, 0x0F);
    }
    #[test]
    fn test_ora_imm() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0xF0;
        b.load(0, &[0x09, 0x0F]);
        c.step(&mut b);
        assert_eq!(c.a, 0xFF);
    }
    #[test]
    fn test_eor_imm() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0xFF;
        b.load(0, &[0x49, 0x0F]);
        c.step(&mut b);
        assert_eq!(c.a, 0xF0);
    }

    // ==================== SHIFTS ====================
    #[test]
    fn test_asl_acc() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x40;
        b.load(0, &[0x0A]);
        c.step(&mut b);
        assert_eq!(c.a, 0x80);
        assert!(!c.status.contains(StatusFlags::CARRY));
    }
    #[test]
    fn test_asl_carry() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x80;
        b.load(0, &[0x0A]);
        c.step(&mut b);
        assert_eq!(c.a, 0x00);
        assert!(c.status.contains(StatusFlags::CARRY));
    }
    #[test]
    fn test_lsr_acc() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x02;
        b.load(0, &[0x4A]);
        c.step(&mut b);
        assert_eq!(c.a, 0x01);
        assert!(!c.status.contains(StatusFlags::CARRY));
    }
    #[test]
    fn test_lsr_carry() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x01;
        b.load(0, &[0x4A]);
        c.step(&mut b);
        assert_eq!(c.a, 0x00);
        assert!(c.status.contains(StatusFlags::CARRY));
    }
    #[test]
    fn test_rol_acc() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x40;
        c.status.insert(StatusFlags::CARRY);
        b.load(0, &[0x2A]);
        c.step(&mut b);
        assert_eq!(c.a, 0x81);
    }
    #[test]
    fn test_ror_acc() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x02;
        c.status.insert(StatusFlags::CARRY);
        b.load(0, &[0x6A]);
        c.step(&mut b);
        assert_eq!(c.a, 0x81);
    }

    // ==================== BIT ====================
    #[test]
    fn test_bit_zp() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0x0F;
        b.memory[0x10] = 0xF0;
        b.load(0, &[0x24, 0x10]);
        c.step(&mut b);
        assert!(c.status.contains(StatusFlags::ZERO));
        assert!(c.status.contains(StatusFlags::NEGATIVE));
        assert!(c.status.contains(StatusFlags::OVERFLOW));
    }
    #[test]
    fn test_bit_abs() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.a = 0xFF;
        b.memory[0x2000] = 0x80;
        b.load(0, &[0x2C, 0x00, 0x20]);
        c.step(&mut b);
        assert!(!c.status.contains(StatusFlags::ZERO));
        assert!(c.status.contains(StatusFlags::NEGATIVE));
    }

    // ==================== JUMPS ====================
    #[test]
    fn test_jmp_abs() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0x4C, 0x00, 0x20]);
        c.step(&mut b);
        assert_eq!(c.pc, 0x2000);
    }
    #[test]
    fn test_jmp_ind() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0x6C, 0x00, 0x20]);
        b.memory[0x2000] = 0x34;
        b.memory[0x2001] = 0x12;
        c.step(&mut b);
        assert_eq!(c.pc, 0x1234);
    }
    #[test]
    fn test_jsr() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.sp = 0xFF;
        b.load(0, &[0x20, 0x00, 0x20]);
        c.step(&mut b);
        assert_eq!(c.pc, 0x2000);
        assert_eq!(b.memory[0x01FF], 0x00);
        assert_eq!(b.memory[0x01FE], 0x02);
    }
    #[test]
    fn test_rts() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.sp = 0xFD;
        b.memory[0x01FE] = 0xFF;
        b.memory[0x01FF] = 0x10;
        b.load(0, &[0x60]);
        c.step(&mut b);
        assert_eq!(c.pc, 0x1100);
    }
    #[test]
    fn test_rti() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.sp = 0xFC;
        b.memory[0x01FD] = StatusFlags::CARRY.bits() | StatusFlags::UNUSED.bits();
        b.memory[0x01FE] = 0x00;
        b.memory[0x01FF] = 0x20;
        b.load(0, &[0x40]);
        c.step(&mut b);
        assert_eq!(c.pc, 0x2000);
        assert!(c.status.contains(StatusFlags::CARRY));
    }

    // ==================== BRANCHES ====================
    #[test]
    fn test_bcc_taken() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.status.remove(StatusFlags::CARRY);
        b.load(0, &[0x90, 0x10]);
        c.step(&mut b);
        assert_eq!(c.pc, 0x12);
    }
    #[test]
    fn test_bcc_not_taken() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.status.insert(StatusFlags::CARRY);
        b.load(0, &[0x90, 0x10]);
        c.step(&mut b);
        assert_eq!(c.pc, 0x02);
    }
    #[test]
    fn test_bcs_taken() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.status.insert(StatusFlags::CARRY);
        b.load(0, &[0xB0, 0x10]);
        c.step(&mut b);
        assert_eq!(c.pc, 0x12);
    }
    #[test]
    fn test_beq_taken() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.status.insert(StatusFlags::ZERO);
        b.load(0, &[0xF0, 0x10]);
        c.step(&mut b);
        assert_eq!(c.pc, 0x12);
    }
    #[test]
    fn test_bne_taken() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.status.remove(StatusFlags::ZERO);
        b.load(0, &[0xD0, 0x10]);
        c.step(&mut b);
        assert_eq!(c.pc, 0x12);
    }
    #[test]
    fn test_bpl_taken() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.status.remove(StatusFlags::NEGATIVE);
        b.load(0, &[0x10, 0x10]);
        c.step(&mut b);
        assert_eq!(c.pc, 0x12);
    }
    #[test]
    fn test_bmi_taken() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.status.insert(StatusFlags::NEGATIVE);
        b.load(0, &[0x30, 0x10]);
        c.step(&mut b);
        assert_eq!(c.pc, 0x12);
    }
    #[test]
    fn test_bvc_taken() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.status.remove(StatusFlags::OVERFLOW);
        b.load(0, &[0x50, 0x10]);
        c.step(&mut b);
        assert_eq!(c.pc, 0x12);
    }
    #[test]
    fn test_bvs_taken() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.status.insert(StatusFlags::OVERFLOW);
        b.load(0, &[0x70, 0x10]);
        c.step(&mut b);
        assert_eq!(c.pc, 0x12);
    }
    #[test]
    fn test_branch_backward() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.pc = 0x20;
        c.status.insert(StatusFlags::ZERO);
        b.load(0x20, &[0xF0, 0xFE]);
        c.step(&mut b); // -2
        assert_eq!(c.pc, 0x20);
    }

    // ==================== FLAGS ====================
    #[test]
    fn test_clc() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.status.insert(StatusFlags::CARRY);
        b.load(0, &[0x18]);
        c.step(&mut b);
        assert!(!c.status.contains(StatusFlags::CARRY));
    }
    #[test]
    fn test_sec() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0x38]);
        c.step(&mut b);
        assert!(c.status.contains(StatusFlags::CARRY));
    }
    #[test]
    fn test_cli() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.status.insert(StatusFlags::INTERRUPT_DISABLE);
        b.load(0, &[0x58]);
        c.step(&mut b);
        assert!(!c.status.contains(StatusFlags::INTERRUPT_DISABLE));
    }
    #[test]
    fn test_sei() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.status.remove(StatusFlags::INTERRUPT_DISABLE);
        b.load(0, &[0x78]);
        c.step(&mut b);
        assert!(c.status.contains(StatusFlags::INTERRUPT_DISABLE));
    }
    #[test]
    fn test_clv() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.status.insert(StatusFlags::OVERFLOW);
        b.load(0, &[0xB8]);
        c.step(&mut b);
        assert!(!c.status.contains(StatusFlags::OVERFLOW));
    }
    #[test]
    fn test_cld() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.status.insert(StatusFlags::DECIMAL_MODE);
        b.load(0, &[0xD8]);
        c.step(&mut b);
        assert!(!c.status.contains(StatusFlags::DECIMAL_MODE));
    }
    #[test]
    fn test_sed() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0xF8]);
        c.step(&mut b);
        assert!(c.status.contains(StatusFlags::DECIMAL_MODE));
    }

    // ==================== SYSTEM ====================
    #[test]
    fn test_nop() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.load(0, &[0xEA]);
        c.step(&mut b);
        assert_eq!(c.pc, 0x01);
    }
    #[test]
    fn test_brk() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.sp = 0xFF;
        b.memory[0xFFFE] = 0x00;
        b.memory[0xFFFF] = 0x80;
        b.load(0, &[0x00]);
        c.step(&mut b);
        assert_eq!(c.pc, 0x8000);
        assert!(c.status.contains(StatusFlags::INTERRUPT_DISABLE));
    }

    // ==================== RESET ====================
    #[test]
    fn test_reset() {
        let mut c = cpu();
        let mut b = MockBus::new();
        b.memory[0xFFFC] = 0x00;
        b.memory[0xFFFD] = 0xC0;
        c.reset(&mut b);
        assert_eq!(c.pc, 0xC000);
        assert_eq!(c.sp, 0xFD);
    }

    // ==================== IRQ ====================
    #[test]
    fn test_irq_executes_when_enabled() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.pc = 0x0200;
        c.sp = 0xFF;
        c.status.remove(StatusFlags::INTERRUPT_DISABLE); // Enable IRQ
        b.memory[0xFFFE] = 0x00;
        b.memory[0xFFFF] = 0x80;
        c.irq(&mut b);
        assert_eq!(c.pc, 0x8000);
        assert!(c.status.contains(StatusFlags::INTERRUPT_DISABLE));
        assert_eq!(c.sp, 0xFC); // 3 bytes pushed
    }

    #[test]
    fn test_irq_ignored_when_disabled() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.pc = 0x0200;
        c.sp = 0xFF;
        c.status.insert(StatusFlags::INTERRUPT_DISABLE); // Disable IRQ
        c.irq(&mut b);
        assert_eq!(c.pc, 0x0200); // PC unchanged
        assert_eq!(c.sp, 0xFF); // Stack unchanged
    }

    // ==================== NMI ====================
    #[test]
    fn test_nmi_always_executes() {
        let mut c = cpu();
        let mut b = MockBus::new();
        c.pc = 0x0200;
        c.sp = 0xFF;
        c.status.insert(StatusFlags::INTERRUPT_DISABLE); // Even with IRQ disabled
        b.memory[0xFFFA] = 0x00;
        b.memory[0xFFFB] = 0x90;
        c.nmi(&mut b);
        assert_eq!(c.pc, 0x9000);
        assert_eq!(c.sp, 0xFC); // 3 bytes pushed
    }
}
