// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! The record of a frame's display changes: the Video ULA's mode bits and
//! palette, and the scan line each change came on.
//!
//! The machine calls `observe` after every instruction and `end_frame` at
//! the end-of-frame interrupt, so that the renderer can draw each band of
//! lines with the settings that were in force for it. A change overwrites
//! one already on the same line, and the settings in force carry over into
//! the next frame as its first entry. The two lists are swapped at the end
//! of each frame, never rebuilt, so nothing is allocated once both have
//! grown.
//!
//! Introduced in Build 21 — Capstone Project: Designing the Elite Display,
//! Stage 2.

/// Processor cycles in one scan line: 64 µs at 2 MHz (Build 21, Stage 2).
const CYCLES_PER_LINE: u64 = 128;

/// The Video ULA's mode bits and palette from one scan line on: one
/// entry in the record of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayChange {
    /// The scan line, counted from the end-of-frame interrupt.
    pub line:      u16,
    /// `VideoUla::mode_bits()`: control bits 4–2.
    pub mode_bits: u8,
    /// The 16 slots, as `VideoUla` stores them: 4-bit actual colors.
    pub palette:   [u8; 16],
}

/// The record of a frame's display changes, each list in line order.
/// The current frame's list always starts with an entry on line 0; the
/// last frame's is empty until a frame has ended.
pub struct DisplayChangeLog {
    pub(crate) current: Vec<DisplayChange>,   // the frame being run
    last:               Vec<DisplayChange>,   // the last finished frame, for the app
}

impl DisplayChangeLog {
    /// A record whose current frame holds one entry, on line 0, with what
    /// a new Video ULA holds: mode bits 0 and every slot 0.
    pub fn new() -> Self {
        Self {
            current: vec![DisplayChange { line: 0, mode_bits: 0, palette: [0; 16] }],
            last:    Vec::new(),
        }
    }

    /// Record the settings `cycles_since_interrupt` cycles into the frame,
    /// if they differ from the current frame's last entry. A change on the
    /// same line as that entry overwrites it.
    pub fn observe(&mut self, cycles_since_interrupt: u64, mode_bits: u8, palette: &[u8; 16]) {
        let line = u16::try_from(cycles_since_interrupt / CYCLES_PER_LINE).unwrap_or(u16::MAX);
        match self.current.last_mut() {
            Some(last) if last.mode_bits == mode_bits && last.palette == *palette => {}
            Some(last) if last.line == line => {
                last.mode_bits = mode_bits;
                last.palette   = *palette;
            }
            _ => self.current.push(DisplayChange { line, mode_bits, palette: *palette }),
        }
    }

    /// End the frame: it becomes the last frame, and the next one starts
    /// with one entry, on line 0, holding the settings still in force.
    pub fn end_frame(&mut self, mode_bits: u8, palette: &[u8; 16]) {
        std::mem::swap(&mut self.current, &mut self.last);
        self.current.clear();
        self.current.push(DisplayChange { line: 0, mode_bits, palette: *palette });
    }

    /// The last finished frame's entries, in line order; empty until the
    /// first frame has ended.
    pub fn last_frame(&self) -> &[DisplayChange] {
        &self.last
    }
}
