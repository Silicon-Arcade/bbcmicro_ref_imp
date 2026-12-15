// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! HostFS, the host filing system: BBC files kept as files in a host folder.
//!
//! `HostFs` holds the filing system's state, the folder its files live in,
//! and each OS call it traps is a method on it, in a file of its own.
//! Stateless helpers, such as the filename reader and the guard that turns
//! a BBC filename into a safe host path, are free functions here. Nothing
//! in it refers to `BbcMicro`, so tests can drive it with a mock bus.
//!
//! Introduced in Build 9 — HostFS MVP (LOAD and SAVE).

// hostfs.rs
use chip6502_core::{Chip6502, Bus, StatusFlag};
use crate::hostfs_error::HostFsError;
use std::path::*;

use crate::hostfs_channel::{ChannelTable, OpenMode};

/// The host filing system's state: the library folder whose sub-folders
/// are the disks, the mounted disk BBC files live in, the files BASIC has
/// open, and the current and library DFS directories.
pub struct HostFs {
    pub(crate) base: PathBuf,           // .../hostfs — mount names resolve against this
    pub(crate) root: PathBuf,           // the mounted folder: base or a subfolder
    pub(crate) channels: ChannelTable,
    pub(crate) dir: char,               // current DFS directory, set by *DIR
    pub(crate) lib: char,               // library directory, set by *LIB
}

impl HostFs {
    /// A filing system that serves the files in `base`, with no disk
    /// mounted, none open, and `$` as both the current and the library
    /// directory.
    pub fn new(base: PathBuf) -> Self {
        let root = base.clone();
        Self { base, root, channels: ChannelTable::new(), dir: '$', lib: '$' }
    }

    /// Make the folder `name` in the library the current disk: close every
    /// open file and put the current and library directories back to `$`.
    /// The name matches a folder exactly, or else ignoring case.
    ///
    /// # Errors
    ///
    /// Returns `HostFsError::InvalidMount` for a name with `..` or a path
    /// separator, or one that names no folder in the library, and
    /// `HostFsError::Io` if the library itself cannot be read.
    pub fn mount(&mut self, name: &str) -> Result<(), HostFsError> {

        // Security: the name is user input that becomes a path. Reject
        // traversal BEFORE building any path — "*MOUNT .." names a real
        // directory and would pass the is_dir check below.
        if name.contains("..") || name.contains('/') || name.contains('\\') {
            return Err(HostFsError::InvalidMount(name.to_string()));
        }

        let exact = self.base.join(name);
        let new_root = if exact.is_dir() {
            exact
        } else {
            let mut candidates: Vec<std::ffi::OsString> = std::fs::read_dir(&self.base)?
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.file_name())
                .filter(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
                .collect();
            candidates.sort();
            match candidates.into_iter().next() {
                Some(found) => self.base.join(found),
                None => return Err(HostFsError::InvalidMount(name.to_string())),
            }
        };

        self.channels.close_all();   // can't swap root without this
        self.root = new_root;
        // A different disk starts in the default directories; a *DIR
        // left over from the previous disk would name the wrong files.
        self.dir = '$';
        self.lib = '$';
        Ok(())
    }
}

impl HostFs {
    /// OSFIND ($FFCE): open the file named at X:Y and return its channel
    /// in A (0 if the open failed), or with A = 0 close channel Y
    /// (Y = 0 closes every channel).
    pub fn handle_osfind(&mut self, bus: &mut impl Bus, cpu: &mut Chip6502)
        -> DispatchResult {
        let action = cpu.registers().a;

        if action == 0x00 {
            // CLOSE: Y = channel (0 = all)
            let ch = cpu.registers().y;
            if ch == 0 {
                self.channels.close_all();
                // A real filing system zeroes the MOS's EXEC/SPOOL handle
                // variables when it closes their files — otherwise the next
                // RDCH pulls "keyboard" input from a dead handle and raises
                // "Channel". (OSBYTE 198/199 variables, $0256/$0257.
                // Sabre Wulf's !BOOT does CLOSE#0 mid-EXEC and relies on this.)
                bus.memory_write(0x0256, 0);
                bus.memory_write(0x0257, 0);
            } else {
                self.channels.close(ch);
                if bus.memory_read(0x0256) == ch { bus.memory_write(0x0256, 0); }
                if bus.memory_read(0x0257) == ch { bus.memory_write(0x0257, 0); }
            }
            return DispatchResult::Handled;
        }

        // OPEN: filename pointer in X:Y
        let filename_addr = u16::from_le_bytes(
            [cpu.registers().x, cpu.registers().y]
        );
        let name = read_filename(bus, filename_addr);
        let path = match normalise_to_host_path(&self.root, &name, self.dir) {
            Ok(p) => p,
            Err(e) => {
                signal_hostfs_error(bus, cpu, &e);
                return DispatchResult::Redirected;
            }
        };

        let mode = match action {
            0x40 => OpenMode::Input,
            0x80 => OpenMode::Output,
            0xC0 => OpenMode::Update,
            _    => { cpu.set_a(0); return DispatchResult::Handled; }   // not an open action
        };

        // ChannelTable::open does the rest: the OpenOptions for the
        // mode, the channel number, the insert.
        match self.channels.open(path, mode) {
            Ok(id) => cpu.set_a(id),
            Err(_) => cpu.set_a(0),
        }
        DispatchResult::Handled
    }

