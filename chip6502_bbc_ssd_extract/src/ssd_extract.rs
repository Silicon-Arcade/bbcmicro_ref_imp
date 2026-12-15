// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! ssd_extract — pull files out of a DFS .ssd / .dsd disk image into a
//! HostFS directory (raw file + .inf sidecar).
//!
//! A separate program, run on the host before the emulator starts: it reads
//! the image's catalog (logical sectors 0 and 1 of each side), and writes
//! each file into the output folder with a `.inf` file recording its BBC
//! name, load and execution addresses. HostFS then serves that folder, and
//! `*MOUNT` switches between such folders. The tool uses only `std`.
//!
//! | Module | Build |
//! |----|----|
//! | `ssd_extract` (this file): catalog parser, side splitter, extractor | Build 13, Stages 1–2 |
//! | `tests_unit`: catalog and host-name tests | Build 13, Stages 1–2 |
//!
//! Run it with `cargo run -p chip6502_bbc_ssd_extract -- <image.ssd|.dsd> <out_dir>`,
//! and its tests with `cargo test -p chip6502_bbc_ssd_extract`.
//!
//! Introduced in Build 13 — Running .ssd and .dsd Disk Images.

use std::fs;
use std::path::Path;

#[cfg(test)]
mod tests_unit;

const SECTOR: usize = 256;
const SECTORS_PER_TRACK: usize = 10;
const TRACK: usize = SECTOR * SECTORS_PER_TRACK; // 2560 bytes

/// One file's catalog entry: its name entry in sector 0 and its info
/// entry in sector 1 (DFS User Guide, pp. 86–87, as Build 13 cites it).
struct CatEntry {
    name: String,        // up to 7 chars, trailing spaces trimmed
    dir: char,           // directory character (usually '$')
    locked: bool,
    load: u32,
    exec: u32,
    length: u32,
    start_sector: u32,
}

/// Parse one DFS side (a linear run of sectors) into its catalogue.
fn parse_catalogue(side: &[u8]) -> Vec<CatEntry> {
    let s0 = &side[0..SECTOR];            // name sector
    let s1 = &side[SECTOR..2 * SECTOR];   // info sector

    // byte $05 of sector 1 = (number of files) × 8. Clamp to the 31 max.
    let count = ((s1[0x05] as usize) >> 3).min(31);

    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let n = 8 + i * 8;   // entry offset within either sector

        // Name: 7 bytes; mask attribute bits, trim trailing spaces.
        let name: String = s0[n..n + 7].iter()
            .map(|&b| (b & 0x7F) as char)
            .collect::<String>()
            .trim_end()
            .to_string();

        let dirbyte = s0[n + 7];
        let dir = (dirbyte & 0x7F) as char;
        let locked = dirbyte & 0x80 != 0;

        let load16 = u16::from_le_bytes([s1[n], s1[n + 1]]) as u32;
        let exec16 = u16::from_le_bytes([s1[n + 2], s1[n + 3]]) as u32;
        let len16 = u16::from_le_bytes([s1[n + 4], s1[n + 5]]) as u32;
        // Packed extra-bits byte: b0-1 start sector, b2-3 load,
        // b4-5 length, b6-7 exec (Acorn DFS catalogue layout).
        let packed = s1[n + 6];
        let start = (((packed & 0x03) as u32) << 8) | s1[n + 7] as u32;

        out.push(CatEntry {
            name,
            dir,
            locked,
            load: extend(load16, (packed >> 2) & 0x03),
            exec: extend(exec16, (packed >> 6) & 0x03),
            length: len16 | ((((packed >> 4) & 0x03) as u32) << 16),
            start_sector: start,
        });
    }
    out
}

/// Extend a 16-bit DFS address with its 2 high bits. Top bits == 0b11 is
/// the "host I/O processor" convention → &FFFFxxxx.
fn extend(low16: u32, hi2: u8) -> u32 {
    match hi2 {
        0b11 => 0xFFFF_0000 | low16,
        h => ((h as u32) << 16) | low16,
    }
}

/// Take a disk image and split it into sides (if required)
fn split_sides(data: &[u8], double: bool) -> Vec<Vec<u8>> {
    if !double {
        return vec![data.to_vec()];
    }
    // A disk can be partially full so we calculate the number of track pairs
    // based on the actual data length.
    let tracks = data.len() / (TRACK * 2);
    let mut side0 = Vec::new();
    let mut side1 = Vec::new();
    for t in 0..tracks {
        let base = t * TRACK * 2;
        side0.extend_from_slice(&data[base..base + TRACK]);
        side1.extend_from_slice(&data[base + TRACK..base + 2 * TRACK]);
    }
    vec![side0, side1]
}

