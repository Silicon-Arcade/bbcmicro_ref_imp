// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! OSCLI: the `*` commands HostFS carries out itself.
//!
//! The trap at `$FFF7` sees every `*` command before the OS's interpreter.
//! The handler rewrites abbreviations and verbs glued to their arguments,
//! splits the line into words and matches them; each command it carries
//! out returns to the caller or signals a BBC error, and every other
//! command passes through to the OS untouched.
//!
//! Introduced in Build 11 — HostFS Star Commands and Errors.

use chip6502_core::{Chip6502, Bus};
use crate::hostfs_error::HostFsError;
use crate::hostfs::{DispatchResult, HostFs, canonical_bbc_name, catalog_names, inf_path,
                    is_dir_char, name_in_dir, normalise_to_host_path, read_cr_string,
                    read_inf_load_exec, signal_hostfs_error, write_inf};
use std::path::*;

/// Rewrite a `*` command line so `split_whitespace` finds the verb and
/// its arguments: expand an abbreviation (`R.` for `RUN`) and put a
/// space after a verb glued to its argument (`RUN"FOO"`). Only HostFS's
/// own match receives the result; a command passed on to the OS still
/// reaches it as typed, because the OS reads it from memory.
pub(crate) fn normalise_star_command(cmd: &str) -> String {
    // */ is short for *RUN. SHIFT+BREAK makes the OS issue */!BOOT, and
    // !BOOT is usually text for *EXEC, which must not run as machine code,
    // so that one is left for the OS.
    if let Some(rest) = cmd.strip_prefix('/') {
        let name = rest.trim();
        if !name.eq_ignore_ascii_case("!BOOT") {
            return format!("RUN {name}");
        }
    }
    let bytes = cmd.as_bytes();
    let mut idx = 0;
    while idx < bytes.len() && bytes[idx].is_ascii_alphabetic() {
        idx += 1;
    }
    let verb = &cmd[..idx];

    // First match wins, in this order: `R.` → RUN not RENAME, `RE.` →
    // RENAME. LOAD and SAVE have no arm (the OS handles them) but stay
    // in the list, so that `L.` and `S.` are never taken for LIB or
    // another verb HostFS handles.
    const KNOWN_VERBS: &[&str] = &[
        "RUN", "LOAD", "SAVE", "CAT", "DELETE", "INFO", "RENAME", "MOUNT", "DIR", "LIB"
    ];

    let (verb_out, rest) = if idx < bytes.len() && bytes[idx] == b'.' {
        let upper = verb.to_ascii_uppercase();
        let expanded = if upper.is_empty() {
            // `*.` is MOS shorthand for `*CAT`. Handled explicitly because
            // an empty prefix would otherwise match every verb.
            Some("CAT")
        } else {
            KNOWN_VERBS.iter()
                .find(|full| full.starts_with(&upper))
                .copied()
        };
        match expanded {
            Some(full) => (full.to_string(), &cmd[idx + 1..]),   // consume '.'
            None       => (verb.to_string(), &cmd[idx..]),        // leave '.'
        }
    } else {
        (verb.to_string(), &cmd[idx..])
    };

    if rest.is_empty() || rest.starts_with(char::is_whitespace) {
        format!("{}{}", verb_out, rest)
    } else {
        format!("{} {}", verb_out, rest)
    }
}

