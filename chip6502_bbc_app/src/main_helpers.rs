// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! The work `update` does each frame, as methods on `AppState`.
//!
//! `step_cpu` runs the machine for the cycles owed since the last call:
//! the time since then, clamped to 100 ms, at 2 MHz. That keeps the BBC's
//! own time however often the window is woken. `drain_sheila_events` moves
//! the bus's SHEILA log into the panel, or discards it while the panel is
//! hidden. `render_framebuffer` and `upload_texture` draw the screen once
//! per repaint.
//!
//! Introduced in Build 2 — The Machine, Its Memory Map and Timing; the
//! screen in Build 5.

use crate::{AppState, format_sheila_entry};
use crate::{FB_WIDTH, FB_HEIGHT};
use crate::keyboard_egui::{release_focus, text_field_has_focus};
use chip6502_bbc::{mode7_dump, render_mode7_frame, render_bitmap_frame, bands_from_bus,
                   bands_from_changes};
use ringbuf::traits::{Observer, Producer};   // vacant_len / try_push

impl AppState {
    /// Draw the machine's screen memory, and the CRTC's cursor while its
    /// blink has it lit, into the framebuffer.
    pub(crate) fn render_framebuffer(&mut self) {

        // Flash and the cursor's blink are timed in the machine's own
        // 50 Hz frames, not this window's repaints, so they run at the
        // same speed on every display.
        let frames = self.bbc.frames();

        // Flashing text cursor, from the CRTC's own registers: R14/R15 give
        // its cell, R10 whether it is shown and how it blinks. Not from the
        // OS's workspace copy at $0318/$0319 (which the F11 dump still
        // prints): a program that hides the cursor leaves a column and row
        // there.
        let cursor_lit = self.bbc.bus().cursor_lit(frames);
        let cursor = self.bbc.bus().mode7_cursor_cell().filter(|_| cursor_lit);

        let bus = self.bbc.bus();
        let screen_start = bus.screen_start();

        if bus.is_mode7() {
            render_mode7_frame(bus.screen_ram_mode7(), &mut self.framebuffer,
                               screen_start, frames, self.reveal, cursor, FB_WIDTH);
        } else {
            // Flash phase from hardware (ULA control bit 0), not our frame count.
            let flash_on = !bus.flash_invert();
            // A band for each mode or palette change in the last finished
            // frame; until a frame has ended, one band from the Video ULA
            // as it stands (Build 21, Stages 1 and 4).
            let changes = self.bbc.display_changes_last_frame();
            let bands = if changes.is_empty() {
                bands_from_bus(bus, flash_on)
            } else {
                let picture_top = bus.display_geometry().scan_lines_to_picture_top;
                bands_from_changes(changes, picture_top, flash_on)
            };
            render_bitmap_frame(bus, &bands, &mut self.framebuffer, FB_WIDTH, cursor_lit);
        }
    }

    /// Copy the framebuffer into the screen's texture, creating it on the
    /// first frame.
    pub(crate) fn upload_texture(&mut self, ctx : &egui::Context) {
        let img = egui::ColorImage::from_rgba_unmultiplied(
            [FB_WIDTH, FB_HEIGHT], &self.framebuffer
        );
        match &mut self.texture {
            Some(tex) => tex.set(img, egui::TextureOptions::NEAREST),
            None      => self.texture = Some(ctx.load_texture(
                "mode7", img, egui::TextureOptions::NEAREST
            )),
        }
    }

