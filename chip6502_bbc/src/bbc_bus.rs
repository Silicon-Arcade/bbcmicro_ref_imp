// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! The BBC Micro's bus: the memory map that decides what answers each address.
//!
//! `BbcBus` owns the 32 KB of RAM, the OS ROM, the sixteen sideways ROM
//! slots and the SHEILA log, and implements Book 1's `Bus` trait with one
//! `match` per direction. FRED and JIM are logged stubs that read `$FF`, and
//! SHEILA is passed on to `sheila.rs`. The bus also owns the chips SHEILA
//! reaches and the console buffer the OSWRCH trap fills. The memory map is
//! the table in Build 2, Stage 1.
//!
//! Introduced in Build 2 — The Machine, Its Memory Map and Timing; the
//! System VIA and the console buffer in Build 3.

use chip6502_core::Bus;
use std::collections::VecDeque;
use crate::sheila::{self, SheilaEntry};
use crate::system_via::SystemVia;
use crate::crtc::Crtc;
use crate::video_ula::VideoUla;
use crate::Keyboard;
use crate::video_mode7::{COLS, ROWS};
use crate::sound_sn76489::Sn76489;

/// Where Mode 7's 1 KB of screen memory begins, its screen base.
const MODE7_SCREEN_BASE: u16 = 0x7C00;

/// Bits per pixel for the Video ULA's mode bits (control register bits
/// 4-2, `VideoUla::mode_bits`). They name the family of modes, which
/// fixes the number of colors and so the depth.
pub fn bpp_for_mode_bits(mode_bits: u8) -> u8 {
    match mode_bits {
        0b111 | 0b010 => 1,   // Modes 0, 3, 4 and 6: 2 colors
        0b110 | 0b001 => 2,   // Modes 1 and 5: 4 colors
        0b101         => 4,   // Mode 2: 16 colors
        _             => 1,   // no OS mode: draw as 1 bpp
    }
}

/// The numbers that describe a bitmap picture, read from the CRTC, the
/// Video ULA and IC32 (Build 16, Stages 3 and 4; Build 17, Stage 3). The
/// screen start is not here: `screen_start` gives it.
pub struct DisplayGeometry {
    /// R1: the character cells in a row, one byte fetched from each per
    /// scan line.
    pub bytes_per_line: usize,   // R1
    /// R6: the rows of character cells.
    pub char_rows:      usize,   // R6
    /// R9 + 1: the scan lines from the top of one row to the next.
    pub row_pitch:      usize,   // R9+1
    /// Bits per pixel, 1, 2 or 4, from the Video ULA's mode bits.
    pub bpp:            u8,      // 1/2/4 from the ULA serializer
    /// The screen base: where a read past `$7FFF` wraps to, from IC32
    /// outputs 4 and 5.
    pub region_base:    u16,     // hardware-wrap base
    /// The scan lines from the end-of-frame interrupt to the picture's
    /// first line, from the CRTC (Build 21, Stage 3).
    pub scan_lines_to_picture_top: usize,
}

/// Where the bitmap modes' text cursor is, and its size, from the CRTC
/// and the Video ULA (Build 17, Stage 6).
pub struct BitmapCursor {
    /// The cell column of the cursor's first byte.
    pub col:        usize,   // cell column of the cursor's first byte
    /// The row of cells.
    pub row:        usize,   // row of cells
    /// Cells across: 1, 2 or 4, from the Video ULA.
    pub width:      usize,   // cells across: 1, 2 or 4, from the Video ULA
    /// R10: the first scan line of the row it covers.
    pub first_line: usize,   // R10: the first scan line it covers
    /// R11: the last scan line of the row it covers.
    pub last_line:  usize,   // R11: the last scan line it covers
}

/// The Model B's memory map: RAM, the ROMs, and the I/O pages.
pub struct BbcBus {
    ram:           Box<[u8; 0x8000]>,         // 32 KB main RAM ($0000–$7FFF)
    os_rom:        Box<[u8; 0x4000]>,         // 16 KB OS ROM    ($C000–$FFFF)
    sideways_roms: [Box<[u8; 0x4000]>; 16],   // 16 × 16 KB sideways slots ($8000–$BFFF)
    pub(crate) rom_select:    u8,
    sheila_log:    VecDeque<SheilaEntry>,
    pub(crate) current_step: u64,
    pub(crate) via_system: SystemVia,
    console_buffer: VecDeque<u8>,
    pub(crate) crtc: Crtc,
    pub(crate) video_ula: VideoUla,
    pub(crate) keyboard:   Keyboard,       // State for the keyboard matrix
    pub(crate) sound:      Sn76489,
}

