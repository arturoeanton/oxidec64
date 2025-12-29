/// Emulación precisa del MOS 6510 (Commodore 64).
/// Maneja la lógica tri-state de los pines de I/O en $00 y $01.
use crate::CpuModel;

#[derive(Debug, Clone)]
pub struct Mos6510 {
    /// $00: Data Direction Register.
    /// 0 = Input (Entrada/Alta Impedancia), 1 = Output (Salida).
    pub ddr: u8,

    /// El "Output Latch" interno.
    /// Cuando la CPU escribe en $01, el valor se guarda aquí SIEMPRE,
    /// sin importar si el DDR dice que es entrada o salida.
    output_latch: u8,

    /// El estado eléctrico externo de los pines (Input pins).
    /// Aquí conectamos el sensor del Cassette (Bit 4) u otras señales.
    /// Por defecto, gracias a los pull-ups, los bits desconectados son 1.
    input_pins: u8,
}

impl Mos6510 {
    pub fn new() -> Self {
        Mos6510 {
            ddr: 0x00, // Al inicio, todo es entrada (seguridad eléctrica)
            output_latch: 0x00,
            // En C64, los pines de entrada tienen Pull-Ups.
            // Si no conectamos nada, leen '1'.
            input_pins: 0xFF,
        }
    }

    /// Método para que el Hardware externo (ej: Datasette) cambie el estado de un pin.
    /// Ejemplo: Cuando el usuario presiona "Play" en la cassettera, el bit 4 baja a 0.
    pub fn set_cassette_sense(&mut self, pressed: bool) {
        if pressed {
            self.input_pins &= !(1 << 4); // Bit 4 a tierra (0)
        } else {
            self.input_pins |= 1 << 4; // Bit 4 a voltaje (1 - pullup)
        }
    }

    /// Obtiene el valor real que ven los chips externos (como la PLA o el Motor de Cinta).
    /// Lógica: (Latch AND DDR) OR (InputPins AND NOT DDR)
    /// Es decir: Si es salida, devuelve el latch. Si es entrada, devuelve el pin externo.
    pub fn get_port_state(&self) -> u8 {
        let outputs = self.output_latch & self.ddr;
        let inputs = self.input_pins & !self.ddr;
        outputs | inputs
    }

    /// Helper específico para la C64: Devuelve los bits de configuración de memoria (0-2).
    /// Usaremos esto en `oxide-mem` para saber qué ROMs activar.
    pub fn get_banking_bits(&self) -> u8 {
        // Los bits 0, 1 y 2 son LORAM, HIRAM, CHAREN.
        self.get_port_state() & 0x07
    }
}

impl CpuModel for Mos6510 {
    fn on_read_register(&self, addr: u16) -> Option<u8> {
        match addr {
            // Lectura del DDR ($00): Devuelve el valor tal cual.
            0x0000 => Some(self.ddr),

            // Lectura del Puerto ($01): Aquí está la magia eléctrica.
            // No devolvemos simplemente "lo que escribiste".
            // Devolvemos la mezcla de lo que está saliendo y lo que está entrando.
            0x0001 => Some(self.get_port_state()),

            _ => None,
        }
    }

