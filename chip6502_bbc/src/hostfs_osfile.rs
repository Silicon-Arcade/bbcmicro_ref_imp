// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! OSFILE, the whole-file call behind BASIC's `LOAD` and `SAVE`.
//!
//! BASIC passes an action in `A` and the address of an 18-byte control
//! block in `X` and `Y`. The handler reads the control block and the
//! filename it points to, turns the name into a safe path in the host
//! folder, and loads, saves or reads the length of the file. It is the
//! boundary for HostFS errors, which it reports as BBC error messages.
//!
//! Introduced in Build 9 — HostFS MVP (LOAD and SAVE).

use chip6502_core::{Chip6502, Bus};
use crate::hostfs::{HostFs, canonical_bbc_name, normalise_to_host_path, read_filename};
use crate::hostfs::{read_inf_load_exec, write_inf};
use crate::hostfs::{DispatchResult, signal_hostfs_error};
use crate::hostfs_error::HostFsError;

use std::path::*;

/// OSFILE's 18-byte control block, as the *Advanced User Guide* lays it
/// out. Two fields change meaning with the action.
pub(crate) struct OsFileControlBlock {
    filename_addr: u16,
    load_addr:     u32,
    exec_addr:     u32,
    start_or_len:  u32,
    end_or_attr:   u32,
}

impl OsFileControlBlock {
    /// Read the control block at `ctrl_addr`.
    pub(crate) fn read_from_bus(bus: &mut impl Bus, ctrl_addr: u16) -> Self {
        // wrapping_add: a control block near $FFFF wraps, as the 6502's
        // own addressing does, instead of overflowing.
        let mut b = [0u8; 18];
        for (i, byte) in b.iter_mut().enumerate() {
            *byte = bus.memory_read(ctrl_addr.wrapping_add(i as u16));   // i < 18: fits
        }
        Self {
            filename_addr: u16::from_le_bytes([b[0], b[1]]),
            load_addr:     u32::from_le_bytes([b[2], b[3], b[4], b[5]]),
            exec_addr:     u32::from_le_bytes([b[6], b[7], b[8], b[9]]),
            start_or_len:  u32::from_le_bytes([b[10], b[11], b[12], b[13]]),
            end_or_attr:   u32::from_le_bytes([b[14], b[15], b[16], b[17]]),
        }
    }

    /// Write the four address fields back to the control block at
    /// `ctrl_addr`; the filename pointer is left as it was.
    pub(crate) fn write_to_bus(&self, bus: &mut impl Bus, ctrl_addr: u16) {
        let fields = [
            (2,  self.load_addr),      // load_addr → CB offset $02
            (6,  self.exec_addr),      // exec_addr → CB offset $06
            (10, self.start_or_len),   // start_or_len → CB offset $0A
            (14, self.end_or_attr),    // end_or_attr → CB offset $0E
        ];
        for (offset, value) in fields {
            for (i, b) in value.to_le_bytes().iter().enumerate() {
                bus.memory_write(ctrl_addr.wrapping_add(offset + i as u16), *b);
            }
        }
    }
}

/// LOAD ($FF): copy the file into memory at the control block's load
/// address, or at the file's own from its `.inf` sidecar when the control
/// block asks for it, and report its length back in the control block.
fn do_load(
    bus:  &mut impl Bus,
    cb:   &mut OsFileControlBlock,
    path: &Path,
) -> Result<(), HostFsError> {
    let bytes = std::fs::read(path)?;             // io error → HostFsError::Io

    // The low byte of the exec field selects which load address to use:
    // zero means the caller's (BASIC's LOAD passes PAGE), anything else
    // means the file's own, from its .inf if it has one.
    let load_addr = if cb.exec_addr & 0xFF == 0 {
        cb.load_addr
    } else {
        read_inf_load_exec(&crate::hostfs::inf_path(path))
            .map_or(cb.load_addr, |(load, _exec)| load)
    };
    let load_addr = load_addr as u16;

    for (i, &b) in bytes.iter().enumerate() {
        bus.memory_write(load_addr.wrapping_add(i as u16), b);
    }

    cb.start_or_len = bytes.len() as u32;         // report length back in the CB
    Ok(())
}

/// SAVE ($00): copy `start..end` bytes out of BBC RAM, write to the
/// host file, then write the `.inf` sidecar recording the BBC name and
/// the load and exec addresses so a later LOAD can restore them.
fn do_save(
    bus:  &mut impl Bus,
    cb:   &OsFileControlBlock,
    path: &Path,
    bbc_name: &str,
) -> Result<(), HostFsError> {
    // saturating_sub: an end below the start saves an empty file
    // rather than underflowing.
    let length = cb.end_or_attr.saturating_sub(cb.start_or_len) as usize;

    let mut bytes = Vec::with_capacity(length);
    for addr in cb.start_or_len..cb.end_or_attr {
        bytes.push(bus.memory_read(addr as u16));
    }
    std::fs::write(path, bytes)?;

    let inf_path = crate::hostfs::inf_path(path);
    write_inf(&inf_path, bbc_name, cb.load_addr, cb.exec_addr)?;

    Ok(())
}

/// Read information ($05): fill in the file's length, without loading it.
fn do_read_info(
    cb:   &mut OsFileControlBlock,
    path: &Path,
) -> Result<(), HostFsError> {
    cb.start_or_len = std::fs::metadata(path)?.len() as u32;   // length → CB $0A
    Ok(())
}

impl HostFs {
    /// Handle an OSFILE call from the CPU: A is the action, X:Y the
    /// address of the control block.
    pub fn handle_osfile(&self, bus: &mut impl Bus, cpu: &mut Chip6502)
            -> DispatchResult{
        let action = cpu.registers().a;
        let cb_addr = u16::from_le_bytes([
            cpu.registers().x,
            cpu.registers().y,
        ]);
        let mut cb = OsFileControlBlock::read_from_bus(bus, cb_addr);
        let filename = read_filename(bus, cb.filename_addr);

        let path = match normalise_to_host_path(&self.root, &filename, self.dir) {
            Ok(p)  => p,
            Err(e) => {                 // capture the variant
                signal_hostfs_error(bus, cpu, &e);   // BadFilename → $CC "Bad name"
                return DispatchResult::Redirected;
            }
        };

        let result = match action {
            0xFF => do_load(bus, &mut cb, &path),
            0x00 => do_save(bus, &cb, &path, &canonical_bbc_name(&filename, self.dir)),
            0x05 => do_read_info(&mut cb, &path),
            other => Err(HostFsError::BadOperation(other)),
        };

        if let Err(e) = result {
            signal_hostfs_error(bus, cpu, &e);
            return DispatchResult::Redirected;
        }
        cb.write_to_bus(bus, cb_addr);
        DispatchResult::Handled
    }
}
