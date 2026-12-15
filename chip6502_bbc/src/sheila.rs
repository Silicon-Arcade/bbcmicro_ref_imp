// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! SHEILA, the page `$FE00`–`$FEFF` where the Model B's own chips live.
//!
//! Every access is logged with the device that owns its address, so the
//! window can show how far the OS's start-up has got. A write anywhere in
//! `$FE30`–`$FE3F` selects the sideways ROM slot, and `$FE40`–`$FE5F` reach
//! the System VIA's sixteen registers twice over. The ACIA's stub reads as an
//! idle chip and the joystick converter's as a finished conversion with the
//! stick centered; every other read answers `$FF`. Writes to `$FE40` and
//! `$FE50` also strobe the sound chip. The page's layout is the table in
//! Build 2, Stage 2.
//!
//! Introduced in Build 2 — The Machine, Its Memory Map and Timing; the
//! System VIA and the idle ACIA in Build 3; the sound strobe in Build 18;
//! the converter stub in Build 20.

use crate::bbc_bus::BbcBus;

/// One SHEILA access — what the UI's SHEILA panel displays.
#[derive(Clone, Debug)]
pub struct SheilaEntry {
    /// True for a write, false for a read.
    pub is_write: bool,
    /// The full address, `$FE00`–`$FEFF`.
    pub addr:     u16,
    /// The value written; `None` for a read.
    pub value:    Option<u8>,
    /// The device that owns the address, such as `"SystemVIA"`.
    pub device:   &'static str,
    /// The machine's instruction count when the access happened.
    pub step_no:  u64,
}

/// Answer a read of SHEILA offset `offset`, logging it with the value read.
pub fn memory_read(bus: &mut BbcBus, offset: u8) -> u8 {
    let value = match offset {
        0x00..=0x07 => {
            // The CRTC has 2 ports, mirrored every 2 bytes.
            // $FE00/$FE02/$FE04/... mirror the address register,
            // $FE01/$FE03/$FE05/... mirror the data port.
            let reg = offset & 0x01;
            bus.crtc.read(reg)
        }
        0x20..=0x2F => {
            let reg  = offset & 0x01;
            bus.video_ula.read(reg)
        }
        0x08..=0x0F => {
            // ACIA status / data ports. Stub: signal "idle, ready to transmit,
            // nothing received, no IRQ" so the OS's input-polling loop doesn't
            // mistake the stub for a busy device.
            match offset {
                0x08 => 0x02,   // status: TDRE only
                0x09 => 0x00,   // data:   no character
                _    => 0xFF,
            }
        }
        0x40..=0x5F => {
            let reg = offset & 0x0F;
            let pa_input = bus.port_a_input();        // immutable borrow ends here
            bus.via_system.read(reg, pa_input)
        }
        // ADC (uPD7002): stub as "conversion complete, joystick centered,
        // fire not pressed." Fire is actually on VIA PB4/PB5, not the ADC —
        // this is purely for joystick position reads.
        //
        // 4 registers mirror across the 32-byte block via `offset & 0x03`.
        0xC0..=0xDF => {
            let reg = offset & 0x03;
            match reg {
                // STATUS: bit 7 clear = "conversion complete" (games polling
                // for this exit the wait loop immediately). Other bits don't
                // matter for the stub.
                0x0 => 0x40,
                // HIGH byte: $80 = midway = joystick centered on this axis.
                0x1 => 0x80,
                // LOW byte: $00, so the reading is $8000, the midpoint of
                // the range, which a centered joystick gives (AUG §26.1).
                0x2 => 0x00,
                // Register 3 unused on uPD7002.
                _   => 0x00,
            }
        }
        _ => 0xFF,
    };
    trace_sheila(bus, offset, false, value);
    value
}