impl HostFs {
    /// Dispatch a `*` command. Routes on the first uppercased token.
    pub fn handle_oscli(&mut self, bus: &mut impl Bus, cpu: &mut Chip6502)
        -> DispatchResult
    {
        // X:Y points at the command string (CR-terminated)
        let cmd_addr = u16::from_le_bytes([cpu.registers().x, cpu.registers().y]);
        let cmd_raw = read_cr_string(bus, cmd_addr);
        let cmd = cmd_raw.trim_start_matches('*').trim_start();
        let cmd = normalise_star_command(cmd);
        let upper = cmd.to_uppercase();
        let parts: Vec<&str> = upper.split_whitespace().collect();

        match parts.as_slice() {
            // Print-capable — forward the DispatchResult (Handled if
            // staging path, Redirected if using OSWRCH trampoline).
            ["CAT"]                     => do_cat_inline(bus, cpu, &self.root, self.dir),
            ["INFO", name]              =>
                do_info_inline(bus, cpu, &self.root, strip_quotes(name), self.dir),

            ["DELETE", name]            => {
                if let Err(e) = do_delete(&self.root, strip_quotes(name), self.dir) {
                    signal_hostfs_error(bus, cpu, &e);
                    return DispatchResult::Redirected;
                }
                DispatchResult::Handled
            }
            ["RENAME", from, to] => {
                if let Err(e) =
                    do_rename(&self.root, strip_quotes(from), strip_quotes(to), self.dir)
                {
                    signal_hostfs_error(bus, cpu, &e);
                    return DispatchResult::Redirected;
                }
                DispatchResult::Handled
            }
            ["RUN", name] => do_star_run(bus, cpu, &self.root, strip_quotes(name), self.dir),

            ["MOUNT"]       => do_mount_list(bus, cpu, &self.base),
            ["MOUNT", name] => {
                if let Err(e) = self.mount(strip_quotes(name)) {
                    signal_hostfs_error(bus, cpu, &e);
                    return DispatchResult::Redirected;
                }
                DispatchResult::Handled
            }

            // *DIR and *LIB set the directories that a name without one
            // is looked for in; on its own, each goes back to `$`.
            ["DIR"] => { self.dir = '$'; DispatchResult::Handled }
            ["LIB"] => { self.lib = '$'; DispatchResult::Handled }
            ["DIR", spec] | ["LIB", spec] => {
                let Some(d) = parse_dir_spec(strip_quotes(spec)) else {
                    signal_hostfs_error(bus, cpu,
                                        &HostFsError::BadFilename(spec.to_string()));
                    return DispatchResult::Redirected;
                };
                if parts[0] == "DIR" { self.dir = d } else { self.lib = d }
                DispatchResult::Handled
            }

            // Everything else — *LOAD, *SAVE, *FX, *KEY — falls
            // through to MOS untouched.
            _ => {
                tracing::debug!(
                    target: "bbc::os::fs",
                    "OSCLI passthrough: {:?} (pc=${:04X})",
                    cmd,
                    cpu.registers().pc
                );

                DispatchResult::PassThrough
            }
        }
    }

    /// FSCV with A = 3: a `*` command that neither HostFS nor the OS
    /// handled, with X:Y pointing at its text (without the `*`). A
    /// disk filing system treats the command as the name of a program:
    /// it looks for a file of that name in the current directory, then
    /// in the library, and runs the first it finds. That is how
    /// `*ELITE` starts Elite-A from its `!BOOT`. If neither
    /// directory has the file, the call passes on, and the cassette
    /// filing system's own routine reports `Bad command`.
    pub fn handle_fscv_command(&mut self, bus: &mut impl Bus, cpu: &mut Chip6502)
        -> DispatchResult
    {
        let addr = u16::from_le_bytes([cpu.registers().x, cpu.registers().y]);
        let line = read_cr_string(bus, addr);
        let Some(verb) = line.split_whitespace().next() else {
            return DispatchResult::PassThrough;
        };

        for dir in [self.dir, self.lib] {
            if let Ok(path) = normalise_to_host_path(&self.root, verb, dir) {
                if path.is_file() {
                    return run_file(bus, cpu, &path);
                }
            }
        }
        DispatchResult::PassThrough
    }
}

/// `*MOUNT` (no argument) — list the mountable folders in the hostfs
/// base directory, one per line, via the OSWRCH trampoline. Only
/// directories are shown: files at the base aren't mount targets.
fn do_mount_list(bus: &mut impl Bus, cpu: &mut Chip6502, base: &Path)
    -> DispatchResult
{
    let mut out = String::from("HostFS\r\n");
    match std::fs::read_dir(base) {
        Ok(entries) => {
            for entry in entries.filter_map(|e| e.ok()) {
                let host_name = entry.file_name().to_string_lossy().into_owned();

                if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    out.push_str(&host_name.to_ascii_uppercase());
                    out.push_str("\r\n");
                }
            }
        }
        Err(_) => out.push_str("Disk fault\r\n"),
    }

    print_via_oswrch(bus, cpu, &out);
    DispatchResult::Redirected
}

