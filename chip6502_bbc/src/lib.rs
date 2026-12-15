// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! A BBC Micro Model B emulator, as a library with no window and no audio
//! device - these get added in the chip6502_bbc_app crate.
//!
//! This crate is the reference implementation of the machine in *BBC Micro
//! Expansion Set*: the memory map, the device stubs in SHEILA, and
//! [`BbcMicro`], which joins Book 1's processor to them.
//! [`BbcMicro`] owns a [`BbcBus`] and steps the processor against it; the bus
//! routes each address to RAM, the paged ROM, the OS ROM or a SHEILA device:
//! the 6845 CRTC, the Video ULA, the System VIA with the keyboard, the
//! SN76489 sound chip and the converter stub. HostFS stands in for a disk
//! system by trapping the OS's filing-system vectors and serving them from a
//! folder on the host. The renderers turn screen memory into RGBA pixels:
//! Mode 7 from the teletext cells, Modes 0 to 6 in bands that follow the
//! mode and palette changes made during a frame. The window, the host
//! keyboard and the audio device live in `chip6502_bbc_app`.
//!
//! Introduced in *BBC Micro Expansion Set*, Build 1 — The Workspace and the Window.
//!
//! See <https://leanpub.com/bbcmicroexpansionset> for the ebook, or
//! <https://www.silicon-arcade.com> for the paperback.
//!
//! # Example
//!
//! Find the matrix key for a typed character and hold it down. Capital A
//! is the A key, row 4, column 1, with SHIFT (the keyboard matrix table in
//! *BBC Micro Expansion Set*, Build 6 — Keyboard Matrix and the BBC BASIC
//! Milestone):
//!
//! ```
//! use chip6502_bbc::{Keyboard, bbc_key_for_char};
//!
//! let (row, col, needs_shift) = bbc_key_for_char('A').expect("A is on the keyboard");
//! assert_eq!((row, col, needs_shift), (4, 1, true));
//!
//! let mut keyboard = Keyboard::new();
//! keyboard.set(row, col, true);
//! assert!(keyboard.is_down(4, 1));
//! assert!(keyboard.any_interrupting_down());
//! ```
//!
//! # Modules and where the book builds them
//!
//! The table uses the short form of each chapter's name.
//!
//! | Module | What it holds | Introduced in |
//! |---|---|---|
//! | `bbc_bus` | [`BbcBus`], the memory map | Build 2; the VIA and console in Build 3 |
//! | `sheila` | the SHEILA page's device decoding | Build 2; sound in Build 18; converter stub in Build 20 |
//! | `bbc_micro` | [`BbcMicro`]: stepping, timing, traps, BREAK, paste | Build 2; later parts in Builds 3, 5, 6, 7 and 21 |
//! | `system_via` | the System VIA and its interrupts | Build 3 |
//! | `crtc` | the 6845 CRTC registers | Build 5 |
//! | `video_ula` | the Video ULA control and palette | Build 5; palette colors in Build 17 |
//! | `video_mode7` | the teletext renderer, [`render_mode7_frame`] | Build 5; cursor, hold, double height and flash in Build 8 |
//! | `keyboard` | [`Keyboard`] and [`bbc_key_for_char`] | Build 6 |
//! | `mode7_dump` | [`mode7_dump`], the F11 text dump | Build 7 |
//! | `hostfs`, `hostfs_error`, `hostfs_osfile` | HostFS, its errors, LOAD and SAVE | Build 9; names in Build 12; mounts in Build 13 |
//! | `hostfs_channel` | [`ChannelTable`], open files | Build 10 |
//! | `hostfs_oscli` | star commands | Build 11 |
//! | `hostfs_osgbpb` | OSGBPB | Build 11; reads and writes in Build 14 |
//! | `video_modes_bitmap` | Modes 0 to 6, [`Band`], [`render_bitmap_frame`] | Build 16; color in Build 17; bands in Build 21 |
//! | `video_palette` | the actual colors and palette builders | Build 17 |
//! | `sound_sn76489` | [`Sn76489`] | Build 18 |
//! | `video_mode_change_log` | the record of changes, [`DisplayChange`] | Build 21 |
//!
//! # Running the tests
//!
//! `cargo test -p chip6502_bbc` runs the unit and functional tests and the
//! example above. Tests that boot the machine need `OS120.ROM` and
//! `BASIC2.ROM` in `chip6502_bbc/roms`; without them each prints
//! `skipped: no ROMs` and returns. `cargo test -p chip6502_bbc -- --ignored`
//! also runs the sound capture, which writes a WAV file to listen to.

// Clippy's default lints apply: each build ends with
// `cargo clippy -- -D warnings` passing. Introduced in Build 1. These
// three are off for the whole crate, and each `reason` says why
#![allow(clippy::identity_op, reason = "`+ 0` keeps similar lines aligned")]
#![allow(clippy::too_many_arguments, reason = "Mode 7 helpers take a cell's state")]
#![allow(clippy::new_without_default, reason = "chips are made with new()")]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod bbc_bus;
mod sheila;
mod bbc_micro;
mod system_via;
mod crtc;
mod video_ula;
mod video_mode7;
mod video_modes_bitmap;
mod video_mode_change_log;
mod video_palette;
mod keyboard;
mod mode7_dump;
mod hostfs;
mod hostfs_channel;
mod hostfs_error;
mod hostfs_osfile;
mod hostfs_oscli;
mod hostfs_osgbpb;
mod sound_sn76489;

#[cfg(test)]
mod tests_unit;
#[cfg(test)]
mod tests_functional;

pub use bbc_bus::BbcBus;
pub use bbc_micro::{BbcMicro, SheilaEntry};
pub use video_mode7::{COLS, ROWS, CELL_W, render_mode7_frame};
pub use video_modes_bitmap::{Band, render_bitmap_frame, bands_from_bus, bands_from_changes};
pub use video_mode_change_log::DisplayChange;
pub use keyboard::{ Keyboard, bbc_key_for_char };
pub use mode7_dump::mode7_dump;
pub use sound_sn76489::Sn76489;
pub use hostfs_channel::{ChannelTable, OpenChannel, OpenMode};