    /// OSBGET ($FFD7) — get byte
    /// A on entry doesn't matter. Y = channel.
    pub fn handle_osbget(&mut self, bus: &mut impl Bus, cpu: &mut Chip6502)
        -> DispatchResult {
        let ch = cpu.registers().y;
        let Some(c) = self.channels.get(ch) else {
            signal_error(bus, cpu, 0xDE, "Channel");
            return DispatchResult::Redirected;
        };

        match c.read_byte() {
            Ok(Some(b))   => {
                return_a(cpu, b);
                DispatchResult::Handled
            },
            Ok(None) => {
                return_byte_eof(cpu);
                DispatchResult::Handled
            },
            Err(e) => {
                signal_hostfs_error(bus, cpu, &HostFsError::Io(e));
                DispatchResult::Redirected
            }
        }
    }

    /// OSBPUT ($FFD4) — put byte
    /// A = byte to write. Y = channel.
    pub fn handle_osbput(&mut self, bus: &mut impl Bus, cpu: &mut Chip6502)
        -> DispatchResult {
        let byte = cpu.registers().a;
        let ch = cpu.registers().y;
        let Some(c) = self.channels.get(ch) else {
            signal_error(bus, cpu, 0xDE, "Channel");
            return DispatchResult::Redirected;
        };

        match c.write_byte(byte) {
            Ok(())  => {
                cpu.set_flag(StatusFlag::Carry, false);
                DispatchResult::Handled
            }
            Err(e)  => {
                signal_hostfs_error(bus, cpu, &HostFsError::Io(e));
                DispatchResult::Redirected
            }
        }
    }

    /// OSARGS ($FFDA): read or set a channel's state. A = operation,
    /// Y = channel (0 = the filing system), X = zero-page address of
    /// the four bytes that carry the value.
    pub fn handle_osargs(&mut self, bus: &mut impl Bus, cpu: &mut Chip6502)
        -> DispatchResult {
        let action = cpu.registers().a;
        let ch = cpu.registers().y;
        let zp_addr = cpu.registers().x as u16;

        match (action, ch) {
            // PTR# read
            (0x00, ch) if ch != 0 => {
                if let Some(c) = self.channels.get(ch) {
                    write_u32_zp(bus, zp_addr, c.get_pos() as u32);
                }
            }
            // PTR# write
            (0x01, ch) if ch != 0 => {
                let pos = read_u32_zp(bus, zp_addr);
                if let Some(c) = self.channels.get(ch) {
                    c.set_pos(pos as u64);
                }
            }
            // EXT# (file length)
            (0x02, ch) if ch != 0 => {
                if let Some(c) = self.channels.get(ch) {
                    let len = c.len().unwrap_or(0);
                    write_u32_zp(bus, zp_addr, len as u32);
                }
            }
            // Filing-system identity — HostFS is our own; number is arbitrary
            (0x00, 0) => cpu.set_a(0),

            // The operations HostFS does not handle do nothing. OSARGS has
            // no "not done" convention in carry, and `$01`/0 and `$FF`
            // need no work here.
            _ => {}
        }
        DispatchResult::Handled
    }