/// The directory a `*DIR` or `*LIB` argument names: `S`, `$` or
/// `:0.S`. HostFS has one drive, so a drive number other than 0 is
/// rejected, as is anything that is not a single directory character.
fn parse_dir_spec(spec: &str) -> Option<char> {
    let spec = spec.strip_prefix(":0.").unwrap_or(spec);
    let mut chars = spec.chars();
    match (chars.next(), chars.next()) {
        (Some(d), None) if is_dir_char(d) => Some(d.to_ascii_uppercase()),
        _ => None,
    }
}

/// Strip DFS-style surrounding quotes from a filename argument.
fn strip_quotes(s: &str) -> &str {
    s.trim_matches('"')
}

/// Trampoline layout — put this 14-byte routine at $0A00, and its
/// null-terminated string argument at $0900. The routine walks the
/// string via absolute-Y-indexed LDA, calls JSR OSWRCH for each
/// non-null byte, and RTSes when it hits the terminator.
const TRAMPOLINE_ADDR: u16 = 0x0A00;
const STRING_ADDR:     u16 = 0x0900;
const TRAMPOLINE_CODE: &[u8] = &[
    0xA0, 0x00,             // LDY #0
    0xB9, 0x00, 0x09,       // LDA $0900,Y
    0xF0, 0x06,             // BEQ +6      (branch to RTS at $0A0D)
    0x20, 0xEE, 0xFF,       // JSR $FFEE   (OSWRCH — real one runs)
    0xC8,                   // INY
    0xD0, 0xF5,             // BNE -11     (back to LDA)
    0x60,                   // RTS
];

/// **Caller must return `DispatchResult::Redirected`** so the
/// dispatcher doesn't synthesize an RTS on top of the trampoline —
/// the trampoline's own RTS unwinds back to whoever called OSCLI.
pub(crate) fn print_via_oswrch(bus: &mut impl Bus, cpu: &mut Chip6502, s: &str) {
    let text = fit_trampoline(s.as_bytes());

    // 1. Copy string to $0900 (null-terminated)
    for (i, &b) in text.iter().enumerate() {
        bus.memory_write(STRING_ADDR + i as u16, b);
    }
    bus.memory_write(STRING_ADDR + text.len() as u16, 0);

    // 2. Copy trampoline machine code to $0A00
    for (i, &b) in TRAMPOLINE_CODE.iter().enumerate() {
        bus.memory_write(TRAMPOLINE_ADDR + i as u16, b);
    }

    // 3. Redirect PC to trampoline. The dispatcher must NOT
    //    synthesize RTS on top of this — see "Trapping OSCLI".
    cpu.set_pc(TRAMPOLINE_ADDR);
}

/// The part of `text` that fits the trampoline's page with its
/// terminator. Longer text is cut after the last whole line that fits:
/// the size of a host folder must not stop the emulator.
fn fit_trampoline(text: &[u8]) -> &[u8] {
    const MAX_TEXT: usize = 254;
    if text.len() <= MAX_TEXT {
        return text;
    }
    let end = text[..MAX_TEXT].iter()
        .rposition(|&b| b == b'\n')
        .map_or(MAX_TEXT, |i| i + 1);
    tracing::warn!(
        target: "bbc::os::fs",
        "output cut from {} to {end} characters to fit the trampoline", text.len(),
    );
    &text[..end]
}

/// `*CAT` — print the folder's catalog, one BBC name per line, under a
/// `HostFS` heading, via the OSWRCH trampoline. The names come from
/// `catalog_names`, which OSGBPB `$08` uses too, so the two never
/// disagree about which files exist. Files in the current directory
/// come first, by name alone; the rest follow with their directory
/// (`S.T`).
fn do_cat_inline(bus: &mut impl Bus, cpu: &mut Chip6502, root: &Path, dir: char)
    -> DispatchResult
{
    let mut out = String::from("HostFS\r\n");
    match catalog_names(root) {
        Ok(names) => {
            let (here, elsewhere): (Vec<&String>, Vec<&String>) =
                names.iter().partition(|n| name_in_dir(n, dir).is_some());
            for name in here {
                out.push_str(name_in_dir(name, dir).unwrap_or(name));
                out.push_str("\r\n");
            }
            for name in elsewhere {
                out.push_str(name);
                out.push_str("\r\n");
            }
        }
        Err(_) => out.push_str("Disk fault\r\n"),
    }

    print_via_oswrch(bus, cpu, &out);
    DispatchResult::Redirected
}

