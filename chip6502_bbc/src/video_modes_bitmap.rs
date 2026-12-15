// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! The bitmap modes' renderers: screen memory, as the OS draws it, into
//! the framebuffer.
//!
//! In Modes 0 to 6 screen memory holds the pixels themselves, in character
//! cells of 8 consecutive bytes, one per scan line: at 1 bpp bit 7 is the
//! leftmost pixel, and at 2 and 4 bpp each pixel's bits are spread across
//! the byte. The renderers follow the picture, a scan line at a time,
//! taking one byte from each cell along the row, so a caller can draw any
//! range of lines. They paint only the lines they are given, so the caller
//! clears the framebuffer first with `clear_to_black`. `render_bitmap_frame`
//! draws a whole picture as a list of bands, each a run of lines with its
//! own depth and colors, so a program that changes the mode partway down
//! the screen is drawn as it was. The bands come from the Video ULA as it
//! stands (`bands_from_bus`) or from the last frame's record of changes
//! (`bands_from_changes`).
//!
//! Introduced in Build 16 — Two-Color Bitmap Modes 0, 3, 4 and 6 (1 bpp);
//! the color renderers in Build 17; bands and the frame function in
//! Build 21.

use std::ops::Range;

use crate::bbc_bus::{BbcBus, BitmapCursor, bpp_for_mode_bits};
use crate::video_mode_change_log::DisplayChange;
use crate::video_palette::{build_palette_from_slots, resolve_physical};

/// The most scan lines a bitmap picture has: 32 rows of 8.
pub const SCANLINES: usize = 256;

// ─────────────────────────────────────────────────────────────────────
// Framebuffer helpers  (put_pixel, clear_to_black)
// ─────────────────────────────────────────────────────────────────────

/// Write one RGBA pixel at (x, y) into an RGBA framebuffer whose
/// row width is `fb_stride` pixels. Alpha is always fully opaque —
/// the emulator's framebuffer is never blended, so there's no case
/// where a caller would want a partial alpha here.
#[inline]
fn put_pixel(
    fb: &mut [u8],
    fb_stride: usize,
    x: usize,
    y: usize,
    colour: (u8, u8, u8),
) {
    let idx = (y * fb_stride + x) * 4;
    fb[idx]     = colour.0;
    fb[idx + 1] = colour.1;
    fb[idx + 2] = colour.2;
    fb[idx + 3] = 0xFF;
}

/// 1 bpp (2-color) renderer. Draws scan lines `scan_lines` of Modes 0 and 3
/// (80 cells a row) and Modes 4 and 6 (40 cells a row). `row_pitch_px`
/// is 8, or 10 in Modes 3 and 6, where each row of cells has a
/// 2-scanline gap below it.
///
/// `screen_ram` is the screen memory from the screen start; drawing stops
/// where it ends. `palette` gives the colors of a 0 bit and a 1 bit.
///
/// # Panics
///
/// Panics if `row_pitch_px` is 0, or if `fb` is too small for the lines
/// requested at `fb_stride` pixels a row.
pub fn render_1bpp(
    screen_ram:     &[u8],
    fb:             &mut [u8],
    chars_per_row:  usize,                // 80 or 40
    row_pitch_px:   usize,                // 8, or 10 in modes 3 and 6
    scan_lines:     Range<usize>,         // the scan lines to draw
    palette:        &[(u8, u8, u8); 2],   // the colors of a 0 bit and a 1 bit
    fb_stride:      usize,                // framebuffer width in pixels
) {
    for y in scan_lines {
        let cy          = y / row_pitch_px;  // the row of cells this line is in
        let line_in_row = y % row_pitch_px;  // the line within that row
        if line_in_row >= 8 { continue; } // the gap below a row: nothing is fetched

        for cx in 0..chars_per_row {
            // Each character cell = 8 bytes, contiguous in memory.
            let cell_base = cy * chars_per_row * 8 + cx * 8;
            let byte_idx = cell_base + line_in_row;
            if byte_idx >= screen_ram.len() { return; }
            let byte = screen_ram[byte_idx];

            for bit_in_byte in 0..8 {
                let logical = (byte >> (7 - bit_in_byte)) & 1;
                let colour = palette[logical as usize];

                let px_x = cx * 8 + bit_in_byte;
                put_pixel(fb, fb_stride, px_x, y, colour);
            }
        }
    }
}

