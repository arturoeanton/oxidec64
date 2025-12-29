#!/usr/bin/env python3
"""
Create a raw machine code PRG that loads at $C000 and runs directly.
Sets up bitmap mode with vertical stripes.
Use: SYS 49152 to run it.
"""
import struct

load_addr = 0xC000  # Load at $C000 (49152)

# Machine code - simple and reliable
code = bytes([
    # Set VIC bank 0 via CIA2
    0xA9, 0x03,        # LDA #$03 (bits 0-1 = 11 -> bank 0)
    0x8D, 0x00, 0xDD,  # STA $DD00
    
    # Set $D011 = $3B (BMM=1, screen on, 25 rows)
    0xA9, 0x3B,        # LDA #$3B
    0x8D, 0x11, 0xD0,  # STA $D011
    
    # Set $D018 = $18 (bitmap at $2000, screen at $0400)
    0xA9, 0x18,        # LDA #$18
    0x8D, 0x18, 0xD0,  # STA $D018
    
    # Set colors
    0xA9, 0x00,        # LDA #0 (black)
    0x8D, 0x20, 0xD0,  # STA $D020 (border)
    0x8D, 0x21, 0xD0,  # STA $D021 (background)
    
    # Fill screen $0400-$07FF with color $10 (white on black)
    0xA9, 0x10,        # LDA #$10
    0xA2, 0x00,        # LDX #0
    # fill_screen:
    0x9D, 0x00, 0x04,  # STA $0400,X
    0x9D, 0x00, 0x05,  # STA $0500,X
    0x9D, 0x00, 0x06,  # STA $0600,X
    0x9D, 0x00, 0x07,  # STA $0700,X
    0xE8,              # INX
    0xD0, 0xF1,        # BNE fill_screen
    
    # Fill bitmap $2000-$3FFF with stripe pattern ($AA)
    0xA9, 0xAA,        # LDA #$AA (10101010 - vertical stripes)
    0xA2, 0x00,        # LDX #0
    0xA0, 0x20,        # LDY #$20 (start at $2000)
    # fill_bitmap:
    0x84, 0xFB,        # STY $FB (store high byte)
    0xA9, 0x00,        # LDA #0
    0x85, 0xFA,        # STA $FA (low byte = 0)
    0xA9, 0xAA,        # LDA #$AA
    # inner:
    0x91, 0xFA,        # STA ($FA),Y - wait, this won't work correctly
])

# Let me rewrite bitmap fill more simply
code = bytes([
    # Set VIC bank 0 via CIA2
    0xA9, 0x03,        # LDA #$03 (bits 0-1 = 11 -> bank 0)
    0x8D, 0x00, 0xDD,  # STA $DD00
    
    # Set $D011 = $3B (BMM=1, screen on)
    0xA9, 0x3B,        # LDA #$3B
    0x8D, 0x11, 0xD0,  # STA $D011
    
    # Set $D018 = $18 (bitmap at $2000)
    0xA9, 0x18,        # LDA #$18
    0x8D, 0x18, 0xD0,  # STA $D018
    
    # Black border and background
    0xA9, 0x00,        # LDA #0
    0x8D, 0x20, 0xD0,  # STA $D020
    0x8D, 0x21, 0xD0,  # STA $D021
    
    # Fill screen $0400-$07E7 with $10 (white/black)
    0xA2, 0x00,        # LDX #0
    0xA9, 0x10,        # LDA #$10
    # L1:
    0x9D, 0x00, 0x04,  # STA $0400,X
    0x9D, 0x00, 0x05,  # STA $0500,X
    0x9D, 0x00, 0x06,  # STA $0600,X
    0x9D, 0x00, 0x07,  # STA $0700,X
    0xE8,              # INX
    0xD0, 0xF1,        # BNE L1
    
    # Fill bitmap $2000-$3FFF with $AA
    # Use ZP indirect: $FA/$FB as pointer
    0xA9, 0x00,        # LDA #$00
    0x85, 0xFA,        # STA $FA (low)
    0xA9, 0x20,        # LDA #$20
    0x85, 0xFB,        # STA $FB (high = $20)
    
    0xA0, 0x00,        # LDY #0
    0xA2, 0x20,        # LDX #$20 (32 pages = 8KB)
    # L2:
    0xA9, 0xAA,        # LDA #$AA
    # L2inner:
    0x91, 0xFA,        # STA ($FA),Y
    0xC8,              # INY
    0xD0, 0xFB,        # BNE L2inner
    0xE6, 0xFB,        # INC $FB
    0xCA,              # DEX
    0xD0, 0xF4,        # BNE L2
    
    # Infinite loop
    0x4C, 0x3F, 0xC0,  # JMP $C03F (self)
])

# Patch final JMP address
end_addr = load_addr + len(code) - 3
code_list = list(code)
code_list[-2] = end_addr & 0xFF
code_list[-1] = (end_addr >> 8) & 0xFF
code = bytes(code_list)

prg = struct.pack('<H', load_addr) + code

with open('bitmap_test.prg', 'wb') as f:
    f.write(prg)

print(f"Created bitmap_test.prg ({len(prg)} bytes)")
print(f"Load with drag-drop, then type: SYS 49152")
