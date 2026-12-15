// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! Unit tests for the disk-image extractor: the catalog parser, the
//! side splitter for `.dsd` images, and the host-name sanitizer. Each
//! builds its image in memory, so no disk image is needed.
//!
//! Introduced in Build 13 — Running .ssd and .dsd Disk Images.

mod catalog_tests {
    use crate::{parse_catalogue, split_sides, TRACK};

    #[test]
    fn extracts_a_single_file() {
        // A 1-file .ssd, built in memory
        let mut img = vec![0u8; 200 * 1024];
        // sector 0: name "TEST   " and directory '$' in entry 0 ($08)
        img[0x08..0x0F].copy_from_slice(b"TEST   ");
        img[0x0F] = b'$';
        // sector 1: number of files × 8 at $105; entry 0 at $108
        img[0x105] = 8;
        img[0x108..0x10A].copy_from_slice(&0x1900u16.to_le_bytes()); // load
        img[0x10A..0x10C].copy_from_slice(&0x8023u16.to_le_bytes()); // exec
        img[0x10C..0x10E].copy_from_slice(&3u16.to_le_bytes());      // length 3
        img[0x10E] = 0;        // packed high bits = 0
        img[0x10F] = 2;        // start sector 2
        img[2 * 256..2 * 256 + 3].copy_from_slice(b"ABC");           // the data

        let cat = parse_catalogue(&img);
        assert_eq!(cat.len(), 1);
        assert_eq!(cat[0].name, "TEST");
        assert_eq!(cat[0].dir, '$');
        assert_eq!(cat[0].load, 0x0000_1900);
        assert_eq!(cat[0].length, 3);
        assert_eq!(&img[cat[0].start_sector as usize * 256..][..3], b"ABC");
    }

    #[test]
    fn packed_byte_extends_addresses() {
        let mut img = vec![0u8; 200 * 1024];
        img[0x08..0x0F].copy_from_slice(b"ELITE  ");
        img[0x0F] = b'$';
        img[0x105] = 8;
        img[0x108..0x10A].copy_from_slice(&0x1900u16.to_le_bytes()); // load
        img[0x10A..0x10C].copy_from_slice(&0x8023u16.to_le_bytes()); // exec
        img[0x10C..0x10E].copy_from_slice(&0x0100u16.to_le_bytes()); // length
        img[0x10E] = 0b11_10_01_00;   // exec %11, length %10, load %01, start %00
        img[0x10F] = 2;

        let cat = parse_catalogue(&img);
        assert_eq!(cat[0].exec, 0xFFFF_8023);
        assert_eq!(cat[0].load, 0x0001_1900);
        assert_eq!(cat[0].length, 0x2_0100);
        assert_eq!(cat[0].start_sector, 2);
    }

    #[test]
    fn split_sides_separates_the_interleaved_tracks() {
        let mut img = vec![0u8; 4 * TRACK];
        img[0] = 0xA0;
        img[TRACK] = 0xB0;
        img[2 * TRACK] = 0xA1;
        img[3 * TRACK] = 0xB1;

        let sides = split_sides(&img, true);
        assert_eq!(sides.len(), 2);
        assert_eq!((sides[0][0], sides[0][TRACK]), (0xA0, 0xA1));
        assert_eq!((sides[1][0], sides[1][TRACK]), (0xB0, 0xB1));
    }
}

mod host_name_tests {
    use crate::to_host_filename;

    #[test]
    fn substitutes_windows_illegal_chars() {
        assert_eq!(to_host_filename("ZALAGA?"), "ZALAGA_");
        assert_eq!(to_host_filename("A*B"), "A_B");
        assert_eq!(to_host_filename("OK-NAME"), "OK-NAME");
    }
}