    fn on_write_register(&mut self, addr: u16, data: u8) -> bool {
        match addr {
            // Escritura en DDR ($00)
            0x0000 => {
                self.ddr = data;
                // Nota: Al cambiar la dirección, el estado efectivo del puerto cambia
                // instantáneamente. El sistema debe reaccionar en el siguiente ciclo.
                true
            }

            // Escritura en Puerto ($01)
            0x0001 => {
                // Escribimos en el LATCH, no directamente en los pines.
                // El DDR decidirá luego si este valor sale al mundo o se ignora.
                // Además, los bits 6 y 7 del 6510 siempre son 0 o definidos por hardware.
                self.output_latch = data;
                true
            }

            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bus, Mos6502};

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

    // ==================== MOS 6510 UNIT TESTS ====================

    #[test]
    fn test_mos6510_new() {
        let m = Mos6510::new();
        assert_eq!(m.ddr, 0x00);
        assert_eq!(m.get_port_state(), 0xFF); // Pull-ups
    }

    #[test]
    fn test_mos6510_ddr_write() {
        let mut m = Mos6510::new();
        m.on_write_register(0x0000, 0x2F);
        assert_eq!(m.ddr, 0x2F);
    }

    #[test]
    fn test_mos6510_ddr_read() {
        let mut m = Mos6510::new();
        m.ddr = 0x37;
        assert_eq!(m.on_read_register(0x0000), Some(0x37));
    }

    #[test]
    fn test_mos6510_port_write_latch() {
        let mut m = Mos6510::new();
        m.on_write_register(0x0001, 0xAB);
        // With DDR=0 (all inputs), port state should still be pull-ups
        assert_eq!(m.get_port_state(), 0xFF);
    }

    #[test]
    fn test_mos6510_port_output_mode() {
        let mut m = Mos6510::new();
        m.ddr = 0xFF; // All outputs
        m.on_write_register(0x0001, 0x37);
        assert_eq!(m.get_port_state(), 0x37);
        assert_eq!(m.on_read_register(0x0001), Some(0x37));
    }

    #[test]
    fn test_mos6510_port_mixed_mode() {
        let mut m = Mos6510::new();
        // Bits 0-2 outputs, bits 3-7 inputs
        m.ddr = 0x07;
        m.on_write_register(0x0001, 0xFF);
        // Output bits: latch & ddr = 0xFF & 0x07 = 0x07
        // Input bits: input_pins & !ddr = 0xFF & 0xF8 = 0xF8
        // Combined: 0x07 | 0xF8 = 0xFF
        assert_eq!(m.get_port_state(), 0xFF);
    }

    #[test]
    fn test_mos6510_port_mixed_with_low_inputs() {
        let mut m = Mos6510::new();
        m.ddr = 0x07; // bits 0-2 outputs
        m.input_pins = 0x00; // All inputs low
        m.on_write_register(0x0001, 0x05); // Write 0x05 to latch
                                           // Output: 0x05 & 0x07 = 0x05
                                           // Input: 0x00 & 0xF8 = 0x00
        assert_eq!(m.get_port_state(), 0x05);
    }

    #[test]
    fn test_mos6510_cassette_sense_pressed() {
        let mut m = Mos6510::new();
        m.set_cassette_sense(true); // Pressed = bit 4 low
        assert_eq!(m.input_pins & 0x10, 0x00);
    }

    #[test]
    fn test_mos6510_cassette_sense_released() {
        let mut m = Mos6510::new();
        m.set_cassette_sense(true);
        m.set_cassette_sense(false); // Released = bit 4 high
        assert_eq!(m.input_pins & 0x10, 0x10);
    }

    #[test]
    fn test_mos6510_banking_bits() {
        let mut m = Mos6510::new();
        m.ddr = 0x07; // bits 0-2 as outputs
        m.on_write_register(0x0001, 0x05); // LORAM=1, HIRAM=0, CHAREN=1
        assert_eq!(m.get_banking_bits(), 0x05);
    }

    #[test]
    fn test_mos6510_banking_bits_all_on() {
        let mut m = Mos6510::new();
        m.ddr = 0x07;
        m.on_write_register(0x0001, 0x07);
        assert_eq!(m.get_banking_bits(), 0x07);
    }

    #[test]
    fn test_mos6510_non_intercepted_address() {
        let m = Mos6510::new();
        assert_eq!(m.on_read_register(0x0002), None);
        assert_eq!(m.on_read_register(0x1000), None);
    }

    #[test]
    fn test_mos6510_write_non_intercepted() {
        let mut m = Mos6510::new();
        assert!(!m.on_write_register(0x0002, 0x42));
        assert!(!m.on_write_register(0x1000, 0x42));
    }

    // ==================== INTEGRATED CPU + 6510 TESTS ====================

    #[test]
    fn test_cpu_with_6510_read_ddr() {
        let mut cpu = Mos6502::new(Mos6510::new());
        let mut bus = MockBus::new();
        cpu.pc = 0x0200; // Start from safe address
                         // LDA $00 (read DDR)
        bus.load(0x0200, &[0xA5, 0x00]);
        cpu.step(&mut bus);
        assert_eq!(cpu.a, 0x00); // DDR starts at 0
    }

    #[test]
    fn test_cpu_with_6510_read_port() {
        let mut cpu = Mos6502::new(Mos6510::new());
        let mut bus = MockBus::new();
        cpu.pc = 0x0200;
        // LDA $01 (read port - should be 0xFF due to pull-ups)
        bus.load(0x0200, &[0xA5, 0x01]);
        cpu.step(&mut bus);
        assert_eq!(cpu.a, 0xFF);
    }

    #[test]
    fn test_cpu_with_6510_write_ddr() {
        let mut cpu = Mos6502::new(Mos6510::new());
        let mut bus = MockBus::new();
        cpu.pc = 0x0200;
        cpu.a = 0x2F;
        // STA $00 (write DDR)
        bus.load(0x0200, &[0x85, 0x00]);
        cpu.step(&mut bus);
        assert_eq!(cpu.model.ddr, 0x2F);
    }

    #[test]
    fn test_cpu_with_6510_write_port() {
        let mut cpu = Mos6502::new(Mos6510::new());
        let mut bus = MockBus::new();
        cpu.pc = 0x0200;
        // Set DDR to all outputs first
        cpu.model.ddr = 0xFF;
        cpu.a = 0x37;
        // STA $01 (write port)
        bus.load(0x0200, &[0x85, 0x01]);
        cpu.step(&mut bus);
        assert_eq!(cpu.model.get_port_state(), 0x37);
    }

    #[test]
    fn test_cpu_with_6510_banking_sequence() {
        let mut cpu = Mos6502::new(Mos6510::new());
        let mut bus = MockBus::new();
        cpu.pc = 0x0200;
        // Typical C64 banking setup:
        // LDA #$2F ; DDR = all low 5 bits as outputs
        // STA $00
        // LDA #$37 ; Default banking config
        // STA $01
        bus.load(
            0x0200,
            &[
                0xA9, 0x2F, // LDA #$2F
                0x85, 0x00, // STA $00
                0xA9, 0x37, // LDA #$37
                0x85, 0x01, // STA $01
            ],
        );
        cpu.step(&mut bus); // LDA #$2F
        cpu.step(&mut bus); // STA $00
        cpu.step(&mut bus); // LDA #$37
        cpu.step(&mut bus); // STA $01

        assert_eq!(cpu.model.ddr, 0x2F);
        assert_eq!(cpu.model.get_banking_bits(), 0x07); // bits 0-2 from output
    }
}