/// The logical color, 0 to 3, of pixel `pixel` (0 leftmost) of a 2 bpp
/// byte: its high bit is bit `7 - pixel`, its low bit bit `3 - pixel`.
pub(crate) fn decode_2bpp(byte: u8, pixel: usize) -> u8 {
    // pixel: 0 = leftmost, 3 = rightmost
    let high_bit_pos = 7 - pixel;        // 7, 6, 5, 4
    let low_bit_pos  = 3 - pixel;        // 3, 2, 1, 0
    let high = (byte >> high_bit_pos) & 1;
    let low  = (byte >> low_bit_pos)  & 1;

    // The decoded value is in 0..=3 — index into the palette.
    (high << 1) | low
}

/// 2 bpp (4-color) renderer. Draws scan lines `scan_lines` of Modes 1
/// (80 cells a row) and 5 (40 cells a row). Each byte encodes 4
/// logical pixels via `decode_2bpp`'s bit-shuffle; each logical pixel
/// paints 2 fb pixels wide (anamorphic — matches BBC's real pixel aspect).
///
/// # Panics
///
/// Panics if `row_pitch_px` is 0, or if `fb` is too small for the lines
/// requested at `fb_stride` pixels a row.
pub fn render_2bpp(
    screen_ram:     &[u8],
    fb:             &mut [u8],
    chars_per_row:  usize,                // 80 (mode 1) or 40 (mode 5)
    row_pitch_px:   usize,                // 8 in both modes
    scan_lines:     Range<usize>,         // the scan lines to draw
    palette:        &[(u8, u8, u8); 4],   // the colors of logical 0..=3
    fb_stride:      usize,
) {
    for y in scan_lines {
        let cy          = y / row_pitch_px;
        let line_in_row = y % row_pitch_px;
        if line_in_row >= 8 { continue; }

        for cx in 0..chars_per_row {
            let cell_base = cy * chars_per_row * 8 + cx * 8;
            let byte_idx = cell_base + line_in_row;
            if byte_idx >= screen_ram.len() { return; }
            let byte = screen_ram[byte_idx];

            for pixel in 0..4 {
                let logical = decode_2bpp(byte, pixel);
                let colour = palette[logical as usize];

                // The cell is still 8 fb pixels wide, as in Mode 0;
                // each 2 bpp pixel is 2 fb pixels wide.
                let px_x = cx * 8 + pixel * 2;
                put_pixel(fb, fb_stride, px_x, y, colour);
                put_pixel(fb, fb_stride, px_x + 1, y, colour);
            }
        }
    }
}

/// The logical color, 0 to 15, of pixel `pixel` (0 left, 1 right) of a
/// 4 bpp byte: the left pixel takes bits 7, 5, 3 and 1, the right pixel
/// bits 6, 4, 2 and 0, high to low.
pub(crate) fn decode_4bpp(byte: u8, pixel: usize) -> u8 {
    // pixel: 0 = left, 1 = right
    if pixel == 0 {
        ((byte >> 4) & 0b1000) |    // bit 7 → bit 3
        ((byte >> 3) & 0b0100) |    // bit 5 → bit 2
        ((byte >> 2) & 0b0010) |    // bit 3 → bit 1
        ((byte >> 1) & 0b0001)      // bit 1 → bit 0
    } else {
        ((byte >> 3) & 0b1000) |    // bit 6 → bit 3
        ((byte >> 2) & 0b0100) |    // bit 4 → bit 2
        ((byte >> 1) & 0b0010) |    // bit 2 → bit 1
        ((byte >> 0) & 0b0001)      // bit 0 → bit 0
    }
}