impl BbcBus {
    /// Create a bus with zeroed RAM, empty ROM slots and bank 0 selected.
    pub fn new() -> Self {
        fn alloc<const N: usize>() -> Box<[u8; N]> {
            vec![0u8; N].into_boxed_slice().try_into().expect("size matches")
        }
        Self {
            ram:           alloc::<0x8000>(),
            os_rom:        alloc::<0x4000>(),
            sideways_roms: std::array::from_fn(|_| alloc::<0x4000>()),
            rom_select:    0,
            sheila_log:    VecDeque::new(),
            current_step:  0,
            via_system:    SystemVia::new(),
            console_buffer: VecDeque::new(),
            crtc:          Crtc::new(),
            video_ula:     VideoUla::new(),
            keyboard:      Keyboard::new(),
            sound:         Sn76489::new(),
        }
    }

    /// Called by the app each frame. Generates enough samples to
    /// keep the audio pipeline full without underrunning.
    pub fn drain_audio_samples(&mut self, n: usize, sample_rate: f32) -> Vec<f32> {
        self.sound.generate_samples(n, sample_rate)
    }

    /// The keyboard matrix, for the host to set each frame.
    pub fn keyboard_mut(&mut self) -> &mut Keyboard  {
        &mut self.keyboard
    }

    /// Compute the current Port A input value the System VIA would
    /// see on its pins. On the BBC, Port A's bit 7 comes from the
    /// keyboard matrix at the row/col currently addressed via ORA.
    pub fn port_a_input(&self) -> u8 {
        let scan_mode = (self.via_system.ic32 & 0x08) == 0;

        let bit7 = if scan_mode {
            // Manual scan mode: column counter held at ORA[3:0].
            // Read the specific (row, col) intersection.
            let col = (self.via_system.ora & 0x0F) as usize;
            let row = ((self.via_system.ora >> 4) & 0x07) as usize;

            self.keyboard.is_down(row, col)
        } else {
            // Auto-scan mode: column counter is free-running. PA7
            // would normally reflect "any key pressed in the selected
            // row, across all columns". We simplify further to "any
            // key pressed anywhere" — this prompts the OS to switch
            // to manual mode where we then give it accurate per-cell
            // info. False positives (key pressed in a row the OS
            // isn't checking) are harmless because the OS verifies
            // in manual mode.
            self.keyboard.any_down()
        };

        if bit7 { 0x80 } else { 0x00 }
    }
    /// IC32, the addressable latch the System VIA drives: one bit per output.
    pub fn ic32(&self) -> u8 {
        self.via_system.ic32
    }

    /// The bitmap picture's layout, from the CRTC's R1, R6 and R9, the bits
    /// per pixel from the Video ULA's mode bits, and the screen base from
    /// IC32 outputs 4 and 5 (Build 16, Stage 4's table).
    pub fn display_geometry(&self) -> DisplayGeometry {
        // The Video ULA's mode bits identify the family of modes, which
        // fixes the colors and so the bits per pixel. Independent of the CRTC.
        let bpp = bpp_for_mode_bits(self.video_ula.mode_bits());
        // Hardware wrap base: IC32 bits 4-5 select where the CRTC address
        // wraps to when it runs past $8000 (screen size select).
        let region_base: u16 = match (self.ic32() >> 4) & 0x03 {
            0b00 => 0x4000,   // 16K (mode 3)
            0b01 => 0x6000,   //  8K (mode 6)
            0b10 => 0x3000,   // 20K (modes 0-2)
            _    => 0x5800,   // 10K (modes 4,5)
        };

        DisplayGeometry {
            bytes_per_line: self.crtc.horizontal_displayed() as usize,
            char_rows:      self.crtc.vertical_displayed() as usize,
            row_pitch:      self.crtc.scanlines_per_row() as usize,
            bpp, region_base,
            scan_lines_to_picture_top: self.crtc.lines_from_vsync_to_picture(),
        }
    }

    /// The bitmap modes' cursor, or `None` while either chip has it off,
    /// when its address is below the screen start, or when its row is off
    /// the screen. Its cell is R14/R15 minus R12/R13, both counts of
    /// cells, with no wrap: the 6845 compares the cursor with its own
    /// count, which runs on past `$7FFF`.
    pub fn bitmap_cursor(&self) -> Option<BitmapCursor> {
        let width = self.video_ula.cursor_width_bytes();
        if !self.crtc.cursor_enabled() || width == 0 {
            return None;
        }
        let cell = usize::from(
            self.crtc.raw_cursor_register()
                .checked_sub(self.crtc.raw_start_register())?,
        );
        let cells_per_row = usize::from(self.crtc.horizontal_displayed());
        if cells_per_row == 0 {
            return None;
        }
        let (col, row) = (cell % cells_per_row, cell / cells_per_row);
        (row < usize::from(self.crtc.vertical_displayed())).then_some(BitmapCursor {
            col, row, width,
            first_line: usize::from(self.crtc.cursor_first_line()),
            last_line:  usize::from(self.crtc.cursor_last_line()),
        })
    }

