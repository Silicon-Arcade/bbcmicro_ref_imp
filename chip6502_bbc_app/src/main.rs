// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! The BBC Micro emulator application: the host shell around the machine.
//!
//! `main` finds the chip6502 home, loads Acorn's two ROMs from its `roms`
//! folder and builds a `BbcMicro` before any window opens, so a missing ROM
//! stops the program with a message that names the file. `update` then runs
//! the machine at 2 MHz against real time, draws its Mode 7 screen in the
//! central panel, and shows the registers, console and SHEILA log behind
//! the Diagnostics button. All state lives in `AppState`, and egui redraws
//! the window from it every frame.
//!
//! Introduced in *BBC Micro Expansion Set*, Build 1 — The Workspace and the
//! Window; the machine, the ROM loader and the pacing loop in Build 2; the
//! screen in Build 5.

#![forbid(unsafe_code)]

mod home;
mod keyboard_egui;
mod main_helpers;
mod sound;
#[cfg(test)]
mod tests_unit;

use crate::sound::{start_audio, AudioOutput};
use chip6502_bbc::{BbcMicro, SheilaEntry};
use eframe::egui;
use std::path::{Path, PathBuf};

const OS_ROM_FILE:    &str = "OS120.ROM";
const BASIC_ROM_FILE: &str = "BASIC2.ROM";
const ROM_SIZE:       usize = 0x4000;

// HOSTFS.ROM is this project's own, so it is compiled into the binary.
// Unlike env!, which bakes in a *path*, include_bytes! bakes in the
// file's *contents* — they travel with the executable, and the user
// supplies only the two files we cannot ship. The path is relative to
// this source file.
const HOSTFS_ROM: &[u8] = include_bytes!("../../chip6502_bbc/roms/HOSTFS.ROM");

const FB_WIDTH: usize = 640;        // Was 480
const FB_HEIGHT: usize = 500;
const FB_SIZE: usize = FB_WIDTH * FB_HEIGHT * 4; // RGBA

// The window around the screen, in egui's points: the toolbar's height,
// the central panel's 8-point margin on each side, and the default
// widths of the three diagnostic panels: about 160 for the registers,
// 360 each for the console and the SHEILA log.
const TOOLBAR_H: f32 = 22.0;
const MARGINS: f32 = 16.0;
const DIAGNOSTICS_W: f32 = 880.0;

/// The window size that fits the screen, plus the diagnostic panels
/// while they are shown.
fn window_size(show_diagnostics: bool) -> egui::Vec2 {
    let panels = if show_diagnostics { DIAGNOSTICS_W } else { 0.0 };
    egui::vec2(
        FB_WIDTH as f32 + MARGINS + panels,
        FB_HEIGHT as f32 + TOOLBAR_H + MARGINS,
    )
}

/// Everything the application keeps from one frame to the next.
struct AppState {
    bbc:               BbcMicro,
    sheila_log_lines:  Vec<String>,
    show_sheila_log:   bool,           // the log's toggle; off by default
    cpu_is_running:    bool,
    // The host keys held, and what each holds down on the BBC.
    host_keyboard:    keyboard_egui::HostKeyboard,
    // When the machine last ran, for step_cpu's cycle budget; None until it first runs.
    last_step_instant: Option<std::time::Instant>,
    console_lines:    Vec<String>,    // finished lines captured via OSWRCH
    // The console line still being built, byte by byte, until a newline arrives.
    current_line:     String,
    texture:          Option<egui::TextureHandle>,
    framebuffer:      Vec<u8>,      // RGBA, 640 × 500 × 4
    // Concealed text's reveal switch; conceal is not built yet (Build 8).
    reveal:           bool,
    audio: Option<AudioOutput>,   // None = no device, run silent
    // Why the machine last stopped by itself, shown in the toolbar.
    stop_reason:      Option<String>,
}

/// Build the machine from a chip6502 home: Acorn's ROMs from `<home>/roms/`,
/// and HostFS serving `<home>/hostfs/`, which is created if missing.
///
/// # Errors
///
/// Returns `AppError::Rom` if a ROM is missing, unreadable or the wrong size,
/// and `AppError::Init` if the machine rejects the images.
pub fn boot(home: &Path) -> Result<BbcMicro, AppError> {
    let roms = home.join("roms");
    // `?` converts a RomError into an AppError, through the #[from] on AppError::Rom.
    let os_rom    = load_rom(&roms.join(OS_ROM_FILE),    ROM_SIZE)?;
    let basic_rom = load_rom(&roms.join(BASIC_ROM_FILE), ROM_SIZE)?;
    let hostfs = home.join("hostfs");
    // A home set up by hand (via CHIP6502_HOME) may have roms/ but no
    // hostfs/ yet. Creating it saves a puzzling "Disk fault" at the
    // first *CAT; if it can't be created, say so and let HostFS report
    // the fault when the folder is actually used.
    if let Err(e) = std::fs::create_dir_all(&hostfs) {
        tracing::warn!(target: "bbc::lifecycle",
            "cannot create HostFS folder {}: {e}", hostfs.display());
    }
    // BbcMicro::new fails with a String; AppError has no #[from] for it,
    // so map_err wraps it in AppError::Init by hand.
    let micro = BbcMicro::new(&os_rom, &basic_rom, HOSTFS_ROM, &hostfs)
        .map_err(AppError::Init)?;
    Ok(micro)
}

