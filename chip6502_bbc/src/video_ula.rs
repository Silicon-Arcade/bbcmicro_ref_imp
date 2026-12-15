// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! The Video ULA: the control register and the sixteen palette slots.
//!
//! Both registers are write-only on the real chip, so the model keeps its own
//! copy of each, as the OS does. Bit 1 of the control register selects Mode 7,
//! and each palette write sets one slot: the top four bits choose the slot,
//! the bottom four the color, whose red, green and blue bits the OS writes
//! inverted (Build 17, Stage 1). Mode 7 ignores the palette; the bitmap modes
//! read it.
//!
//! Introduced in Build 5 — Mode 7 Video; the palette's colors in Build 17.

/// The Video ULA's two write-only registers.
pub struct VideoUla {
    control: u8,
    /// Palette is 16 logical-to-physical color mappings. Each
    /// write to $FE21 updates one slot indexed by the top nibble.
    palette: [u8; 16],
}

impl VideoUla {
    /// A Video ULA with the control register and every slot zero.
    pub fn new() -> Self {
        Self {
            control: 0,
            palette: [0; 16],
        }
    }

    /// Write register `offset`: 0 is the control register, 1 the palette.
    pub fn write(&mut self, offset: u8, value: u8) {
        // Offset 0 is $FE20, the control register; offset 1 is $FE21, the palette.
        match offset & 0x0F {
            0x00 => self.control = value,
            0x01 => {
                let slot     = (value >> 4) & 0x0F;
                // The OS XORs with 7, not F. Only the low 3 (RGB) bits get inverted;
                // the flash bit (bit 3) is passed through as-is.
                let physical = (value & 0x0F) ^ 0x07;   // ← undo the OS's inversion
                self.palette[slot as usize] = physical;
            }
            _ => {}
        }
    }

    /// Both registers are write-only on the real chip; reads return $FF here.
    pub fn read(&self, _offset: u8) -> u8 { 0xFF }

    /// True if the OS has selected Mode 7 (teletext) via bit 1 of $FE20.
    pub fn is_mode7(&self) -> bool { (self.control & 0x02) != 0 }

    /// Control bits 4-2: which family of modes is showing, and so how many
    /// colors, and how many bits each pixel requires. The OS writes %111 for
    /// Modes 0 and 3, %110 for Mode 1, %101 for Mode 2, %010 for Modes 4
    /// and 6, and %001 for Mode 5. Bits 7-5 (cursor) and 0 (flash) change
    /// while a mode is showing, so they are masked off.
    pub fn mode_bits(&self) -> u8 { (self.control >> 2) & 0b111 }

    /// The cursor's width in bytes of screen memory, from control bits
    /// 7-5: bits 6-5 give 1 (%00),
    /// 2 (%10) or 4 (%11) bytes, and %01 is not defined, so it is read
    /// as 1. Bit 7 selects a large or a small cursor; the small one is
    /// not modeled. All three bits clear means no cursor, returned as 0.
    pub fn cursor_width_bytes(&self) -> usize {
        if self.control & 0xE0 == 0 { return 0; }
        match (self.control >> 5) & 0x03 { 0b10 => 2, 0b11 => 4, _ => 1 }
    }

    /// Control-register bit 0: flash-phase select. The MOS toggles this
    /// (per *FX9/*FX10 durations) to animate flashing colors (physical
    /// 8-15); duration 0 freezes it. This bit is the flash clock.
    pub fn flash_invert(&self) -> bool {
        (self.control & 0x01) != 0
    }

    /// All 16 palette slots, each a 4-bit actual color (Build 21).
    pub fn palette_slots(&self) -> &[u8; 16] {
        &self.palette
    }
}