    /// Handle the filing system control vector's end-of-file check (FSCV
    /// with A = 1), which is how the OS carries out OSBYTE &7F and so
    /// BASIC's EOF#. On entry X holds the channel; on exit X is zero if
    /// the channel has not reached the end of its file, non-zero if it has.
    /// A channel HostFS does not hold passes through to the OS.
    pub fn handle_fscv_eof(&mut self, cpu: &mut Chip6502) -> DispatchResult {
        let Some(channel) = self.channels.get(cpu.registers().x) else {
            return DispatchResult::PassThrough;
        };
        // A host error reading the file's length counts as the end of the
        // file: there is nothing more the program can read from it.
        let at_end = channel.is_eof().unwrap_or(true);
        cpu.set_x(if at_end { 0xFF } else { 0x00 });
        DispatchResult::Handled
    }
}

/// Read a 32-bit little-endian value at `addr`. The `_zp` suffix is
/// idiomatic — callers usually pass a zero-page address — but works
/// at any bus address. Used by OSARGS (PTR#, EXT#) and OSGBPB.
pub(crate) fn read_u32_zp(bus: &mut impl Bus, addr: u16) -> u32 {
    u32::from_le_bytes([
        bus.memory_read(addr),
        bus.memory_read(addr.wrapping_add(1)),
        bus.memory_read(addr.wrapping_add(2)),
        bus.memory_read(addr.wrapping_add(3)),
    ])
}

/// Write a 32-bit little-endian value at `addr`. Mirror of `read_u32_zp`.
pub(crate) fn write_u32_zp(bus: &mut impl Bus, addr: u16, v: u32) {
    for (i, b) in v.to_le_bytes().iter().enumerate() {
        bus.memory_write(addr.wrapping_add(i as u16), *b);   // i < 4: fits
    }
}

/// What the trap should do after a handler returns.
#[derive(Debug, Clone, Copy)]
pub enum DispatchResult {
    Handled,      // we did the command in Rust; dispatcher should synthesize RTS
    Redirected,   // PC moved (e.g. to the OSWRCH trampoline); let the CPU step
    PassThrough,  // not ours; PC still at the OS entry point; CPU steps into MOS
}

/// Communicates an error into the emulated machine's state by writing
/// the BBC's native error-block layout (BRK + error number + ASCII
/// message + null terminator) into RAM and jumping PC to it.
pub(crate) fn signal_error(bus: &mut impl Bus, cpu: &mut Chip6502, num: u8, msg: &str) {
    let base = 0x0100u16;
    bus.memory_write(base, 0x00);            // BRK
    bus.memory_write(base + 1, num);         // error number
    for (i, b) in msg.bytes().enumerate() {
        bus.memory_write(base + 2 + i as u16, b);
    }
    bus.memory_write(base + 2 + msg.len() as u16, 0x00);  // terminator
    cpu.set_pc(base);
    // CALLER must NOT also synthesize_rts after this — PC is now
    // the BRK address; the next CPU step will hit BRK and vector.
}

/// Map a HostFsError to a BBC error number + canonical message,
/// then signal it. Callers MUST NOT do anything else after this —
/// PC is at the BRK block, not their normal return path.
pub(crate) fn signal_hostfs_error(bus: &mut impl Bus, cpu: &mut Chip6502,
                                  e: &HostFsError)
{
    let (num, msg): (u8, &str) = match e {
        HostFsError::Io(io_err)
            if io_err.kind() == std::io::ErrorKind::NotFound
            => (0xD6, "File not found"),
        HostFsError::Io(io_err)
            if io_err.kind() == std::io::ErrorKind::AlreadyExists
            => (0xC4, "Exists"),
        HostFsError::BadFilename(_) => (0xCC, "Bad name"),
        HostFsError::BadOperation(_) => (0xFF, "Bad call"),
        HostFsError::Io(_)          => (0xC7, "Disk fault"),
        HostFsError::InvalidMount(_) => (0xFF, "Invalid mount"),
    };
    signal_error(bus, cpu, num, msg);
}

/// OSBGET success: byte returned in A, carry cleared.
pub(crate) fn return_a(cpu: &mut Chip6502, a: u8) {
    cpu.set_a(a);
    cpu.set_flag(StatusFlag::Carry, false);
}

/// OSBGET EOF / read-failure: A = $FE by convention, carry set.
pub(crate) fn return_byte_eof(cpu: &mut Chip6502) {
    cpu.set_a(0xFE);
    cpu.set_flag(StatusFlag::Carry, true);
}

/// Read load/exec addresses from a `.inf` sidecar.
pub(crate) fn read_inf_load_exec(inf_path: &Path) -> Option<(u32, u32)> {
    let content = std::fs::read_to_string(inf_path).ok()?;
    let mut parts = content.split_whitespace();
    let _name = parts.next()?;                                 // skip bbc-name
    let load  = u32::from_str_radix(parts.next()?, 16).ok()?;
    let exec  = u32::from_str_radix(parts.next()?, 16).ok()?;
    Some((load, exec))
}

