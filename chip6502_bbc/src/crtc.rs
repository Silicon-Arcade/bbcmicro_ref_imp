// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! The 6845 CRTC: eighteen registers behind an address register and a data port.
//!
//! A write to `$FE00` selects one of R0 to R17, and the next access to `$FE01`
//! reads or writes it. Every register is stored so nothing the OS writes is
//! lost, but the model does not scan: the emulator draws whole frames, so only
//! the registers that say where the picture is in memory are read. A register
//! number past R17 is ignored, so no program can crash the emulator with one.
//!
//! Introduced in Build 5 — Mode 7 Video.

/// The 6845 CRT controller's registers.
pub struct Crtc {
    /// Last value written to $FE00 (selects which internal
    /// register $FE01 reads/writes). Only bits 0–4 matter
    /// (registers 0–17).
    address_latch: u8,
    /// All 18 internal registers stored as a flat array.
    registers: [u8; 18],
}

impl Crtc {
    /// A CRTC with every register zero and R0 selected.
    pub fn new() -> Self {
        Self {
            address_latch: 0,
            registers: [0; 18],
        }
    }

    /// Read port `offset`: 0 is the address register, 1 the selected register.
    pub fn read(&self, offset: u8) -> u8 {
        match offset {
            0x00 => 0x80,  // $FE00, address register: write-only, so a placeholder
            0x01 => {      // $FE01, data port: the selected register
                let reg = self.address_latch as usize;
                // get gives None past R17, which reads as 0;
                // copied turns the Option<&u8> into an Option<u8>.
                self.registers.get(reg).copied().unwrap_or(0)
            }
            _ => 0xFF
        }
    }

    /// Write port `offset`: 0 selects a register, 1 writes the selected one.
    pub fn write(&mut self, offset: u8, value: u8) {
        match offset {
            // $FE00: select a register; the code keeps the low 5 bits
            0x00 => self.address_latch = value & 0x1F,
            0x01 => {      // $FE01, data port: the selected register
                let reg = self.address_latch as usize;
                if reg < self.registers.len() {
                    self.registers[reg] = value;
                }
            }
            _ => {}  // never reached: SHEILA passes only offset 0 or 1
        }
    }

    /// The raw start address register values (before any mode specific decoding).
    pub fn raw_start_register(&self) -> u16 {
        ((self.registers[12] as u16) << 8) | (self.registers[13] as u16)
    }

    /// The raw cursor address register values, R14 high and R15 low
    /// (before any mode specific decoding; `BbcBus::mode7_cursor_cell` decodes them).
    pub fn raw_cursor_register(&self) -> u16 {
        (u16::from(self.registers[14]) << 8) | u16::from(self.registers[15])
    }

    /// R6 — vertical displayed character rows (32 for graphics modes, 25 for text).
    pub fn vertical_displayed(&self) -> u8 { self.registers[6] }

    /// R1 — bytes fetched per scanline (80 in Modes 0-3, 40 in Modes 4-7,
    /// custom otherwise).
    pub fn horizontal_displayed(&self) -> u8 { self.registers[1] }

    /// R9+1 — scanlines per character row (8 normally, 10 in modes 3/6).
    pub fn scanlines_per_row(&self) -> u8 { (self.registers[9] & 0x1F) + 1 }

    /// R10 bits 6–5 are the cursor mode (MC6845 datasheet): 00 steady,
    /// 01 no cursor, 10 and 11 blink. False only for "no cursor".
    pub fn cursor_enabled(&self) -> bool {
        self.registers[10] & 0x60 != 0x20
    }

    /// Whether the cursor is lit in a given frame, `frames` being the
    /// machine's count of 50 Hz frames. R10 bits 6–5 (MC6845 datasheet):
    /// 00 steady, 01 no cursor, 10 blinks at 1/16 of the field rate,
    /// 11 at 1/32. The datasheet gives the period; lit for the first half
    /// of each period is this emulator's assumption.
    pub fn cursor_lit(&self, frames: u64) -> bool {
        match self.registers[10] & 0x60 {
            0x00 => true,
            0x20 => false,
            0x40 => (frames / 8) & 1 == 0,     // 16-frame period
            _    => (frames / 16) & 1 == 0,    // 32-frame period
        }
    }

    /// R10 bits 4-0: the first scan line of a row that the cursor covers.
    pub fn cursor_first_line(&self) -> u8 { self.registers[10] & 0x1F }

    /// R11: the last scan line of a row that the cursor covers (5 bits).
    pub fn cursor_last_line(&self) -> u8 { self.registers[11] & 0x1F }

    /// The scan lines from the end-of-frame interrupt to the picture's
    /// first line: the rows from R7 to R4, at R9 + 1 lines each, and R5's
    /// extra lines, less the vertical sync pulse, which the interrupt
    /// comes at the end of (Build 21, Stage 3). The pulse's length is
    /// R3's top four bits, 0 meaning 16, as on Hitachi's HD6845S.
    pub fn lines_from_vsync_to_picture(&self) -> usize {
        let r4 = usize::from(self.registers[4]);   // vertical total, less 1
        let r5 = usize::from(self.registers[5]);   // vertical total adjust
        let r7 = usize::from(self.registers[7]);   // vertical sync position
        let rows_after_sync = if r7 > r4 { 0 } else { r4 + 1 - r7 };
        let from_sync_start = rows_after_sync * usize::from(self.scanlines_per_row()) + r5;
        let pulse = match self.registers[3] >> 4 {
            0     => 16,
            lines => usize::from(lines),
        };
        from_sync_start.saturating_sub(pulse)
    }
}