    /// Reads screen memory as the CRTC address counter does: reads run
    /// linearly from `start`, and any address past $7FFF wraps down into
    /// [base, $8000) — mirroring the BBC's screen-address adder hardware,
    /// where `base` is selected by IC32 bits 4-5. See Build 16 for the
    /// full rationale (and the window-model anti-pattern this replaced).
    ///
    /// # Panics
    ///
    /// Panics if the read passes `$7FFF` and `base` is `$8000` or above.
    pub fn ram_slice_wrapping(
        &self,
        start: u16,     // current screen_start (CRTC R12/R13 × 8)
        len: usize,     // how many bytes to read
        base: u16,      // hardware wrap base from IC32 bits 4-5
    ) -> Vec<u8> {
        let start = start as usize;
        let base  = base  as usize;

        // R12/R13 are $0000 transiently during boot, before the OS
        // programs the mode. Only that (and off-the-end starts) mean
        // "no screen"; a start below the wrap base is legal — the wrap
        // base only matters when the address counter passes $7FFF.
        if start == 0 || start >= 0x8000 {
            return vec![0; len];
        }

        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            let mut addr = start + i;
            if addr >= 0x8000 {
                // Wraps again, as often as needed.
                addr = base + (addr - 0x8000) % (0x8000 - base);
            }
            out.push(self.ram[addr]);
        }
        out
    }

    /// Decode CRTC R12/R13 into a real screen-RAM address, choosing
    /// the encoding based on the current video mode.
    pub fn screen_start(&self) -> u16 {
        let raw = self.crtc.raw_start_register();
        if self.video_ula.is_mode7() {
            Self::decode_mode7(raw)
        } else {
            // Modes 0-6: OS shifted right by 3 before writing,
            // so multiply by 8 to recover.
            raw.wrapping_shl(3)
        }
    }

    /// Turn a Mode 7 CRTC address register pair (R12/R13 for the start,
    /// R14/R15 for the cursor) into a RAM address, as the board does: in
    /// teletext addressing only the lowest 10 bits reach memory, added to
    /// the screen base, $7C00 (service manual §3.3). The other bits are for
    /// the board: bit 5 of R12 is MA13, which selects teletext addressing,
    /// and the emulator takes that from the Video ULA's teletext bit instead.
    fn decode_mode7(raw: u16) -> u16 {
        MODE7_SCREEN_BASE | (raw & 0x03FF)
    }

    /// The Mode 7 cell the CRTC draws the cursor in, as (column, row),
    /// decoded from R14/R15 relative to the screen start and
    /// wrapped within the 1 KB of screen memory, as the renderer wraps.
    /// `None` when R10 has turned the cursor off, or when the cursor sits
    /// in the 24 bytes past the last row.
    pub fn mode7_cursor_cell(&self) -> Option<(usize, usize)> {
        if !self.crtc.cursor_enabled() {
            return None;
        }
        let cursor = Self::decode_mode7(self.crtc.raw_cursor_register());
        let offset = usize::from(cursor.wrapping_sub(self.screen_start()) & 0x03FF);
        let (col, row) = (offset % COLS, offset / COLS);
        (row < ROWS).then_some((col, row))
    }

    /// Whether the CRTC's cursor is lit in frame `frames`: its own blink,
    /// set by R10. See `Crtc::cursor_lit`.
    pub fn cursor_lit(&self, frames: u64) -> bool {
        self.crtc.cursor_lit(frames)
    }

    /// True when the Video ULA is in teletext (Mode 7) mode.
    pub fn is_mode7(&self) -> bool {
        self.video_ula.is_mode7()
    }

    /// The Video ULA's flash-phase bit: true while flashing colors show
    /// their inverse (Build 17, Stage 2).
    pub fn flash_invert(&self) -> bool { self.video_ula.flash_invert() }

    /// The Video ULA's 16 palette slots, each a 4-bit actual color
    /// (Build 21, Stage 1).
    pub fn palette_slots(&self) -> &[u8; 16] {
        self.video_ula.palette_slots()
    }

    /// Mode 7's 1 KB of screen memory, `$7C00`–`$7FFF`.
    pub fn screen_ram_mode7(&self) -> &[u8] {
        &self.ram[0x7C00..0x8000]
    }
    /// Append one byte the OS printed through OSWRCH.
    pub(crate) fn push_console_byte(&mut self, b: u8) {
        // Cap the buffer so a long run cannot grow it forever.
        if self.console_buffer.len() >= 16 * 1024 {
            self.console_buffer.pop_front();
        }
        self.console_buffer.push_back(b);
    }
    /// Non-draining view of the captured console output as a UTF-8
    /// string. Non-UTF-8 bytes are lossily replaced (BBC OSWRCH
    /// occasionally emits high-bit control codes that aren't valid
    /// UTF-8). Used by the boot tests to `.contains()`-check for
    /// expected output after running BASIC.
    pub fn console_output_as_string(&self) -> String {
        let bytes: Vec<u8> = self.console_buffer.iter()
            .copied()
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
    /// Diagnostic peek at a RAM byte. Bypasses SHEILA logging and I/O
    /// dispatch — only valid for the 0x0000..=0x7FFF RAM range; any
    /// other address returns 0.
    pub fn peek_ram(&self, addr: u16) -> u8 {
        if addr < 0x8000 { self.ram[addr as usize] } else { 0 }
    }
    /// Take every byte caught at the OSWRCH trap since the last drain.
    pub fn drain_console(&mut self) -> std::collections::vec_deque::Drain<'_, u8> {
        self.console_buffer.drain(..)
    }
    /// Copy a 16 KB OS image into `$C000`–`$FFFF`.
    ///
    /// # Panics
    ///
    /// Panics if `bytes` is not exactly 16,384 bytes long.
    pub fn load_os_rom(&mut self, bytes: &[u8]) {
        self.os_rom.copy_from_slice(bytes);
    }
    /// Copy a 16 KB image into sideways slot `slot` (0 to 15).
    ///
    /// # Panics
    ///
    /// Panics if `slot` is above 15 or `bytes` is not exactly 16,384 bytes long.
    pub fn load_sideways_rom(&mut self, slot: u8, bytes: &[u8]) {
        self.sideways_roms[slot as usize].copy_from_slice(bytes);
    }
    /// Take every SHEILA log entry recorded since the last drain, oldest first.
    pub fn drain_sheila_log(&mut self)
        -> std::collections::vec_deque::Drain<'_, SheilaEntry> {
        self.sheila_log.drain(..)
    }
    /// Append one entry, dropping the oldest once 1,024 are held.
    pub(crate) fn push_sheila_log(&mut self, e: SheilaEntry) {
        if self.sheila_log.len() >= 1024 { self.sheila_log.pop_front(); }
        self.sheila_log.push_back(e);
    }
    /// Log an access to FRED or JIM, with step number 0.
    fn log_stub(&mut self, addr: u16, device: &'static str, is_write: bool,
        value: Option<u8>) {
        self.push_sheila_log(SheilaEntry { is_write, addr, value, device, step_no: 0 });
    }
}