/// Sidecar path for a host file: append ".inf" to the whole filename.
pub(crate) fn inf_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(".inf");
    PathBuf::from(s)
}

/// Read the BBC-side name from a file's paired `.inf` sidecar.
///
/// Expected sidecar format (the common `.inf` convention, written by our
/// extractor): `$.NAME 00001900 00008023 [L]`
pub(crate) fn read_bbc_name_from_inf(host_path: &Path) -> Option<String> {
    let inf_path = inf_path(host_path);
    let contents = std::fs::read_to_string(&inf_path).ok()?;
    let first_token = contents.split_ascii_whitespace().next()?;
    Some(canonical_bbc_name(first_token, '$'))
}

/// The files in a HostFS folder as BBC programs list them: one canonical
/// name each (`$.PROG`, `S.T`), from the file's `.inf` sidecar where it
/// has one, otherwise from its host name. Sidecars and folders are left
/// out. `*CAT` and OSGBPB's directory listing both use this, so they
/// never disagree about which files exist.
pub(crate) fn catalog_names(root: &Path) -> std::io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(root)?.filter_map(|e| e.ok()) {
        let host_name = entry.file_name().to_string_lossy().to_ascii_uppercase();
        if host_name.ends_with(".INF") { continue; }                       // a sidecar
        if entry.file_type().is_ok_and(|t| t.is_dir()) { continue; }       // a folder
        names.push(read_bbc_name_from_inf(&entry.path())
            .unwrap_or_else(|| canonical_bbc_name(&host_name, '$')));
    }
    Ok(names)
}

/// The name part of a canonical name, if the file is in directory `dir`:
/// `name_in_dir("S.T", 'S')` is `Some("T")`, and `None` for any other
/// directory.
pub(crate) fn name_in_dir(canonical: &str, dir: char) -> Option<&str> {
    canonical.strip_prefix(dir)?.strip_prefix('.')
}

/// Write a `.inf` sidecar for `bbc_name` at `inf_path`. The name is
/// written in canonical form, so it keeps its directory (`S.T`); a name
/// with none is recorded in `$`.
/// Locked flag is omitted — HostFS has no locking concept for now.
pub(crate) fn write_inf(inf_path: &Path, bbc_name: &str, load: u32, exec: u32)
    -> std::io::Result<()>
{
    let line = format!("{} {:08X} {:08X}",
                       canonical_bbc_name(bbc_name, '$'), load, exec);
    std::fs::write(inf_path, line)
}

/// Walk memory from an address until a CR ($0D) or NUL ($00) and
/// collect the bytes. Caps at 255 chars — OS command lines are short.
pub(crate) fn read_cr_string(bus: &mut impl Bus, addr: u16) -> String {
    let mut s = String::new();
    let mut i = 0u16;
    loop {
        let b = bus.memory_read(addr.wrapping_add(i));
        if b == 0x0D || b == 0x00 { break; }
        if s.len() >= 255 { break; }
        s.push(b as char);
        i = i.wrapping_add(1);
    }
    s
}

/// Read a filename the way a BBC filing system does: up to 16
/// characters, ending at a carriage return, a zero byte or a space. A
/// name in double quotes ends at the closing quote, and the quotes are
/// not part of it: the OS passes `*LOAD"FOO"` and `*EXEC "!BOOT"` to
/// OSFILE and OSFIND with their quotes.
pub(crate) fn read_filename(bus: &mut impl Bus, addr: u16) -> String {
    let quoted = bus.memory_read(addr) == b'"';
    let start = if quoted { addr.wrapping_add(1) } else { addr };
    let mut filename = String::new();
    for i in 0..16 {
        let byte = bus.memory_read(start.wrapping_add(i));
        if byte == 0 || byte == 13 || byte == b' ' || (quoted && byte == b'"') {
            break;
        }
        filename.push(byte as char);
    }
    filename
}

