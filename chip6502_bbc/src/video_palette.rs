// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! The colors: the eight actual colors, flash resolution, and the palette
//! builders.
//!
//! A bitmap pixel's value is a logical color, which the Video ULA's sixteen
//! palette slots map to an actual color: three bits of red, green and blue
//! and a flash bit. A flashing color shows its inverse during the second
//! flash phase. The builder reads one slot from each logical color's group,
//! from a saved copy of the 16 slots, into an array indexed by logical
//! color. Mode 7 shares the color table and keeps its own flash timing
//! here, so everything that decides a pixel's color now is in one file.
//!
//! Introduced in Build 17 — Color Bitmap Modes 1, 2 and 5 (2 + 4 bpp);
//! Build 21 replaces the three builders with one that reads saved slots.

/// The eight actual colors, as red, green and blue, indexed by the
/// actual color's low three bits.
pub const PHYSICAL_COLOURS: [(u8,u8,u8); 8] = [
    (0,   0,   0  ),    // 0 black
    (255, 0,   0  ),    // 1 red
    (0,   255, 0  ),    // 2 green
    (255, 255, 0  ),    // 3 yellow
    (0,   0,   255),    // 4 blue
    (255, 0,   255),    // 5 magenta
    (0,   255, 255),    // 6 cyan
    (255, 255, 255),    // 7 white
];

// The SAA5050's flash oscillator: 0.75 Hz, on three times as long as
// off (datasheet, "Special features"). At 50 frames a second a 0.75 Hz
// cycle is 66.7 frames; 51 on and 17 off is the nearest whole-frame
// cycle with the 3:1 ratio, 68 frames, or 0.735 Hz.
/// Frames per flash cycle in which flashing text is shown (Build 8, Stage 4).
pub const FLASH_ON_FRAMES:  u64 = 51;
/// Frames per flash cycle in which flashing text is hidden (Build 8, Stage 4).
pub const FLASH_OFF_FRAMES: u64 = 17;

/// True if flashing text is shown in frame `frames`: the first
/// `FLASH_ON_FRAMES` of each cycle of `FLASH_ON_FRAMES + FLASH_OFF_FRAMES`.
pub fn flash_visible(frames: u64) -> bool {
    frames % (FLASH_ON_FRAMES + FLASH_OFF_FRAMES) < FLASH_ON_FRAMES
}

/// The red, green and blue of actual color `physical`: its base color, or,
/// for a flashing color (bit 3 set) while `flash_visible` is false, the
/// inverse, `7 - base`.
pub fn resolve_physical(physical: u8, flash_visible: bool) -> (u8, u8, u8) {
    let base = physical & 0b0111;
    let flash = physical & 0b1000 != 0;
    if flash && !flash_visible {
        PHYSICAL_COLOURS[(7 - base) as usize]
    } else {
        PHYSICAL_COLOURS[base as usize]
    }
}

/// The actual colors, indexed by logical color, that a picture at `bpp`
/// bits per pixel takes from the Video ULA's 16 palette `slots`: slots 0
/// and 15 at 1 bpp, slots 0, 2, 8 and 10 at 2 bpp, every slot at 4 bpp.
/// The entries a depth does not use are 0. Any other depth is read as 4;
/// `bpp_for_mode_bits` never gives one (Build 21, Stage 1).
pub fn build_palette_from_slots(slots: &[u8; 16], bpp: u8) -> [u8; 16] {
    let mut colors = [0u8; 16];
    match bpp {
        // 1 bpp modes hit slots 0 and 15
        1 => {
            colors[0] = slots[0];
            colors[1] = slots[15];
        }
        // 2 bpp modes: a logical color's high and low bits are slot bits 3
        // and 1 (verified via the SHEILA log), and the OS programs all 4
        // combinations of bits 2 and 0 with the same physical color, so one
        // slot of each group will do. We read the combination with bits 2
        // and 0 clear:
        //   logical 0 → slot 0    (bits 3=0, 1=0)
        //   logical 1 → slot 2    (bits 3=0, 1=1)
        //   logical 2 → slot 8    (bits 3=1, 1=0)
        //   logical 3 → slot 10   (bits 3=1, 1=1)
        2 => {
            colors[..4].copy_from_slice(&[slots[0], slots[2], slots[8], slots[10]]);
        }
        // Mode 2 is the only mode where the ULA slot number equals the
        // logical color.
        _ => colors = *slots,
    }
    colors
}