impl AppState {
    /// Find the home, boot the machine, and start paused with the log hidden.
    fn new() -> Result<Self, AppError> {
        // `?` converts a HomeError into an AppError, through the #[from]
        // on AppError::Home.
        let home = home::locate()?;
        tracing::info!(target: "bbc::lifecycle", "chip6502 home: {}", home.display());
        Ok(Self {
            bbc:               boot(&home)?,
            sheila_log_lines:  Vec::new(),
            show_sheila_log:   false,
            cpu_is_running:    false,
            host_keyboard: keyboard_egui::HostKeyboard::default(),
            last_step_instant: None,
            console_lines:     Vec::new(),
            current_line:      String::new(),
            texture: None,
            framebuffer: {
                // Opaque black, not vec![0; ...]: all-zero RGBA is TRANSPARENT
                // black, and egui composites the theme background (white) through
                // it until the first renderer runs and paints alpha = 0xFF.
                let mut fb = vec![0u8; FB_SIZE];
                // Step through the RGBA framebuffer four bytes (one pixel) at a
                // time and set each pixel's alpha byte to 0xFF, so the whole
                // image is fully opaque.
                for px in fb.chunks_exact_mut(4) { px[3] = 0xFF; }
                fb
            },
            reveal: false,
            audio: start_audio(),
            stop_reason: None,
        })
    }
}

/// One SHEILA log entry as a line of the panel.
fn format_sheila_entry(e: &SheilaEntry) -> String {
    let mark = if e.is_write { 'W' } else { 'R' };
    let val = match e.value {
        Some(v) => format!(" = ${:02X}", v),
        None    => "       ".to_string(), // pad reads so write/read columns align
    };
    format!(
        "step {:>6}  SHEILA {} ${:04X}{}  ({})",
        e.step_no, mark, e.addr, val, e.device,
    )

}

