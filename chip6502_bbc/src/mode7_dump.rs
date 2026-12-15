// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! The F11 dump: Mode 7 screen RAM and the OS's VDU workspace, as text.
//!
//! The screen rows are in memory order from $7C00, not from screen_start:
//! after a scroll they appear rotated relative to the picture, which is
//! what exposed Build 5's bug.
//!
//! Introduced in Build 7 — Interlude: Components and Component Testing.

use crate::BbcBus;
use crate::video_mode7::{COLS, ROWS};

/// The whole dump as one string, one line per `\n`, ending with a newline.
pub fn mode7_dump(bus: &BbcBus) -> String {
    let p = |a: u16| bus.peek_ram(a);
    let mut lines = vec!["--- Mode 7 screen RAM dump @ $7C00 ---".to_string()];

    for (row, bytes) in bus.screen_ram_mode7().chunks_exact(COLS)
        .take(ROWS)
        .enumerate()
    {
        let text: String = bytes.iter()
            .map(|&b| if (0x20..=0x7E).contains(&b) { char::from(b) } else { '.' })
            .collect();
        lines.push(format!("row {:>2} ${:04X}: |{}|", row, 0x7C00 + row * COLS, text));
    }

    lines.push("--- VDU workspace ---".to_string());
    lines.push(format!(
        "text window: left=${:02X}({}) bottom=${:02X}({}) \
         right=${:02X}({}) top=${:02X}({})",
        p(0x0308), p(0x0308), p(0x0309), p(0x0309),
        p(0x030A), p(0x030A), p(0x030B), p(0x030B),
    ));
    lines.push(format!(
        "cursor:      col=${:02X}({}) row=${:02X}({})",
        p(0x0318), p(0x0318), p(0x0319), p(0x0319),
    ));
    lines.push(format!(
        "$34A/B (text cursor addr to CRTC) = ${:02X}{:02X}",
        p(0x034B), p(0x034A),
    ));
    lines.push(format!(
        "$34E (screen RAM start hi) = ${:02X}    $355 (mode) = ${:02X}",
        p(0x034E), p(0x0355),
    ));
    // Zero-page screen write pointer: the OS writes each Mode 7
    // character through it, so it moves as text is printed.
    lines.push(format!(
        "$D8/$D9 (actual screen write pointer) = ${:02X}{:02X}",
        p(0x00D9), p(0x00D8),
    ));
    // CRTC R12/R13, decoded: the OS moves the screen start each time it scrolls.
    lines.push(format!(
        "CRTC screen_start = ${:04X}    OS window-area $350/$351 = ${:02X}{:02X}",
        bus.screen_start(),
        p(0x0351), p(0x0350),
    ));
    lines.push("--- end dump ---".to_string());

    lines.join("\n") + "\n"
}