/// 4 bpp (16-color) renderer. Draws scan lines `scan_lines` of Mode 2.
/// Each byte encodes 2 logical pixels via `decode_4bpp`'s bit-shuffle;
/// each logical pixel paints 4 fb pixels wide (Mode 2 is only 160
/// pixels wide natively but shares the 640 fb width with Mode 0).
///
/// # Panics
///
/// Panics if `row_pitch_px` is 0, or if `fb` is too small for the lines
/// requested at `fb_stride` pixels a row.
pub fn render_4bpp(
    screen_ram:     &[u8],
    fb:             &mut [u8],
    chars_per_row:  usize,                // 80 cells a row (mode 2)
    row_pitch_px:   usize,                // 8
    scan_lines:     Range<usize>,         // the scan lines to draw
    palette:        &[(u8, u8, u8); 16],  // the colors of logical 0..=15
    fb_stride:      usize,
) {
    for y in scan_lines {
        let cy          = y / row_pitch_px;
        let line_in_row = y % row_pitch_px;
        if line_in_row >= 8 { continue; }

        for cx in 0..chars_per_row {
            // Same guard as render_1bpp/render_2bpp: stop at the end of
            // the slab, since a caller can request more lines than it holds.
            // (An earlier render_4bpp assumed 32 rows; Sabre Wulf's MODE 2
            // switch gave it a 21-row slab, and it panicked here.)
            let cell_base = cy * chars_per_row * 8 + cx * 8;
            let byte_idx = cell_base + line_in_row;
            if byte_idx >= screen_ram.len() { return; }
            let byte = screen_ram[byte_idx];

            for pixel in 0..2 {
                let logical = decode_4bpp(byte, pixel);
                let colour = palette[logical as usize];

                // 2 px per byte, each logical pixel is 4 wide
                let px_x = cx * 8 + pixel * 4;
                for dx in 0..4 {
                    put_pixel(fb, fb_stride, px_x + dx, y, colour);
                }
            }
        }
    }
}

/// Draw the bitmap-mode cursor by inverting the pixels it covers:
/// `cursor.width` cells from its cell, on scan lines `first_line` to
/// `last_line` of its row. A line past the row's last, `row_pitch - 1`,
/// is not drawn, as on the CRTC. A cell is 8 framebuffer pixels wide at
/// every depth, so the width in cells is all the renderer needs.
///
/// # Panics
///
/// Panics if `row_pitch` is 0, or if `fb` has fewer than `SCANLINES`
/// rows of `fb_stride` RGBA pixels.
pub fn draw_cursor(fb: &mut [u8], fb_stride: usize, row_pitch: usize,
    cursor: &BitmapCursor) {
    let last_line = cursor.last_line.min(row_pitch - 1);
    let x_end = ((cursor.col + cursor.width) * 8).min(fb_stride);
    for line in cursor.first_line..=last_line {
        let y = cursor.row * row_pitch + line;
        if y >= SCANLINES { return; }
        for x in cursor.col * 8..x_end {
            let i = (y * fb_stride + x) * 4;
            fb[i]     = 255 - fb[i];       // red
            fb[i + 1] = 255 - fb[i + 1];   // green
            fb[i + 2] = 255 - fb[i + 2];   // blue
        }
    }
}

/// Fill the entire framebuffer with opaque black. Called once before a
/// frame's lines are drawn, so pixels no renderer paints (the right half
/// of a 640-wide fb in a 40-cell mode, the gap lines of Modes 3 and 6,
/// anything below the picture) hold no stale content from a previous
/// frame.
pub fn clear_to_black(fb: &mut [u8]) {
    for chunk in fb.chunks_exact_mut(4) {
        chunk[0] = 0;
        chunk[1] = 0;
        chunk[2] = 0;
        chunk[3] = 0xFF;
    }
}

// ─────────────────────────────────────────────────────────────────────
// Frames in bands  (Build 21, Stage 1)
// ─────────────────────────────────────────────────────────────────────

/// A run of scan lines drawn with one set of display settings. A band
/// has no last line: it runs to the line before the next band's first,
/// and the last band to the end of the picture.
pub struct Band {
    /// The band's first line of the picture, 0 at the top.
    pub first_line: usize,              // line of the picture, 0 at the top
    /// Bits per pixel: 1, 2 or 4. A band of any other depth is not drawn.
    pub bpp:        u8,                 // 1, 2 or 4
    /// Red, green and blue by logical color, flash already resolved.
    pub palette:    [(u8, u8, u8); 16], // RGB by logical color, flash already resolved
}