impl Bus for BbcBus {
    fn memory_read(&mut self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x7FFF => self.ram[addr as usize],
            0x8000..=0xBFFF => self.sideways_roms[self.rom_select as usize & 0x0F]
                [(addr - 0x8000) as usize],
            0xC000..=0xFBFF => self.os_rom[(addr - 0xC000) as usize],
            0xFC00..=0xFCFF => { self.log_stub(addr, "FRED", false, None); 0xFF }
            0xFD00..=0xFDFF => { self.log_stub(addr, "JIM",  false, None); 0xFF }
            0xFE00..=0xFEFF => sheila::memory_read(self, (addr & 0xFF) as u8),
            0xFF00..=0xFFFF => self.os_rom[(addr - 0xC000) as usize],
        }
    }

    fn memory_write(&mut self, addr: u16, value: u8) {
        match addr {
            0x0000..=0x7FFF => self.ram[addr as usize] = value,
            0x8000..=0xBFFF => { /* writes to sideways ROM ignored on Model B */ }
            0xC000..=0xFBFF => { /* writes to OS ROM ignored */ }
            0xFC00..=0xFCFF => self.log_stub(addr, "FRED", true, Some(value)),
            0xFD00..=0xFDFF => self.log_stub(addr, "JIM",  true, Some(value)),
            0xFE00..=0xFEFF => sheila::memory_write(self, (addr & 0xFF) as u8, value),
            0xFF00..=0xFFFF => { /* writes to OS ROM ignored */ }
        }
    }
}
