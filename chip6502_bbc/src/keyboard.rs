// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! The BBC's keyboard matrix: 8 rows by 10 columns of key switches.
//!
//! `Keyboard` holds one `bool` per crossing, which the host sets and the
//! OS's own scan reads through the System VIA's port A and CA2 input. Row 0
//! holds SHIFT and CTRL, which are not wired to CA2, so
//! `any_interrupting_down` leaves them out. `bbc_key_for_char` maps a typed
//! character to the BBC key, and the SHIFT, that types it. The layout is the
//! matrix table in Build 6's background section.
//!
//! Introduced in Build 6 — Keyboard Matrix and the BBC BASIC Milestone.

// BBC keyboard matrix state. 8 rows × 10 columns = 80 keys,
// stored as a flat [bool; 80] indexed by row * 10 + col.

/// Rows in the keyboard matrix.
pub const ROWS: usize = 8;
/// Columns in the keyboard matrix.
pub const COLS: usize = 10;
/// Positions in the keyboard matrix.
pub const KEYS: usize = ROWS * COLS;

/// Which keys of the matrix are down.
pub struct Keyboard {
    keys: [bool; KEYS],
}

impl Keyboard {
    /// A matrix with no key down.
    pub fn new() -> Self {
        Self { keys: [false; KEYS] }
    }

    /// True if the key at (`row`, `col`) is down; false for a position
    /// outside the matrix.
    pub fn is_down(&self, row: usize, col: usize) -> bool {
        if row >= ROWS || col >= COLS {
            return false;
        }
        self.keys[row * COLS + col]
    }

    /// Set the key at (`row`, `col`) down or up; a position outside the
    /// matrix is ignored.
    pub fn set(&mut self, row: usize, col: usize, down: bool) {
        if row >= ROWS || col >= COLS {
            return;
        }
        self.keys[row * COLS + col] = down;
    }

    /// Release every key.
    pub fn clear_all(&mut self) {
        for k in self.keys.iter_mut() {
            *k = false;
        }
    }

    /// True if any key in the matrix is currently down.
    pub fn any_down(&self) -> bool {
        self.keys.iter().any(|&k| k)
    }

    /// True if any key in rows 1-7 is down — i.e. any key that the real
    /// keyboard circuit wires into the CA2 interrupt line. Row 0 (SHIFT,
    /// CTRL) is deliberately excluded on real hardware so modifiers can
    /// be *held* without generating an interrupt storm; software reads
    /// their state directly via the port-A path (`is_down`) instead.
    pub fn any_interrupting_down(&self) -> bool {
        // Flat row-major layout: row 0 is exactly the first COLS entries,
        // so "rows 1-7" is everything after them.
        self.keys[COLS..].iter().any(|&k| k)
    }
}

/// Symbolic map: a typed character → the BBC matrix key `(row, col)` plus
/// whether the BBC SHIFT key must be held to produce it.
pub fn bbc_key_for_char(c: char) -> Option<(usize, usize, bool)> {
    // (row, col, needs_shift)
    Some(match c {
        // Letters: lowercase unshifted, uppercase = same key + SHIFT.
        'q' => (1, 0, false), 'w' => (2, 1, false), 'e' => (2, 2, false),
        'r' => (3, 3, false), 't' => (2, 3, false), 'y' => (4, 4, false),
        'u' => (3, 5, false), 'i' => (2, 5, false), 'o' => (3, 6, false),
        'p' => (3, 7, false), 'a' => (4, 1, false), 's' => (5, 1, false),
        'd' => (3, 2, false), 'f' => (4, 3, false), 'g' => (5, 3, false),
        'h' => (5, 4, false), 'j' => (4, 5, false), 'k' => (4, 6, false),
        'l' => (5, 6, false), 'z' => (6, 1, false), 'x' => (4, 2, false),
        'c' => (5, 2, false), 'v' => (6, 3, false), 'b' => (6, 4, false),
        'n' => (5, 5, false), 'm' => (6, 5, false),
        'Q' => (1, 0, true), 'W' => (2, 1, true), 'E' => (2, 2, true),
        'R' => (3, 3, true), 'T' => (2, 3, true), 'Y' => (4, 4, true),
        'U' => (3, 5, true), 'I' => (2, 5, true), 'O' => (3, 6, true),
        'P' => (3, 7, true), 'A' => (4, 1, true), 'S' => (5, 1, true),
        'D' => (3, 2, true), 'F' => (4, 3, true), 'G' => (5, 3, true),
        'H' => (5, 4, true), 'J' => (4, 5, true), 'K' => (4, 6, true),
        'L' => (5, 6, true), 'Z' => (6, 1, true), 'X' => (4, 2, true),
        'C' => (5, 2, true), 'V' => (6, 3, true), 'B' => (6, 4, true),
        'N' => (5, 5, true), 'M' => (6, 5, true),

        // Digits (unshifted).
        '0' => (2, 7, false), '1' => (3, 0, false), '2' => (3, 1, false),
        '3' => (1, 1, false), '4' => (1, 2, false), '5' => (1, 3, false),
        '6' => (3, 4, false), '7' => (2, 4, false), '8' => (1, 5, false),
        '9' => (2, 6, false),

        // SHIFT + digit symbols (same key as the digit, with SHIFT).
        '!' => (3, 0, true), '"' => (3, 1, true), '#' => (1, 1, true),
        '$' => (1, 2, true), '%' => (1, 3, true), '&' => (3, 4, true),
        '\'' => (2, 4, true), '(' => (1, 5, true), ')' => (2, 6, true),

        // Punctuation keys, unshifted glyph.
        ' ' => (6, 2, false),   // SPACE
        '-' => (1, 7, false), '^' => (1, 8, false), '_' => (2, 8, false),
        '[' => (3, 8, false), '@' => (4, 7, false), ':' => (4, 8, false),
        ';' => (5, 7, false), ']' => (5, 8, false), ',' => (6, 6, false),
        '.' => (6, 7, false), '/' => (6, 8, false), '\\' => (7, 8, false),

        // Same keys + SHIFT (glyphs per the OS SHIFT routine).
        '=' => (1, 7, true),  // SHIFT + '-'
        '~' => (1, 8, true),  // SHIFT + '^'
        '`' => (2, 8, true),  // SHIFT + '_'
        '{' => (3, 8, true),  // SHIFT + '['
        '*' => (4, 8, true),  // SHIFT + ':'
        '+' => (5, 7, true),  // SHIFT + ';'
        '}' => (5, 8, true),  // SHIFT + ']'
        '<' => (6, 6, true),  // SHIFT + ','
        '>' => (6, 7, true),  // SHIFT + '.'
        '?' => (6, 8, true),  // SHIFT + '/'
        '|' => (7, 8, true),  // SHIFT + '\'

        _ => return None,
    })
}