/// Handle a write to SHEILA offset `offset`, logging it.
pub fn memory_write(bus: &mut BbcBus, offset: u8, value: u8) {
    match offset {
        0x00..=0x07 => bus.crtc.write(offset & 0x01, value),

        // Video ULA: $FE20 control, $FE21 palette. Mirrored every 2 bytes.
        0x20..=0x2F => {
            bus.video_ula.write(offset & 0x01, value)
        },

        // ROMSEL: latch the sideways ROM slot mapped at $8000-$BFFF.
        0x30..=0x3F => {
            bus.rom_select = value & 0x0F;
        }
        // IC32 bit 0 (SOUND) 1→0 transition = "chip latches port A byte"
        0x40 | 0x50 => {
            let old_ic32 = bus.via_system.ic32;

            // Actually apply the write — this updates ORB and the IC32
            // latch (via the addressable-latch mechanism inside via_system).
            // Without this line the write is a no-op and IC32 never changes.
            bus.via_system.write(0x00, value);

            let new_ic32 = bus.via_system.ic32;

            // Sound strobe: IC32 bit 0 is the SN76489's /WE, active LOW.
            // On the falling (1→0) edge the chip latches the port-A byte
            // (Build 18, Stage 3).
            if (old_ic32 & 0x01) == 1 && (new_ic32 & 0x01) == 0 {
                let byte = bus.via_system.ora;
                bus.sound.write_byte(byte);
            }
        }

        0x41..=0x4F | 0x51..=0x5F => {
            let reg = offset & 0x0F;
            bus.via_system.write(reg, value);

            // The keyboard chip's "any key in current column" output is
            // wired to CA2. After any write that might change the
            // selected column (ORA) or ack the previous CA2 (IFR), we
            // re-evaluate whether CA2 should be asserted.
            if matches!(reg, 0x01 | 0x0F | 0x0D) {
                let auto_scan = (bus.via_system.ic32 & 0x08) != 0;
                let key_in_selected_col = if auto_scan {
                    // Auto-scan mode: column counter free-runs, CA2 asserts when
                    // any *interrupt-wired* key is pressed anywhere. Row 0 is not
                    // interrupt-wired — see Keyboard::any_interrupting_down.
                    bus.keyboard.any_interrupting_down()
                } else {
                    // Manual mode: column held at ORA[3:0]. CA2 asserts if any key
                    // in rows 1-7 of that column is pressed (row 0 excluded, as on
                    // real hardware — holding SHIFT must not re-trigger CA2).
                    let col = (bus.via_system.ora & 0x0F) as usize;
                    (1..8).any(|row| bus.keyboard.is_down(row, col))
                };
                if key_in_selected_col {
                    bus.via_system.pulse_ca2();
                }
            }
        }
        _ => {}
    }
    trace_sheila(bus, offset, true, value);
}

/// Log a SHEILA access to the bus's ring-buffer and to tracing.
fn trace_sheila(bus: &mut BbcBus, offset: u8, is_write: bool, value: u8) {
    let device = device_for(offset);
    let step_no = bus.current_step;

    // Push to the SHEILA log, which the SHEILA panel drains each frame.
    bus.push_sheila_log(SheilaEntry {
        is_write,
        addr: 0xFE00 | offset as u16,
        value: Some(value),
        device,
        step_no,
    });

    tracing::trace!(
        target: "bbc::sheila",
        step = step_no,
        rw = if is_write { "W" } else { "R" },
        addr = format_args!("${:04X}", 0xFE00 | offset as u16),
        value = format_args!("${:02X}", value),
        device = device,
        "sheila"
    );
}

/// Which peripheral owns `offset`. Used only for the SHEILA log's
/// `device` field.
fn device_for(offset: u8) -> &'static str {
    match offset {
        0x00..=0x07 => "CRTC",
        0x08..=0x0F => "ACIA",
        0x10..=0x1F => "SerialULA",
        0x20..=0x2F => "VideoULA",
        0x30..=0x3F => "ROMSEL",
        0x40..=0x5F => "SystemVIA",
        0x60..=0x7F => "UserVIA",
        0x80..=0x9F => "FDC",
        0xA0..=0xBF => "ADLC",
        0xC0..=0xDF => "ADC",
        0xE0..=0xFF => "Tube",
    }
}