/// Draw the bitmap picture into `fb`, a framebuffer `stride` pixels wide
/// with at least `SCANLINES` rows, giving each band's lines to the
/// renderer for its depth with its colors, then the cursor over the
/// picture if `cursor_lit`. The geometry, the screen start and the cursor
/// come from `bus`; nothing is drawn, and the framebuffer is left as it
/// is, while the CRTC's R1 or R6 is still zero.
///
/// The cells drawn in a row are held to `stride / 8`, so a row never runs
/// past the framebuffer's edge; the lines, to `SCANLINES`. A band whose
/// lines are an empty range, or whose depth is not 1, 2 or 4, draws
/// nothing, and the frame goes on with the next.
///
/// # Panics
///
/// Panics if `fb` holds fewer than `SCANLINES` rows of `stride` RGBA
/// pixels, or, with a picture that has a band to draw, if the CRTC's
/// row pitch is zero.
pub fn render_bitmap_frame(
    bus:        &BbcBus,
    bands:      &[Band],
    fb:         &mut [u8],
    stride:     usize,
    cursor_lit: bool,
) {
    let g = bus.display_geometry();
    // CRTC not programmed yet (power-on) — nothing to display.
    if g.bytes_per_line == 0 || g.char_rows == 0 { return; }

    // No more cells than the framebuffer holds across.
    let cells = g.bytes_per_line.min(stride / 8);
    // ×8: RAM per cell is 8 bytes even when the pitch is 10.
    let screen = bus.ram_slice_wrapping(
        bus.screen_start(), cells * g.char_rows * 8, g.region_base,
    );
    clear_to_black(fb);

    // The picture's scan lines: R6 rows of R9 + 1, and no more than 256.
    let picture_lines = (g.char_rows * g.row_pitch).min(SCANLINES);
    for (i, band) in bands.iter().enumerate() {
        let end = bands.get(i + 1).map_or(picture_lines, |next| next.first_line);
        // An empty range, such as 5..5 or 7..5, draws nothing.
        let scan_lines = band.first_line..end.min(picture_lines);
        match band.bpp {
            1 => {
                let palette: [(u8, u8, u8); 2] = std::array::from_fn(|c| band.palette[c]);
                render_1bpp(&screen, fb, cells, g.row_pitch, scan_lines, &palette, stride);
            }
            2 => {
                let palette: [(u8, u8, u8); 4] = std::array::from_fn(|c| band.palette[c]);
                render_2bpp(&screen, fb, cells, g.row_pitch, scan_lines, &palette, stride);
            }
            4 => render_4bpp(&screen, fb, cells, g.row_pitch, scan_lines, &band.palette, stride),
            // Only a test makes another depth: skip the band, not the frame.
            _ => {}
        }
    }

    // The text cursor, over whichever renderers drew the picture.
    if cursor_lit {
        if let Some(c) = bus.bitmap_cursor() {
            draw_cursor(fb, stride, g.row_pitch, &c);
        }
    }
}

/// The screen as the Video ULA has it now, as one band from line 0: the
/// display geometry's depth, and the 16 slots picked for that depth and
/// resolved to colors in flash phase `flash_on` (true while flashing
/// colors show their first color).
pub fn bands_from_bus(bus: &BbcBus, flash_on: bool) -> Vec<Band> {
    let bpp = bus.display_geometry().bpp;
    let palette = build_palette_from_slots(bus.palette_slots(), bpp)
        .map(|physical| resolve_physical(physical, flash_on));
    vec![Band { first_line: 0, bpp, palette }]
}

/// A band for each recorded change: its line less `picture_top`, the
/// scan lines from the interrupt to the picture, and 0 for a change
/// before the picture; the depth from its mode bits; and its 16 slots
/// picked for that depth and resolved to colors in flash phase `flash_on`
/// (Build 21, Stage 4).
pub fn bands_from_changes(changes: &[DisplayChange], picture_top: usize, flash_on: bool)
    -> Vec<Band> {
    changes.iter().map(|change| {
        let bpp = bpp_for_mode_bits(change.mode_bits);
        Band {
            first_line: usize::from(change.line).saturating_sub(picture_top),
            bpp,
            palette: build_palette_from_slots(&change.palette, bpp)
                .map(|physical| resolve_physical(physical, flash_on)),
        }
    }).collect()
}
