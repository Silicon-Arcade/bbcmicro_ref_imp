// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! HostFS channels: the table of files a BBC program has open.
//!
//! `ChannelTable` keys each open file by the channel number BASIC uses,
//! allocates numbers (never 0, never one in use), looks channels up and
//! removes them. `OpenChannel` is one open file: the host file handle, the
//! file pointer (`PTR#`) and the mode it was opened in. The table is the
//! only way to create a channel, so every channel that exists is in it.
//!
//! Introduced in Build 10 — HostFS Channels.

use std::io;
use std::fs::{OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write}; // Trait methods not inherent to File
use std::path::PathBuf;

/// The open files, keyed by channel number.
pub struct ChannelTable {
    channels: std::collections::HashMap<u8, OpenChannel>,
    next_id:  u8,    // monotonic; wraps when needed
}

/// One open file: its host handle, its pointer and its mode.
pub struct OpenChannel {
    file:      std::fs::File,
    pos:       u64,         // current PTR#
    open_for:  OpenMode,    // input / output / update
}

/// How a file was opened: by `OPENIN`, `OPENOUT` or `OPENUP`.
#[derive(Copy, Clone)]
pub enum OpenMode {
    /// `OPENIN`: read only; the file must exist.
    Input,
    /// `OPENOUT`: write; the file is created, or emptied if it exists.
    Output,
    /// `OPENUP`: read and write; the file must exist.
    Update,
}

impl ChannelTable {

    /// An empty table.
    pub fn new() -> Self {
        Self { channels: std::collections::HashMap::new(), next_id: 0 }
    }

    /// Open `path` in `mode` and return its new channel number, or 0 if
    /// all 255 numbers are in use.
    ///
    /// # Errors
    ///
    /// Returns the host's error if the file cannot be opened in that mode.
    pub fn open(&mut self, path: PathBuf, mode: OpenMode) -> io::Result<u8> {
        let file = match mode {
            OpenMode::Input  => OpenOptions::new().read(true).open(&path)?,
            OpenMode::Output => OpenOptions::new()
                                    .write(true).create(true).truncate(true)
                                    .open(&path)?,
            OpenMode::Update => OpenOptions::new()
                                    .read(true).write(true).open(&path)?,
        };
        let id = self.alloc_id();
        self.channels.insert(id, OpenChannel { file, pos: 0, open_for: mode });
        Ok(id)
    }

    /// Drop one channel. Rust's `Drop` on `File` closes the OS handle.
    pub fn close(&mut self, id: u8) {
        self.channels.remove(&id);
    }

    /// Drop everything — OSFIND `A=0 Y=0` convention.
    pub fn close_all(&mut self) {
        self.channels.clear();
    }

    /// True if no channel is open.
    pub fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }

    fn alloc_id(&mut self) -> u8 {
        for _ in 0..=255u16 {
            self.next_id = self.next_id.wrapping_add(1);
            if self.next_id == 0 { self.next_id = 1; }
            if !self.channels.contains_key(&self.next_id) {
                return self.next_id;
            }
        }
        // All 255 numbers in use: return 0. OSFIND hands it back in A,
        // which a BBC program reads as a failed open.
        0
    }

    /// The open channel numbered `id`, if there is one.
    pub fn get(&mut self, id: u8) -> Option<&mut OpenChannel> {
        self.channels.get_mut(&id)
    }

}

impl OpenChannel {
    /// Read the byte at the pointer and move the pointer on: `Ok(None)`
    /// at the end of the file.
    ///
    /// # Errors
    ///
    /// Returns the host's error if the seek or the read fails.
    pub fn read_byte(&mut self) -> io::Result<Option<u8>> {
        self.file.seek(SeekFrom::Start(self.pos))?;
        let mut buf = [0u8; 1];
        match self.file.read(&mut buf)? {
            0 => Ok(None),                      // EOF
            _ => { self.pos += 1; Ok(Some(buf[0])) }
        }
    }

    /// Write `b` at the pointer and move the pointer on.
    ///
    /// # Errors
    ///
    /// Returns the host's error if the seek or the write fails; the
    /// pointer does not move.
    pub fn write_byte(&mut self, b: u8) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(self.pos))?;
        // write_all, not write: write may write fewer bytes than asked, even
        // none, without returning an error, and pos would then move past a
        // byte that was never written. write_all keeps writing until every
        // byte is written, or returns the error.
        self.file.write_all(&[b])?;
        self.pos += 1;
        Ok(())
    }

    /// The pointer, `PTR#`.
    pub fn get_pos(&self) -> u64 {
        self.pos
    }

    /// Move the pointer, as `PTR#C=` does.
    pub fn set_pos(&mut self, p: u64) {
        self.pos = p;
    }

    /// File extent from `metadata()`.
    ///
    /// # Errors
    ///
    /// Returns the host's error if the file's metadata cannot be read.
    // Clippy warns when a type has a public len() but no is_empty(), as
    // Vec and String have. This len() is the open file's size in bytes
    // (BASIC's EXT#), and nothing checks whether a file is empty, so the
    // allow turns that warning off for this function only
    #[allow(clippy::len_without_is_empty, reason = "a file's size, not a collection's")]
    pub fn len(&self) -> io::Result<u64> {
        self.file.metadata().map(|m| m.len())
    }

    /// True if the pointer is at or past the end of the file.
    ///
    /// # Errors
    ///
    /// Returns the host's error if the file's length cannot be read.
    pub fn is_eof(&mut self) -> io::Result<bool> {
        Ok(self.pos >= self.len()?)
    }

    /// The mode the channel was opened in.
    pub fn mode(&self) -> OpenMode {
        self.open_for
    }

}
