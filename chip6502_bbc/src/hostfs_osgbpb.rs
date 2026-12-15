// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! OSGBPB: the filing system's block-transfer and catalog call.
//!
//! The trap at `$FFD1` reads a 13-byte control block at `X`:`Y` and
//! dispatches on `A`. Operation `$08` writes the folder's names into the
//! program's buffer as length-prefixed records, from the same
//! `catalog_names` that `*CAT` prints. Every other operation is a safe
//! stub: it sets carry, so a program that checks it knows nothing was done.
//!
//! Introduced in Build 11 — HostFS Star Commands and Errors, Stage 5.

use chip6502_core::{Chip6502, Bus, StatusFlag};
use crate::hostfs::{DispatchResult, HostFs, catalog_names, name_in_dir, read_u32_zp, write_u32_zp};
use crate::hostfs::{signal_error, signal_hostfs_error};
use crate::hostfs_channel::ChannelTable;
use crate::hostfs_error::HostFsError;

use std::path::*;

impl HostFs {

    /// Dispatch on the sub-action: `$01`–`$04` move blocks between memory
    /// and a channel, `$05`–`$07` answer questions about the filing
    /// system, and `$08` lists the current directory. Any other value
    /// takes the safe-stub arm (carry set).
    pub fn handle_osgbpb(&mut self, bus: &mut impl Bus, cpu: &mut Chip6502)
        -> DispatchResult
    {
        let action  = cpu.registers().a;
        let cb_addr = u16::from_le_bytes([cpu.registers().x, cpu.registers().y]);

        match action {
            0x01 | 0x02 =>
                return do_gbpb_write(bus, cpu, &mut self.channels, cb_addr, action),
            0x03 | 0x04 =>
                return do_gbpb_read(bus, cpu, &mut self.channels, cb_addr, action),
            0x05 => do_gbpb_read_title(bus, cpu, cb_addr),
            0x06 => do_gbpb_read_device_and_dir(bus, cpu, cb_addr, self.dir),
            0x07 => do_gbpb_read_device_and_dir(bus, cpu, cb_addr, self.lib),
            0x08 => do_gbpb_dir_listing(bus, cpu, cb_addr, &self.root, self.dir),
            _    => cpu.set_flag(StatusFlag::Carry, true),    // safe stub
        }
        DispatchResult::Handled
    }
}

/// OSGBPB's 13-byte control block: the channel, then the buffer address,
/// the count and the file pointer, each 32 bits little-endian.
struct GbpbCb {
    channel:      u8,
    buffer_addr:  u32,
    count:        u32,
    file_ptr:     u32,
}

fn read_gbpb_cb(bus: &mut impl Bus, addr: u16) -> GbpbCb {
    GbpbCb {
        channel:     bus.memory_read(addr),
        buffer_addr: read_u32_zp(bus, addr.wrapping_add(1)),
        count:       read_u32_zp(bus, addr.wrapping_add(5)),
        file_ptr:    read_u32_zp(bus, addr.wrapping_add(9)),
    }
}

fn write_gbpb_cb_count(bus: &mut impl Bus, addr: u16, count: u32) {
    write_u32_zp(bus, addr.wrapping_add(5), count);
}

fn write_gbpb_cb(bus: &mut impl Bus, addr: u16, cb: &GbpbCb) {
    bus.memory_write(addr, cb.channel);
    write_u32_zp(bus, addr.wrapping_add(1), cb.buffer_addr);
    write_u32_zp(bus, addr.wrapping_add(5), cb.count);
    write_u32_zp(bus, addr.wrapping_add(9), cb.file_ptr);
}

/// `$03` and `$04`: read up to `count` bytes from a channel into memory,
/// from the control block's pointer (`$03`) or the channel's own (`$04`).
fn do_gbpb_read(bus: &mut impl Bus, cpu: &mut Chip6502,
                chans: &mut ChannelTable, cb_addr: u16, action: u8)
    -> DispatchResult
{
    let mut cb = read_gbpb_cb(bus, cb_addr);

    let Some(c) = chans.get(cb.channel) else {
        signal_error(bus, cpu, 0xDE, "Channel");
        return DispatchResult::Redirected;
    };

    // $03 starts at the control block's pointer; $04 at the channel's own.
    if action == 0x03 {
        c.set_pos(u64::from(cb.file_ptr));
    }

    let mut transferred = 0u32;
    let mut hit_eof     = false;
    while transferred < cb.count {
        match c.read_byte() {
            Ok(Some(b)) => {
                // as u16 keeps the low 16 bits
                let addr = cb.buffer_addr.wrapping_add(transferred) as u16;
                bus.memory_write(addr, b);
                transferred += 1;
            }
            Ok(None) => { hit_eof = true; break; }
            Err(e) => {
                signal_hostfs_error(bus, cpu, &HostFsError::Io(e));
                return DispatchResult::Redirected;
            }
        }
    }

    // Report what happened through the control block.
    cb.buffer_addr = cb.buffer_addr.wrapping_add(transferred);
    cb.count       = cb.count.saturating_sub(transferred);
    cb.file_ptr    = c.get_pos() as u32;
    write_gbpb_cb(bus, cb_addr, &cb);

    cpu.set_flag(StatusFlag::Carry, hit_eof);
    DispatchResult::Handled
}

