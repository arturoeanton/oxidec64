# OxideC64 - POC Edition

A **Commodore 64 emulator** written in Rust, created as a **Proof of Concept** to demonstrate the capabilities of [Antigravity](https://deepmind.google/technologies/gemini/), Google DeepMind's advanced AI coding assistant.

> **Note**: This project is primarily an educational resource. It aims to help developers understand both **8-bit computer emulation** concepts and **Rust programming** patterns through well-documented, readable code.

## 🎯 Purpose

This emulator was developed with three main goals:

1. **Demonstrate AI-Assisted Development**: Show what's achievable using Antigravity for a complex systems programming project
2. **Educational Resource**: Provide a codebase that explains emulation concepts through dense, beginner-friendly documentation
3. **Learn Rust**: Serve as a practical example of Rust idioms, memory safety, and systems programming

## 🏗️ Architecture

The emulator is organized as a Cargo workspace with specialized crates:

```
oxidec64/
├── oxide-cpu/      # MOS 6510 CPU emulation (6502 + I/O port)
├── oxide-vic/      # VIC-II graphics chip emulation
├── oxide-mem/      # Memory management and bank switching
├── oxide-input/    # CIA chips (keyboard, joystick, timers)
├── oxide-video/    # Screen rendering and display
└── oxide-system/   # Main integration and event loop
```

### Component Overview

| Crate | Description |
|-------|-------------|
| `oxide-cpu` | Implements the MOS 6510 CPU with all official opcodes, addressing modes, and the processor I/O port |
| `oxide-vic` | VIC-II chip: raster timing, text mode, bitmap modes (hires/multicolor), sprites, and color palettes |
| `oxide-mem` | C64 memory map: 64KB RAM, ROM banking, I/O area mapping, and color RAM |
| `oxide-input` | Dual CIA chips: keyboard matrix scanning, joystick input, and timer interrupts |
| `oxide-video` | Display output using `pixels` crate with `wgpu` GPU acceleration |
| `oxide-system` | Main loop, PRG file loading, and component integration |

## 🚀 Quick Start

### Prerequisites

- Rust toolchain (stable)
- C64 ROM files (not included due to copyright):
  - `roms/kernal.bin` - KERNAL ROM (8KB)
  - `roms/basic.bin` - BASIC ROM (8KB)
  - `roms/chargen.bin` - Character ROM (4KB)

### Building

```bash
git clone https://github.com/arturoeanton/oxidec64.git
cd oxidec64
cargo build --release
```

### Running

```bash
cargo run --release
```

### Loading Programs

- **Drag & Drop**: Simply drag a `.prg` file onto the emulator window
- Programs at `$0801` (BASIC) auto-run with `RUN`
- Programs at `$C000` auto-run with `SYS 49152`

### Controls

| Key | Function |
|-----|----------|
| F12 | Hard Reset |
| Arrow Keys | Cursor/Joystick |
| Standard Keys | C64 Keyboard |

## 📚 Learning Resources

Each source file is heavily documented to explain:

- **What** the code does (the functionality)
- **Why** it's implemented that way (design decisions)
- **How** it relates to real C64 hardware (emulation accuracy)

### Recommended Reading Order

1. `oxide-cpu/src/lib.rs` - Start with the CPU to understand instruction execution
2. `oxide-mem/src/lib.rs` - Learn about the C64's memory architecture
3. `oxide-vic/src/lib.rs` - Explore graphics rendering
4. `oxide-input/src/lib.rs` - Understand I/O handling
5. `oxide-system/src/main.rs` - See how everything integrates

## ⚠️ Limitations

This is a **Proof of Concept**, not a production emulator. Current limitations:

- **No SID audio** - Sound chip is not implemented
- **Partial CIA timing** - Timer accuracy is approximate
- **No tape/disk** - Only PRG file loading supported
- **Some BASIC programs may not work** - Complex timing requirements
- **No undocumented opcodes** - Only official 6502 instructions

See [STATUS.md](STATUS.md) for detailed implementation status.

## 🛠️ Technical Details

### Memory Map

```
$0000-$00FF  Zero Page (fast access)
$0100-$01FF  Stack
$0200-$03FF  System variables
$0400-$07FF  Screen memory (default)
$0800-$9FFF  BASIC program area
$A000-$BFFF  BASIC ROM / RAM
$C000-$CFFF  RAM
$D000-$DFFF  I/O Area / Char ROM / RAM
$E000-$FFFF  KERNAL ROM / RAM
```

### VIC-II Graphics Modes

| Mode | Resolution | Colors | Description |
|------|-----------|--------|-------------|
| Text | 40×25 chars | 16 | Standard character mode |
| Hires Bitmap | 320×200 | 2 per 8×8 | High resolution graphics |
| Multicolor Bitmap | 160×200 | 4 per 4×8 | Lower res, more colors |
| Multicolor Text | 40×25 | 4 per char | Colored characters |

### Bank Switching

The C64 uses a complex banking system:
- CPU $01 register controls ROM/RAM visibility
- CIA2 $DD00 controls VIC-II's 16KB view of memory
- Character ROM appears at $1000-$1FFF in VIC banks 0 and 2

## 🙏 Acknowledgments

- **Antigravity/Gemini** by Google DeepMind - AI coding assistant used throughout development
- The C64 preservation community for documentation
- [64doc.txt](http://www.zimmers.net/cbmpics/cbm/c64/vic-ii.txt) - VIC-II documentation

## 📄 License

This project is open source. ROM files are copyrighted by their respective owners and not included.

---

*Built with ❤️ and AI assistance*