/// The ways loading one ROM image can fail.
#[derive(Debug, thiserror::Error)]
pub enum RomError {
    /// The file does not exist.
    #[error(
        "ROM file not found: {path}\n\
         The roms folder needs {} and {}, {} bytes each (names must match exactly). \
         These are Acorn's ROMs and are not supplied with this emulator: \
         use your own copies.",
        OS_ROM_FILE, BASIC_ROM_FILE, ROM_SIZE
    )]
    NotFound { path: PathBuf },

    /// The file exists but is not the size a ROM must be.
    #[error("ROM file at {path} has size {actual} bytes, expected {expected}")]
    WrongSize {
        path:     PathBuf,
        actual:   usize,
        expected: usize,
    },

    /// The file exists but could not be read.
    #[error("failed to read ROM at {path}: {source}")]
    Io {
        path:   PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// Read a ROM image and validate its size. Maps the three ways this
/// can fail onto the typed `RomError` variants so the boundary can
/// print exactly what went wrong (which file, what size, what io error).
fn load_rom(path: &std::path::Path, expected: usize) -> Result<Vec<u8>, RomError> {
    let bytes = std::fs::read(path).map_err(|source| {
        if source.kind() == std::io::ErrorKind::NotFound {
            RomError::NotFound { path: path.to_path_buf() }
        } else {
            RomError::Io { path: path.to_path_buf(), source }
        }
    })?;
    if bytes.len() != expected {
        return Err(RomError::WrongSize {
            path: path.to_path_buf(),
            actual: bytes.len(),
            expected,
        });
    }
    Ok(bytes)
}

/// Every error that can reach `main`.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    // Headline only: main() prints the source chain, which carries the
    // detail. Repeating it here with {0} would print every message twice.
    /// No chip6502 home was found.
    #[error("could not find the chip6502 home folder")]
    Home(#[from] home::HomeError),

    /// A ROM could not be loaded.
    #[error("could not load a ROM")]
    Rom(#[from] RomError),

    // BbcMicro::new returns Result<_, String>, so no #[from] here:
    // convert at the call site with .map_err(AppError::Init).
    /// The machine rejected the ROM images.
    #[error("BBC init: {0}")]
    Init(String),

    /// The window or its event loop failed.
    #[error("window/event loop: {0}")]
    Eframe(#[from] eframe::Error),
}

impl eframe::App for AppState {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // --- Run the machine; Stage 5 writes both methods ---
        if self.cpu_is_running {
            self.step_cpu();
            self.drain_sheila_events();
            // Request the next frame now, so the machine keeps running without input.
            ctx.request_repaint();
        }
        self.drain_console_into();

        // --- The host's keys, into the BBC's keyboard matrix ---
        self.handle_keyboard_input(ctx);

        // f12 - Reboot
        if ctx.input(|i| i.key_pressed(egui::Key::F12)) {
            self.handle_keyboard_f12();
        }

        // f11 - Memory dump
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            self.handle_keyboard_f11();
        }

        egui::TopBottomPanel::top("controls").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Run / Pause").clicked() {
                    self.cpu_is_running = !self.cpu_is_running;
                    self.stop_reason = None;
                }
                ui.label(format!(
                    "Status: {}",
                    if self.cpu_is_running { "Running" } else { "Paused" }
                ));
                // Why the machine stopped by itself, if it did (Build 19).
                if let Some(reason) = &self.stop_reason {
                    ui.colored_label(egui::Color32::LIGHT_RED, reason);
                }
                // A button that stays pressed while the bool is true
                if ui.toggle_value(&mut self.show_sheila_log, "Diagnostics").changed() {
                    let size = window_size(self.show_sheila_log);
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
                }
            });
        });

        // The panels that look inside the machine, shown together from the
        // Diagnostics button and hidden by default.
        if self.show_sheila_log {
            egui::SidePanel::right("registers").show(ctx, |ui| {
                ui.heading("Registers");
                // While running they change faster than anyone can read
                if self.cpu_is_running {
                    ui.label("Pause to read them.");
                } else {
                    let regs = self.bbc.registers();
                    ui.monospace(format!("PC ${:04X}", regs.pc));
                    ui.monospace(format!("A ${:02X}  X ${:02X}  Y ${:02X}",
                        regs.a, regs.x, regs.y));
                    ui.monospace(format!("SP ${:02X}  P ${:02X}", regs.sp, regs.p));
                }
            });

            egui::SidePanel::right("console")
            .resizable(true)
            .default_width(360.0)
            .show(ctx, |ui| {
            ui.heading("Console (OSWRCH)");
            ui.label("Characters captured at the $FFEE PC-trap.");
            egui::ScrollArea::vertical()
                .auto_shrink([false; 2])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in &self.console_lines {
                        ui.monospace(line);
                    }
                    if !self.current_line.is_empty() {
                        ui.monospace(&self.current_line);
                    }
                });
            });

            egui::SidePanel::right("sheila_log")
            .resizable(true)
            .default_width(360.0)
            .show(ctx, |ui| {
            ui.heading("SHEILA log");
            egui::ScrollArea::vertical()
                .auto_shrink([false; 2])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in &self.sheila_log_lines {
                        ui.monospace(line);
                    }
                });
            });
        }

        self.render_framebuffer();
        self.upload_texture(ctx);

        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(tex) = &self.texture {
                let bus = self.bbc.bus();

                // The rectangle of the framebuffer the current mode draws,
                // in pixels. The image shows only this part of the texture.
                let (native_w, native_h) = if bus.is_mode7() {
                    (480, 500)
                } else {
                    let g = bus.display_geometry();
                    if g.bytes_per_line == 0 || g.char_rows == 0 {
                        // Power-on: CRTC not programmed yet. A zero-sized UV rect is
                        // undefined sampling (renders as a white panel) — show the
                        // full black framebuffer instead.
                        (FB_WIDTH, FB_HEIGHT)
                    } else {
                        (g.bytes_per_line * 8, g.char_rows * g.row_pitch)
                    }
                };

                let size = egui::vec2(FB_WIDTH as f32, FB_HEIGHT as f32);
                let uv = egui::Rect::from_min_max(
                    egui::pos2(0.0, 0.0),
                    egui::pos2(
                        native_w as f32 / FB_WIDTH  as f32,
                        native_h as f32 / FB_HEIGHT as f32,
                    ),
                );
                ui.add(
                    egui::Image::new(egui::load::SizedTexture::new(tex.id(), size))
                        .uv(uv),
                );
            }
        });
    }
}

fn main()  {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        let mut src = std::error::Error::source(&e);
        while let Some(s) = src {
            eprintln!("  caused by: {s}");
            src = s.source();
        }
        std::process::exit(1);
    }
}

/// Build the machine, then open the window and run it until it closes.
fn run() -> Result<(), AppError> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,bbc=info".into()),
        )
        .with_target(true)
        .with_ansi(false)
        .init();
    let app = AppState::new()?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(window_size(false)),
        ..Default::default()
    };
    eframe::run_native("BBC Micro Emulator", options,
        Box::new(move |_cc| Ok(Box::new(app))))?;
    Ok(())
}