/// One length byte, then the bytes of `s`. Returns the address after them.
fn write_length_prefixed(bus: &mut impl Bus, addr: u16, s: &[u8]) -> u16 {
    bus.memory_write(addr, s.len() as u8);         // every caller passes a short string
    for (i, &b) in s.iter().enumerate() {
        bus.memory_write(addr.wrapping_add(1 + i as u16), b);
    }
    addr.wrapping_add(1 + s.len() as u16)
}

/// `$05`: the disk's title, `HostFS`, then the boot option, 0.
fn do_gbpb_read_title(bus: &mut impl Bus, cpu: &mut Chip6502, cb_addr: u16) {
    let cb = read_gbpb_cb(bus, cb_addr);
    // as u16 keeps the low 16 bits
    let after = write_length_prefixed(bus, cb.buffer_addr as u16, b"HostFS");
    bus.memory_write(after, 0);                    // boot option 0: HostFS has none
    cpu.set_flag(StatusFlag::Carry, false);
}

/// `$06` and `$07`: the device (drive 0), then a one-character directory name.
fn do_gbpb_read_device_and_dir(bus: &mut impl Bus, cpu: &mut Chip6502, cb_addr: u16,
    dir: char) {
    let cb = read_gbpb_cb(bus, cb_addr);
    // as u16 keeps the low 16 bits
    let after = write_length_prefixed(bus, cb.buffer_addr as u16, b"0");
    // DFS directory names are one ASCII character (Build 12).
    write_length_prefixed(bus, after, &[dir as u8]);
    cpu.set_flag(StatusFlag::Carry, false);
}

/// `$01` and `$02`: write `count` bytes from memory to a channel, at the
/// control block's pointer (`$01`) or the channel's own (`$02`).
fn do_gbpb_write(bus: &mut impl Bus, cpu: &mut Chip6502,
                 chans: &mut ChannelTable, cb_addr: u16, action: u8)
    -> DispatchResult
{
    let mut cb = read_gbpb_cb(bus, cb_addr);

    let Some(c) = chans.get(cb.channel) else {
        signal_error(bus, cpu, 0xDE, "Channel");
        return DispatchResult::Redirected;
    };

    // $01 starts at the control block's pointer; $02 at the channel's own.
    if action == 0x01 {
        c.set_pos(u64::from(cb.file_ptr));
    }

    let mut transferred = 0u32;
    while transferred < cb.count {
        // as u16 keeps the low 16 bits
        let addr = cb.buffer_addr.wrapping_add(transferred) as u16;
        if let Err(e) = c.write_byte(bus.memory_read(addr)) {
            signal_hostfs_error(bus, cpu, &HostFsError::Io(e));
            return DispatchResult::Redirected;
        }
        transferred += 1;
    }

    cb.buffer_addr = cb.buffer_addr.wrapping_add(transferred);
    cb.count       = 0;                         // every byte was written
    cb.file_ptr    = c.get_pos() as u32;
    write_gbpb_cb(bus, cb_addr, &cb);

    cpu.set_flag(StatusFlag::Carry, false);
    DispatchResult::Handled
}

fn do_gbpb_dir_listing(bus: &mut impl Bus, cpu: &mut Chip6502,
                        cb_addr: u16, root: &Path, dir: char)
{
    let cb = read_gbpb_cb(bus, cb_addr);

    let Ok(names) = catalog_names(root) else {
        cpu.set_flag(StatusFlag::Carry, true);
        return;
    };

    let mut buf_addr = cb.buffer_addr as u16;
    let mut written  = 0u32;

    let here = names.iter().filter_map(|n| name_in_dir(n, dir));
    for name in here.take(cb.count as usize) {
        // Bytes, not a str slice: byte 12 of a host name can fall inside
        // a multi-byte character, where slicing a str panics.
        let truncated = &name.as_bytes()[..name.len().min(12)];

        bus.memory_write(buf_addr, truncated.len() as u8);
        buf_addr = buf_addr.wrapping_add(1);
        for &b in truncated {
            bus.memory_write(buf_addr, b);
            buf_addr = buf_addr.wrapping_add(1);
        }
        written += 1;
    }

    // CB.count on exit = names still to fetch (0 = we got them all).
    write_gbpb_cb_count(bus, cb_addr, cb.count.saturating_sub(written));

    // Carry set means "no more entries to return"; this is a normal
    // end-of-listing signal, not a failure.
    cpu.set_flag(StatusFlag::Carry, written == 0);
}