/// Format one `*INFO` line, or return the error, which the caller signals
/// (e.g. "Bad name", "File not found").
fn build_info_line(root: &Path, bbc_name: &str, dir: char)
    -> Result<String, HostFsError> {
    let path = normalise_to_host_path(root, bbc_name, dir)?;   // a HostFsError as is
    let meta = std::fs::metadata(&path)?;                 // io::Error → HostFsError::Io
    let (load, exec) = read_inf_load_exec(&inf_path(&path))
                          .unwrap_or((0, 0));
    Ok(format!("{:<8} {:08X} {:08X}  {:08X}\r\n",
        bbc_name.to_uppercase(),
        load, exec, meta.len()))
}

/// `*INFO` — print one file's name, addresses and length, or signal the error.
fn do_info_inline(bus: &mut impl Bus, cpu: &mut Chip6502,
                   root: &Path, bbc_name: &str, dir: char)
    -> DispatchResult
{
    let out = match build_info_line(root, bbc_name, dir) {
        Ok(line) => line,
        Err(e) => {
            signal_hostfs_error(bus, cpu, &e);
            return DispatchResult::Redirected;
        }
    };

    print_via_oswrch(bus, cpu, &out);
    DispatchResult::Redirected
}

/// `*DELETE` — remove a file and its `.inf` sidecar.
fn do_delete(root: &Path, bbc_name: &str, dir: char)
    -> Result<(), HostFsError>{
    let path    = normalise_to_host_path(root, bbc_name, dir)?;
    std::fs::remove_file(&path)?;
    let _ = std::fs::remove_file(inf_path(&path));   // may not exist
    Ok(())
}

/// `*RENAME` — rename a file and its `.inf` sidecar together, so
/// the metadata follows the data. The sidecar is rewritten, not just
/// renamed: its first field is the name the lookup matches, so a
/// sidecar that kept the old name would still be found under it. A file
/// with no readable `.inf` gets none, so it keeps falling back to
/// the default load and execution addresses.
fn do_rename(root: &Path, from: &str, to: &str, dir: char)
    -> Result<(), HostFsError> {
    let src: PathBuf = normalise_to_host_path(root, from, dir)?;
    let dst: PathBuf = normalise_to_host_path(root, to, dir)?;
    if dst.exists() {
        // DFS rejects a name already in use, with "Exists" (DFS User
        // Guide, p. 55); std::fs::rename would replace the file instead.
        return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists).into());
    }
    let addresses = read_inf_load_exec(&inf_path(&src));
    std::fs::rename(&src, &dst)?;
    let _ = std::fs::remove_file(inf_path(&src));   // may not exist
    if let Some((load, exec)) = addresses {
        write_inf(&inf_path(&dst), &canonical_bbc_name(to, dir), load, exec)?;
    }
    Ok(())
}

/// `*RUN` — load a file at its .inf's stored load address, then set PC
/// to the .inf's exec address. Signals a BBC error for a bad name or a
/// missing file.
fn do_star_run(bus: &mut impl Bus, cpu: &mut Chip6502,
               root: &Path, bbc_name: &str, dir: char) -> DispatchResult
{
    match normalise_to_host_path(root, bbc_name, dir) {
        Ok(path) => run_file(bus, cpu, &path),
        Err(e)   => { signal_hostfs_error(bus, cpu, &e);
                      DispatchResult::Redirected }
    }
}

/// Load a host file at its `.inf`'s load address and jump to its
/// execution address: the shared end of `*RUN` and of a program run
/// by name (`handle_fscv_command`).
fn run_file(bus: &mut impl Bus, cpu: &mut Chip6502, path: &Path) -> DispatchResult
{
    let bytes = match std::fs::read(path) {
        Ok(b)  => b,
        Err(e) => { signal_hostfs_error(bus, cpu, &HostFsError::Io(e));
                    return DispatchResult::Redirected; }
    };

    let (load, exec) = read_inf_load_exec(&inf_path(path))
                          .unwrap_or((0x1900, 0x1900));
    let load = load as u16;
    let exec = exec as u16;

    for (i, &b) in bytes.iter().enumerate() {
        bus.memory_write(load.wrapping_add(i as u16), b);
    }

    // Jump to exec — machine code runs starting there.
    cpu.set_pc(exec);
    DispatchResult::Redirected   // we moved PC; dispatcher must NOT synth RTS
}