/// Substitute Windows-illegal filename chars with '_' so `fs::write`
/// accepts the name. DFS allows chars (`?`, `*`, `|` etc.) that Windows
/// reserves. The original DFS name is preserved verbatim in the .inf
/// sidecar's first field, so a HostFS-side lookup that consulted .infs
/// could still resolve the BBC name back to the substituted host file.
fn to_host_filename(bbc_name: &str) -> String {
    bbc_name.chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 32 => '_',
            c => c,
        })
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: {} <image.ssd|.dsd> <out_dir>", args[0]);
        std::process::exit(2);
    }
    let (image_path, out_dir) = (&args[1], &args[2]);
    println!("Extracting {} → {}", image_path, out_dir);

    let data = fs::read(image_path).expect("read image");
    let double = Path::new(image_path)
        .extension()
        .map(|e| e.eq_ignore_ascii_case("dsd"))
        .unwrap_or(false);

    fs::create_dir_all(out_dir).expect("create out dir");

    for (side_idx, side) in split_sides(&data, double).iter().enumerate() {
        if side.len() < 2 * SECTOR {
            eprintln!("side {side_idx}: too small for a catalogue, skipping");
            continue;
        }

        // Sanity-check the actual image size against what the catalogue declares.
        // A truncated download produces silent per-file "runs past end of image"
        // warnings later; surfacing the root cause up-front is clearer.
        //   sector 1 byte $06 bits 0-1 = total sectors bits 8-9
        //   sector 1 byte $07          = total sectors bits 0-7
        // Cast to usize BEFORE the shift — `u8 << 8` overflows.
        let declared_sectors = (((side[SECTOR + 6] & 0x03) as usize) << 8)
                             | (side[SECTOR + 7] as usize);
        let declared_bytes = declared_sectors * SECTOR;
        if side.len() < declared_bytes {
            eprintln!(
                "warning: side {} is {} bytes but catalogue declares {} sectors \
                 ({} bytes) — probably truncated; files near end of disk will \
                 be skipped",
                side_idx, side.len(), declared_sectors, declared_bytes,
            );
        }

        for e in parse_catalogue(side) {
            let start = e.start_sector as usize * SECTOR;
            let end = start + e.length as usize;
            if end > side.len() {
                eprintln!("'{}' runs past end of image — skipping (protected?)",
                          e.name);
                continue;
            }
            let bytes = &side[start..end];

            // Host file name: the BBC name in capitals, with its directory
            // in front unless it is `$` (`S.T`, but `ELITE`), so two files
            // with the same name in different directories stay apart. Then
            // substitute any Windows-illegal chars (`?`, `*`, etc.). Prefix
            // the side index for a .dsd so the two catalogues can't collide.
            let bbc_name = if e.dir == '$' {
                e.name.to_uppercase()
            } else {
                format!("{}.{}", e.dir, e.name).to_uppercase()
            };
            let host_name = if double {
                format!("{}-{}", side_idx, to_host_filename(&bbc_name))
            } else {
                to_host_filename(&bbc_name)
            };

            let file_path = Path::new(out_dir).join(&host_name);
            if let Err(err) = fs::write(&file_path, bytes) {
                eprintln!("'{}': write failed: {} — skipping", host_name, err);
                continue;
            }

            // .inf sidecar: "<dir>.<name> <load> <exec> [L]"
            // Note: the .inf preserves the ORIGINAL BBC name (with '?' etc.)
            // even when the host filename has substitutions.
            let lock = if e.locked { " L" } else { "" };
            let inf = format!(
                "{}.{} {:08X} {:08X}{}\n",
                e.dir, e.name.to_uppercase(), e.load, e.exec, lock
            );
            // Sidecar path: APPEND ".inf" to the full host name. Do NOT use
            // Path::with_extension — it REPLACES anything after the last dot,
            // so a DFS name containing a dot ("SABRE.W") would write its
            // sidecar to another file's ("SABRE.inf"), silently clobbering
            // it. That's how Sabre Wulf shipped without a SABRE.W.inf and
            // *RAN with the wrong load/exec addresses.
            let mut inf_name = file_path.clone().into_os_string();
            inf_name.push(".inf");
            if let Err(err) = fs::write(Path::new(&inf_name), inf) {
                eprintln!("'{}.inf': write failed: {} — .inf missing", host_name, err);
                // Continue rather than abort — the data file is on disk, only the
                // sidecar is missing. Caller can hand-write it if needed.
            }

            println!(
                "{}.{}  load={:08X} exec={:08X} len={}  -> {}",
                e.dir, e.name, e.load, e.exec, e.length, host_name
            );
        }
    }
}
