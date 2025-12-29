# OxideC64 Implementation Status

This document tracks the implementation status of all C64 components.

> **Legend**: ✅ Complete | 🟡 Partial | ❌ Not Implemented

---

## CPU (MOS 6510)

| Feature | Status | Notes |
|---------|--------|-------|
| Official Opcodes | ✅ | All 151 documented instructions |
| Addressing Modes | ✅ | All 13 modes implemented |
| Interrupt Handling | ✅ | IRQ, NMI, BRK supported |
| Processor Port ($00-$01) | ✅ | ROM/RAM banking control |
| Cycle Counting | 🟡 | Accurate counts, no page-cross penalties |
| Undocumented Opcodes | ❌ | Not implemented |

---

## VIC-II (Video)

| Feature | Status | Notes |
|---------|--------|-------|
| Text Mode (Standard) | ✅ | 40×25 characters |
| Text Mode (Multicolor) | ✅ | 4 colors per character |
| Hires Bitmap | ✅ | 320×200, 2 colors per cell |
| Multicolor Bitmap | ✅ | 160×200, 4 colors per cell |
| Sprites | 🟡 | Basic rendering, no collision |
| Raster Interrupts | 🟡 | Interrupt fires, timing approximate |
| Border | ✅ | Correct border colors |
| Bank Switching | ✅ | All 4 VIC banks work |
| Character ROM | ✅ | Visible in banks 0 and 2 |
| Scroll Registers | ❌ | XSCROLL/YSCROLL not applied |
| Sprite-Background Priority | ❌ | |
| Sprite Collisions | ❌ | |
| Extended Color Mode | ❌ | |
| Bad Lines | ❌ | Not emulated |

---

## Memory

| Feature | Status | Notes |
|---------|--------|-------|
| 64KB RAM | ✅ | Full RAM emulated |
| BASIC ROM | ✅ | $A000-$BFFF |
| KERNAL ROM | ✅ | $E000-$FFFF |
| Character ROM | ✅ | $D000-$DFFF (when I/O off) |
| Color RAM | ✅ | $D800-$DBFF, 4-bit |
| Bank Switching ($01) | ✅ | ROM/RAM/IO visibility |
| VIC Memory View | ✅ | Separate from CPU view |

---

## CIA (6526)

### CIA1 ($DC00) - Keyboard/Joystick

| Feature | Status | Notes |
|---------|--------|-------|
| Keyboard Matrix | ✅ | Full 8×8 matrix |
| Joystick Port 1 | 🟡 | Basic support |
| Joystick Port 2 | 🟡 | Basic support |
| Timer A | ✅ | Count down, IRQ |
| Timer B | 🟡 | Basic implementation |
| Time of Day Clock | ❌ | |

### CIA2 ($DD00) - VIC Bank/Serial

| Feature | Status | Notes |
|---------|--------|-------|
| VIC Bank Selection | ✅ | Bits 0-1 of Port A |
| Timer A | 🟡 | Basic implementation |
| Serial Port | ❌ | |
| NMI Generation | ❌ | |

---

## SID (6581/8580)

| Feature | Status | Notes |
|---------|--------|-------|
| Voice 1-3 | ❌ | Not implemented |
| Filters | ❌ | Not implemented |
| ADSR | ❌ | Not implemented |
| Ring Modulation | ❌ | Not implemented |
| Sync | ❌ | Not implemented |

**Note**: SID audio is not available in this POC.

---

## Peripherals

| Feature | Status | Notes |
|---------|--------|-------|
| PRG File Loading | ✅ | Drag & drop support |
| BASIC Auto-Run | ✅ | Injects "RUN" command |
| ML Auto-Run ($C000) | ✅ | Injects "SYS 49152" |
| Tape Drive | ❌ | |
| Disk Drive (1541) | ❌ | |
| Cartridges | ❌ | |

---

## Known Issues

1. **Some BASIC programs don't display correctly**: Programs that rely on specific timing or advanced features may not work properly.

2. **No audio**: The SID chip is not implemented.

3. **Approximate timing**: While cycle counts are tracked, precise sub-cycle timing (like badlines) is not emulated.

4. **Scroll registers ignored**: XSCROLL and YSCROLL values in $D016/$D011 are read but not applied to rendering.

---

## Test Results

| Test | Result |
|------|--------|
| Boot to READY prompt | ✅ Pass |
| Keyboard input | ✅ Pass |
| BASIC program execution | ✅ Pass |
| Bitmap mode (hires) | ✅ Pass |
| Bitmap mode (multicolor) | ✅ Pass |
| Custom characters | 🟡 Works in banks 1/3 only |
| Complex demos | ❌ Many fail |

---

## Future Improvements

- [ ] Implement SID audio emulation
- [ ] Add XSCROLL/YSCROLL handling
- [ ] Implement sprite collisions
- [ ] Add badline emulation for accurate timing
- [ ] Support D64/T64 file formats
- [ ] Implement undocumented CPU opcodes

---

*Last updated: December 2024*