    /// Run the machine for the cycles owed since the last call.
    pub(crate) fn step_cpu(&mut self) {
        const CPU_HZ: f64 = 2_000_000.0;
        let now = std::time::Instant::now();
        let elapsed = self.last_step_instant
            // How long since the previous call — whatever woke that one.
            // A vsync repaint, a keystroke and a timer are indistinguishable
            // here, which is the whole point: we read the clock for how long,
            // never why.
            .map(|t| now.duration_since(t))
            // First call of the session has no previous instant to measure
            // from. 33 ms is a guess for one frame's worth, used once.
            .unwrap_or(std::time::Duration::from_millis(33))
            // Clamp: after a pause, a window drag, or a debugger stop the
            // gap can be huge — without the clamp we'd freeze trying to
            // "catch up" minutes of emulated time in one frame.
            .min(std::time::Duration::from_millis(100));
        // Hand the anchor to the next call. Every call both reads this and
        // rewrites it, which is what chains the gaps together with no
        // cumulative drift.
        self.last_step_instant = Some(now);

        // Seconds × cycles-per-second = cycles owed. The only line that
        // differs from a fixed-budget loop; everything below is the same.
        let mut budget = (elapsed.as_secs_f64() * CPU_HZ) as i64;
        while budget > 0 {
            let pc_before = self.bbc.pc();
            budget -= self.bbc.step() as i64;
            if self.bbc.pc() == pc_before {
                // JMP-self halt: the program is waiting on itself, or the
                // core met an opcode it does not model (Build 19).
                if let Some((op, pc)) = self.bbc.last_unimplemented_opcode()
                    .filter(|&(_, pc)| pc == pc_before)
                {
                    tracing::warn!(target: "bbc::cpu", opcode = op, pc = pc,
                        "CPU stopped: opcode not emulated");
                    self.stop_reason = Some(format!(
                        "Stopped: opcode ${op:02X} at ${pc:04X} is not emulated"));
                }
                self.cpu_is_running = false;
                break;
            }
        }

        // Top the audio ring up from the chip's state after this run's
        // writes: asking for the ring's free space keeps it near full with
        // no clock arithmetic (Build 18, Stage 4).
        if let Some(audio) = self.audio.as_mut() {
            let want = audio.producer.vacant_len();
            for s in self.bbc.bus_mut().drain_audio_samples(want, audio.sample_rate) {
                let _ = audio.producer.try_push(s);
            }
        }
    }

    /// Move the bus's SHEILA log into the panel's lines.
    pub(crate) fn drain_sheila_events(&mut self) {
        // With the log hidden, empty the bus's queue anyway, so turning the
        // log on shows what happens from then, but skip formatting entries
        if self.show_sheila_log {
            for entry in self.bbc.bus_mut().drain_sheila_log() {
                self.sheila_log_lines.push(format_sheila_entry(&entry));
            }
            // Bound the UI Vec so a long boot session doesn't grow it forever.
            if self.sheila_log_lines.len() > 5000 {
                self.sheila_log_lines.drain(..1000);
            }
        } else {
            for _ in self.bbc.bus_mut().drain_sheila_log() {}
        }
    }

    /// Set the BBC's keyboard matrix from the host keys held this frame.
    /// Unless a text field has the keyboard, the focus is released first,
    /// so a key such as SPACE cannot click a button TAB has focused.
    pub(crate) fn handle_keyboard_input(&mut self, ctx: &egui::Context) {
        if !text_field_has_focus(ctx) {
            release_focus(ctx);
        }
        let kb = self.bbc.bus_mut().keyboard_mut();
        ctx.input(|input| self.host_keyboard.update(input, kb));
    }

    /// F12 is BREAK: restart the processor, keeping RAM, and clear the
    /// app's logs of the previous run.
    pub(crate) fn handle_keyboard_f12(&mut self) {
        self.bbc.break_reset();
        self.sheila_log_lines.clear();
        self.console_lines.clear();
        self.current_line.clear();
    }

    /// F11: print Mode 7 screen memory and the OS's screen variables to
    /// standard error.
    pub(crate) fn handle_keyboard_f11(&mut self) {
        eprint!("{}", mode7_dump(self.bbc.bus()));
    }

    /// Move the bytes caught at the OSWRCH trap into the console's lines.
    pub(crate) fn drain_console_into(&mut self) {
        for byte in self.bbc.bus_mut().drain_console() {
            match byte {
                0x0D => {
                    self.console_lines
                        .push(std::mem::take(&mut self.current_line));
                }
                0x0A => {}   // LF: ignore; BBC OS uses CR as the newline
                0x20..=0x7E => self.current_line.push(byte as char),
                _ => {}      // BEL, FF, MODE 7 control codes — ignored
            }
        }
        // Bound the lines vec so a long session doesn't grow it forever.
        if self.console_lines.len() > 5000 {
            self.console_lines.drain(..1000);
        }
    }
}