/// Put a DFS filename into one form, `D.NAME` in capitals, so that the
/// different ways of writing a name compare equal:
/// `":0.S.T"` → `"S.T"`, `"s.t"` → `"S.T"`, and `"T"` → `"<dir>.T"`,
/// where `dir` is the directory to assume when the name gives none
/// (the current directory, or `$` for a name read from a `.inf` file).
///
/// A DFS filespec is `[":<drive>."] ["<dir>."] <name>`, and a directory
/// prefix is exactly one character. Names themselves may contain dots
/// (Sabre Wulf ships `$.SABRE.W`), so a dot only marks a directory when
/// it is the second character: `SABRE.W` is a name in `dir`, not file
/// `ABRE.W` in directory `S`.
pub(crate) fn canonical_bbc_name(name: &str, dir: char) -> String {
    let mut n = name.trim();
    if n.len() >= 3 && n.starts_with(':') && n.as_bytes()[2] == b'.' {
        n = &n[3..];                            // drop drive spec ":0."
    }
    if n.len() >= 2 && n.as_bytes()[1] == b'.' {
        n.to_ascii_uppercase()                  // already has a directory
    } else {
        format!("{dir}.{n}").to_ascii_uppercase()
    }
}

/// The host file name for a canonical BBC name: the bare name for a
/// file in `$`, `D.NAME` for any other directory, with the characters
/// Windows forbids replaced by `_`. The `.inf` file keeps the real
/// name, so the lookup still finds `ZALAGA?` in the host file
/// `ZALAGA_`. Two names that differ only in those characters (`A?`
/// and `A_`) share a host file; the second `SAVE` replaces the first.
pub(crate) fn host_file_name(canonical: &str) -> String {
    let plain = canonical.strip_prefix("$.").unwrap_or(canonical);
    plain.chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') { '_' }
                 else { c })
        .collect()
}

/// Characters a DFS name may use here, besides letters and digits. The
/// list leaves out path separators, `:` and spaces, so no name can reach
/// outside `root`.
fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(c, '_' | '-' | '#' | '!' | '.' | '$' | '?' | '@' | '^' | '&')
}

/// A directory is one name character, other than the `.` that separates it.
pub(crate) fn is_dir_char(c: char) -> bool {
    c != '.' && is_name_char(c)
}

/// Turn a BBC filename into the host path that holds it, or reject it.
///
/// # Errors
///
/// Returns `HostFsError::BadFilename` if the directory or name uses a
/// character outside the whitelist, the name is empty, `.` or `..`, or
/// the host name begins with a device name Windows reserves.
pub(crate) fn normalise_to_host_path(root: &Path, bbc_name: &str, dir: char)
    -> Result<PathBuf, HostFsError> {
    let canonical = canonical_bbc_name(bbc_name, dir);
    let bad = || HostFsError::BadFilename(bbc_name.to_string());

    // Security: whitelist the directory and the name. The whitelist
    // forbids path separators ('/', '\') and ':', and the explicit
    // "." / ".." check closes the dot-only traversal names, so a
    // malicious program cannot escape `root`. Reject rather than
    // sanitize — safer, and BBC names are essentially alphanumeric.
    let d = canonical.chars().next().ok_or_else(bad)?;
    let name = canonical.get(2..).unwrap_or("");
    let is_safe = is_dir_char(d)
        && !name.is_empty()
        && name != "." && name != ".."
        && name.chars().all(is_name_char);
    if !is_safe {
        return Err(bad());
    }

    // Windows treats these as device names *regardless of folder* and of
    // any extension, so a BBC file called "CON" or "CON.X" would target a
    // device instead of a file in `root`. Reject them. (Harmless on Unix.)
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL",
        "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
        "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let host = host_file_name(&canonical);
    let stem = host.split('.').next().unwrap_or("");
    if RESERVED.contains(&stem) {
        return Err(bad());
    }

    Ok(resolve_bbc_name(root, &canonical))
}

/// Find the host file for a canonical BBC name. Consults `.inf`
/// sidecars first — the one whose first field, in canonical form,
/// matches wins, and its stem is the host filename. Falls back to
/// `host_file_name` if no `.inf` matches.
pub(crate) fn resolve_bbc_name(root: &Path, canonical: &str) -> PathBuf {
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str())
                   .map(|e| e.eq_ignore_ascii_case("inf")) != Some(true) {
                continue;
            }
            let Ok(contents) = std::fs::read_to_string(&path) else { continue };
            let Some(field) = contents.split_ascii_whitespace().next()
            else { continue };
            if canonical_bbc_name(field, '$') == canonical {
                // Match! The sidecar's stem is the host path.
                return path.with_extension("");
            }
        }
    }

    root.join(host_file_name(canonical))
}
