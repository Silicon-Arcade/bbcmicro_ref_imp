// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! Unit tests: each component of the machine on its own.
//!
//! One module per component, each starting from a fresh bus or machine. The
//! bus and SHEILA tests need no ROM files; the machine tests that do load
//! them with `roms()` from `tests_functional` and skip themselves when the
//! files are missing.
//!
//! Introduced in Build 2 — The Machine, Its Memory Map and Timing.

use crate::Keyboard;
use crate::hostfs::HostFs;
use crate::bbc_bus::BbcBus;

/// The HostFS banner ROM (Build 15), this project's own, compiled in.
const HOSTFS_ROM: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/roms/HOSTFS.ROM"));

mod bus_tests {
    use crate::bbc_bus::BbcBus;
    use chip6502_core::Bus;

    #[test]
    fn ram_round_trips() {
        let mut bus = BbcBus::new();
        bus.memory_write(0x1234, 0x42);
        assert_eq!(bus.memory_read(0x1234), 0x42);
    }

    #[test]
    fn joystick_stubs_read_as_idle() {
        let mut bus = BbcBus::new();
        // DDRB = $0F: bits 4-7 are inputs, among them the fire buttons (PB4, PB5).
        bus.memory_write(0xFE42, 0x0F);
        assert_eq!(bus.memory_read(0xFE40) & 0xF0, 0xF0, "inputs read 1: fire released");
        // The converter: conversion complete, stick centered ($8000).
        assert_eq!(bus.memory_read(0xFEC0), 0x40, "status");
        assert_eq!(bus.memory_read(0xFEC1), 0x80, "high byte");
        assert_eq!(bus.memory_read(0xFEC2), 0x00, "low byte");
    }

    #[test]
    fn os_rom_writes_ignored() {
        let mut bus = BbcBus::new();
        let mut image = vec![0u8; 0x4000];
        image[0] = 0xAA;
        bus.load_os_rom(&image);
        bus.memory_write(0xC000, 0x55);
        assert_eq!(bus.memory_read(0xC000), 0xAA);
    }

    #[test]
    fn sheila_read_returns_stub() {
        let mut bus = BbcBus::new();
        assert_eq!(bus.memory_read(0xFE40), 0xFF);
        let entries: Vec<_> = bus.drain_sheila_log().collect();
        assert_eq!(entries.len(), 1);
        assert!(!entries[0].is_write);
        assert_eq!(entries[0].addr, 0xFE40);
        assert_eq!(entries[0].device, "SystemVIA");
    }

    #[test]
    fn romsel_selects_bank() {
        let mut bus = BbcBus::new();
        bus.load_sideways_rom(1, &[0x5A; 0x4000]);
        assert_eq!(bus.memory_read(0x8000), 0x00);
        bus.memory_write(0xFE30, 1);
        assert_eq!(bus.memory_read(0x8000), 0x5A);
    }

    #[test]
    fn sheila_boundary_offsets() {
        let mut bus = BbcBus::new();
        for addr in [0xFE07, 0xFE08, 0xFE5F, 0xFE60] {
            bus.memory_read(addr);
        }
        let devices: Vec<_> = bus.drain_sheila_log().map(|e| e.device).collect();
        assert_eq!(devices, ["CRTC", "ACIA", "SystemVIA", "UserVIA"]);
    }

    #[test]
    fn system_via_reachable_through_sheila() {
        let mut bus = BbcBus::new();
        bus.memory_write(0xFE43, 0x7F);              // DDRA through SHEILA
        assert_eq!(bus.memory_read(0xFE43), 0x7F);
        assert_eq!(bus.memory_read(0xFE53), 0x7F);   // $FE53 mirrors $FE43
    }

    #[test]
    fn peek_ram_does_not_log_to_sheila() {
        let mut bus = BbcBus::new();
        bus.memory_write(0x0318, 0x42);
        let _ = bus.drain_sheila_log();         // start from an empty log

        let v = bus.peek_ram(0x0318);
        assert_eq!(v, 0x42);
        let entries: Vec<_> = bus.drain_sheila_log().collect();
        assert!(entries.is_empty(), "peek_ram must not log");
    }

    #[test]
    fn acia_reads_as_idle() {
        let mut bus = BbcBus::new();
        assert_eq!(bus.memory_read(0xFE08), 0x02);
        assert_eq!(bus.memory_read(0xFE09), 0x00);
    }
}

mod bbc_micro_tests {
    use crate::bbc_micro::{BbcMicro, dev_host_root};
    use crate::tests_functional::roms;
    use super::HOSTFS_ROM;

    #[test]
    fn rejects_wrong_sized_roms() {
        let result = BbcMicro::new(&[0u8; 0x1000], &[0u8; 0x4000], HOSTFS_ROM, &dev_host_root());
        assert!(result.is_err());
    }

    /// A HostFS ROM of the wrong size is an error the app can show, as the
    /// other two ROMs' are, not a panic (Build 15).
    #[test]
    fn rejects_a_wrong_sized_hostfs_rom() {
        let result = BbcMicro::new(&[0u8; 0x4000], &[0u8; 0x4000], &[0u8; 0x2000], &dev_host_root());
        assert!(matches!(result, Err(ref m) if m.starts_with("HostFS ROM")), "{:?}", result.err());
    }

    #[test]
    fn step_advances_pc() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        let before = bbc.pc();
        bbc.step();
        assert_ne!(bbc.pc(), before, "PC did not move: the CPU is not stepping");
    }

    /// A key set through the machine's bus is down in its keyboard matrix.
    #[test]
    fn keyboard_mut_is_writable() {
        let mut bbc = BbcMicro::new(&[0u8; 0x4000], &[0u8; 0x4000], HOSTFS_ROM, &dev_host_root())
            .expect("ROMs of the right size");
        bbc.bus_mut().keyboard_mut().set(4, 9, true);       // RETURN
        assert!(bbc.bus_mut().keyboard_mut().any_down());
    }

    #[test]
    fn frames_count_one_per_end_of_frame_pulse() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        assert_eq!(bbc.frames(), 0);
        let mut cycles = 0u64;
        while cycles < 40_000 { cycles += u64::from(bbc.step()); }
        assert_eq!(bbc.frames(), 1);
    }

    #[test]
    fn initializes_with_valid_roms() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        assert_eq!(bbc.pc(), 0xD9CD);
    }

    #[test]
    fn unimplemented_opcode_is_recorded_and_cleared_by_break() {
        use chip6502_core::Bus;
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        bbc.bus_mut().memory_write(0x2000, 0x02); // a JAM: no handler in the core
        bbc.set_pc(0x2000);
        bbc.step();
        assert_eq!(bbc.pc(), 0x2000, "an unmodeled opcode leaves PC on it");
        assert_eq!(bbc.last_unimplemented_opcode(), Some((0x02, 0x2000)));
        bbc.break_reset();
        assert_eq!(bbc.last_unimplemented_opcode(), None);
    }
}

mod system_via_tests {
    use crate::system_via::SystemVia;

    #[test]
    fn ifr_write_clears_bits_set_in_value() {
        let mut via = SystemVia::new();
        via.ifr = 0x60;          // T1 and T2 both flagged
        via.write(0xD, 0x40);    // acknowledge T1 only
        assert_eq!(via.ifr, 0x20);
    }

    #[test]
    fn keyboard_scan_returns_not_pressed() {
        let mut via = SystemVia::new();
        via.write(0x3, 0x7F);
        via.write(0xF, 0x05);
        assert_eq!(via.read(0xF, 0x00) & 0x80, 0);
    }

    #[test]
    fn ora_round_trips() {
        let mut via = SystemVia::new();
        via.write(0x1, 0x42);
        assert_eq!(via.read(0x1, 0x00), 0x42);
    }

    #[test]
    fn writing_t1c_high_starts_timer_and_clears_ifr() {
        let mut via = SystemVia::new();
        via.write(0x6, 0x1F);
        via.write(0x7, 0x4E);
        assert_eq!(via.t1_counter, 0);
        via.ifr = 0x40;
        via.write(0x5, 0x4E);
        assert_eq!(via.t1_counter, 0x4E1F);
        assert_eq!(via.ifr & 0x40, 0);
    }

    #[test]
    fn writing_t1l_high_clears_t1_flag_without_reloading() {
        let mut via = SystemVia::new();
        via.t1_counter = 0x1234;
        via.ifr = 0x40;
        via.write(0x7, 0x27);
        assert_eq!(via.ifr & 0x40, 0);
        assert_eq!(via.t1_counter, 0x1234);
    }

    #[test]
    fn ier_write_with_bit7_set_sets_bits() {
        let mut via = SystemVia::new();
        via.write(0xE, 0xC0);
        assert_eq!(via.ier & 0x7F, 0x40);
    }

    #[test]
    fn ier_write_with_bit7_clear_clears_bits() {
        let mut via = SystemVia::new();
        via.ier = 0x7F;
        via.write(0xE, 0x40);
        assert_eq!(via.ier & 0x7F, 0x3F);
    }

    #[test]
    fn irq_pending_only_when_enabled_and_flagged() {
        let mut via = SystemVia::new();
        via.ifr = 0x40;
        assert!(!via.irq_pending());
        via.write(0xE, 0xC0);
        assert!(via.irq_pending());
        via.write(0xD, 0x40);
        assert!(!via.irq_pending());
    }

    #[test]
    fn ic32_latch_tracks_writes() {
        let mut via = SystemVia::new();
        via.write(0x0, 0x07);
        assert_eq!(via.ic32 & 0x80, 0);
        via.write(0x0, 0x0F);
        assert_eq!(via.ic32 & 0x80, 0x80);
    }

    #[test]
    fn ora_handshake_access_clears_ca1_and_ca2() {
        let mut via = SystemVia::new();
        via.ifr = 0x03;
        via.read(0x1, 0x00);
        assert_eq!(via.ifr & 0x03, 0);
        via.ifr = 0x03;
        via.write(0x1, 0x42);
        assert_eq!(via.ifr & 0x03, 0);
    }

    #[test]
    fn ora_no_handshake_access_preserves_ca_flags() {
        let mut via = SystemVia::new();
        via.ifr = 0x03;
        via.read(0xF, 0x00);
        assert_eq!(via.ifr & 0x03, 0x03);
        via.write(0xF, 0x07);
        assert_eq!(via.ifr & 0x03, 0x03);
    }

    #[test]
    fn orb_access_clears_cb1_and_cb2_only() {
        let mut via = SystemVia::new();
        via.ifr = 0x18 | 0x02;
        via.read(0x0, 0x00);
        assert_eq!(via.ifr & 0x18, 0);
        assert_eq!(via.ifr & 0x02, 0x02);
        via.ifr |= 0x18;
        via.write(0x0, 0x00);
        assert_eq!(via.ifr & 0x18, 0);
        assert_eq!(via.ifr & 0x02, 0x02);
    }

    #[test]
    fn t1_continuous_mode_reloads_on_underflow() {
        let mut via = SystemVia::new();
        via.write(0xB, 0x40);
        via.write(0x6, 0x03);
        via.write(0x5, 0x00);
        via.tick(3);
        assert_eq!(via.ifr & 0x40, 0);
        via.tick(1);
        assert_eq!(via.ifr & 0x40, 0x40);
        assert_eq!(via.t1_counter, 3);
    }

    #[test]
    fn t1_one_shot_does_not_refire_after_wrap() {
        let mut via = SystemVia::new();
        via.write(0xB, 0x00);
        via.write(0x4, 0x05);
        via.write(0x5, 0x00);
        via.tick(10);
        assert_eq!(via.ifr & 0x40, 0x40);
        via.write(0xD, 0x40);
        via.tick(70_000);
        assert_eq!(via.ifr & 0x40, 0);
    }

    /// T1 in one-shot mode sets IFR bit 6 only once it counts past zero,
    /// the timeout BASIC's `INKEY` waits on.
    #[test]
    fn t1_one_shot_fires_ifr_bit_6_on_underflow() {
        let mut via = SystemVia::new();
        via.write(0xB, 0x00);           // ACR: T1 one-shot
        via.write(0x4, 0x05);           // T1 counter low = 5
        via.write(0x5, 0x00);           // T1 counter high = 0: starts the timer
        via.tick(4);
        assert_eq!(via.ifr & 0x40, 0, "not yet past zero");
        via.tick(4);
        assert_eq!(via.ifr & 0x40, 0x40);
    }

    #[test]
    fn t2_fires_ifr_bit_5_on_underflow_and_raises_irq() {
        let mut via = SystemVia::new();
        via.write(0xE, 0xA0);
        via.write(0x8, 0x05);
        via.write(0x9, 0x00);
        via.tick(4);
        assert_eq!(via.ifr & 0x20, 0);
        assert!(!via.irq_pending());
        via.tick(4);
        assert_eq!(via.ifr & 0x20, 0x20);
        assert!(via.irq_pending());
    }

    #[test]
    fn t2_does_not_refire_after_wrap() {
        let mut via = SystemVia::new();
        via.write(0x8, 0x05);
        via.write(0x9, 0x00);
        via.tick(8);
        assert_eq!(via.ifr & 0x20, 0x20);
        via.write(0xD, 0x20);
        via.tick(70_000);
        assert_eq!(via.ifr & 0x20, 0);
    }

    /// Writing T2's high byte clears a pending T2 flag and restarts the
    /// one-shot, so the next underflow sets it again.
    #[test]
    fn t2_write_high_clears_flag_and_restarts() {
        let mut via = SystemVia::new();
        via.write(0x8, 0x05);
        via.write(0x9, 0x00);
        via.tick(8);
        assert_eq!(via.ifr & 0x20, 0x20);
        via.write(0x8, 0x03);
        via.write(0x9, 0x00);
        assert_eq!(via.ifr & 0x20, 0, "the write clears the flag");
        via.tick(6);
        assert_eq!(via.ifr & 0x20, 0x20, "and the one-shot fires again");
    }

    #[test]
    fn t2_pulse_count_mode_freezes_counter() {
        let mut via = SystemVia::new();
        via.write(0xB, 0x20);
        via.write(0x8, 0x05);
        via.write(0x9, 0x00);
        via.tick(100);
        assert_eq!(via.t2_counter, 5);
        assert_eq!(via.ifr & 0x20, 0);
    }

    #[test]
    fn pulse_ca1_sets_ifr_bit_1() {
        let mut via = SystemVia::new();
        via.pulse_ca1();
        assert_eq!(via.ifr, 0x02, "end of frame sets CA1's flag, bit 1, only");
    }
}

mod crtc_tests {
    use crate::crtc::Crtc;

    #[test]
    fn crtc_address_then_data_round_trips() {
        let mut crtc = Crtc::new();
        crtc.write(0, 6);
        crtc.write(1, 25);
        assert_eq!(crtc.read(1), 25);
    }

    #[test]
    fn crtc_stores_r12_r13_for_bus_decoding() {
        let mut crtc = Crtc::new();
        crtc.write(0, 12);
        crtc.write(1, 0x28);
        crtc.write(0, 13);
        crtc.write(1, 0xC8);
        assert_eq!(crtc.raw_start_register(), 0x28C8);
    }

    #[test]
    fn crtc_register_out_of_range_ignored() {
        let mut crtc = Crtc::new();
        crtc.write(0, 0x1F);
        crtc.write(1, 0xAA);
        crtc.write(0, 0);
        assert_eq!(crtc.read(1), 0);
    }

    #[test]
    fn crtc_cursor_registers_and_enable_bits() {
        let mut crtc = Crtc::new();
        crtc.write(0, 14);
        crtc.write(1, 0x28);
        crtc.write(0, 15);
        crtc.write(1, 0x55);
        assert_eq!(crtc.raw_cursor_register(), 0x2855);
        for (r10, expected) in [(0x20, false), (0x00, true), (0x40, true), (0x60, true), (0x72, true)] {
            crtc.write(0, 10);
            crtc.write(1, r10);
            assert_eq!(crtc.cursor_enabled(), expected, "R10 = ${r10:02X}");
        }
    }

    #[test]
    fn crtc_cursor_blink_follows_r10() {
        let mut crtc = Crtc::new();
        let set_r10 = |crtc: &mut Crtc, v: u8| { crtc.write(0, 10); crtc.write(1, v); };
        let lit_count = |crtc: &Crtc| (0..64).filter(|&f| crtc.cursor_lit(f)).count();

        set_r10(&mut crtc, 0x00);
        assert_eq!(lit_count(&crtc), 64);
        set_r10(&mut crtc, 0x20);
        assert_eq!(lit_count(&crtc), 0);
        set_r10(&mut crtc, 0x40);
        assert_eq!(lit_count(&crtc), 32);
        assert!(crtc.cursor_lit(7) && !crtc.cursor_lit(8) && crtc.cursor_lit(16));
        set_r10(&mut crtc, 0x72);
        assert_eq!(lit_count(&crtc), 32);
        assert!(crtc.cursor_lit(15) && !crtc.cursor_lit(16) && crtc.cursor_lit(32));
    }

    fn crtc_with(r3: u8, r4: u8, r5: u8, r7: u8, r9: u8) -> Crtc {
        let mut crtc = Crtc::new();
        for (r, v) in [(3, r3), (4, r4), (5, r5), (7, r7), (9, r9)] {
            crtc.write(0, r);
            crtc.write(1, v);
        }
        crtc
    }

    #[test]
    fn crtc_lines_from_vsync_to_picture() {
        assert_eq!(crtc_with(0x00, 20, 3, 16, 7).lines_from_vsync_to_picture(), 27);
        assert_eq!(crtc_with(0x24, 20, 3, 16, 7).lines_from_vsync_to_picture(), 41);
        assert_eq!(crtc_with(0x24, 20, 3, 30, 7).lines_from_vsync_to_picture(), 1,
                   "R7 past R4: only R5 counts");
        assert_eq!(crtc_with(0xF4, 20, 3, 30, 7).lines_from_vsync_to_picture(), 0,
                   "a pulse longer than what is left");
    }

    #[test]
    fn crtc_lines_from_vsync_to_picture_for_elite() {
        assert_eq!(crtc_with(0x24, 38, 0, 34, 7).lines_from_vsync_to_picture(), 38);
    }

    #[test]
    fn bpp_for_mode_bits_covers_every_value() {
        use crate::bbc_bus::bpp_for_mode_bits;
        for (bits, bpp) in [
            (0b111, 1), (0b010, 1), (0b110, 2), (0b001, 2), (0b101, 4),
            (0b000, 1), (0b011, 1), (0b100, 1),
        ] {
            assert_eq!(bpp_for_mode_bits(bits), bpp, "mode bits {bits:03b}");
        }
    }
}

mod ula_tests {
    use crate::video_ula::VideoUla;

    #[test]
    fn video_ula_palette_write_sets_one_slot() {
        let mut ula = VideoUla::new();
        ula.write(1, 0x32);     // slot 3, color 5 as the OS writes it: 5 ^ 7
        assert_eq!(ula.palette_slots()[3], 5);
        assert_eq!(ula.palette_slots()[2], 0);
    }

    #[test]
    fn video_ula_mode7_detection() {
        let mut ula = VideoUla::new();
        assert!(!ula.is_mode7());
        ula.write(0, 0x02);
        assert!(ula.is_mode7());
        ula.write(0, 0x00);
        assert!(!ula.is_mode7());
    }
}

// These tests render at Mode 7's natural size. Derived from the library's
// cell constants so a geometry change there flows through.
const FB_W: usize = crate::video_mode7::COLS * crate::video_mode7::CELL_W;   // 480
const FB_H: usize = crate::video_mode7::ROWS * crate::video_mode7::CELL_H;   // 500
const FB_BYTES: usize = FB_W * FB_H * 4;                                     // RGBA

mod video_rendering_mode7_tests {
    use crate::video_mode7;
    use super::{FB_BYTES, FB_W};

    // Returns true if any pixel in the cell matches the target color.
    pub(super) fn cell_contains(fb: &[u8], row: usize, col: usize, target: (u8, u8, u8)) -> bool {
        let base_x = col * video_mode7::CELL_W;
        let base_y = row * video_mode7::CELL_H;
        for y in base_y .. base_y + video_mode7::CELL_H {
            for x in base_x .. base_x + video_mode7::CELL_W {
                let i = (y * FB_W + x) * 4;
                if fb[i] == target.0 && fb[i+1] == target.1 && fb[i+2] == target.2 {
                    return true;
                }
            }
        }
        false
    }

    // Returns true if every pixel in the cell matches the target color.
    pub(super) fn cell_is_uniform(fb: &[u8], row: usize, col: usize, target: (u8, u8, u8))
        -> bool {
        let base_x = col * video_mode7::CELL_W;
        let base_y = row * video_mode7::CELL_H;
        for y in base_y .. base_y + video_mode7::CELL_H {
            for x in base_x .. base_x + video_mode7::CELL_W {
                let i = (y * FB_W + x) * 4;
                if fb[i] != target.0 || fb[i+1] != target.1 || fb[i+2] != target.2 {
                    return false;
                }
            }
        }
        true
    }

    #[test]
    fn colour_code_changes_foreground_for_rest_of_row() {
        let mut screen = [0u8; 0x400];
        screen[0] = 0x02;          // alpha green
        screen[1] = b'A';
        let mut fb = vec![0u8; FB_BYTES];
        video_mode7::render_mode7_frame(&screen, &mut fb, 0x7C00, 0, false, None, FB_W);
        assert!( cell_contains(&fb, 0, 1, (0, 255, 0)),
                "'A' after green code should have green pixels");
        assert!(!cell_contains(&fb, 0, 1, (255, 255, 255)),
                "'A' after green code should have NO white pixels");
    }

    #[test]
    fn renders_capital_a_in_white() {
        let mut screen = [0u8; 0x400];
        screen[0] = b'A';
        let mut fb = vec![0u8; FB_BYTES];
        video_mode7::render_mode7_frame(&screen, &mut fb, 0x7C00, 0, false, None, FB_W);
        assert!(cell_contains(&fb, 0, 0, (255, 255, 255)), "'A' should have white pixels");
    }

    #[test]
    fn renders_space_as_black() {
        let mut screen = [0u8; 0x400];
        screen[0] = b' ';
        let mut fb = vec![0u8; FB_BYTES];
        video_mode7::render_mode7_frame(&screen, &mut fb, 0x7C00, 0, false, None, FB_W);
        assert!(cell_is_uniform(&fb, 0, 0, (0, 0, 0)), "a space should be all black");
    }

    #[test]
    fn colour_code_state_resets_at_start_of_row() {
        let mut screen = [0u8; 0x400];
        screen[0] = 0x02;          // alpha green, on row 0
        screen[40] = b'A';         // first cell of row 1
        let mut fb = vec![0u8; FB_BYTES];
        video_mode7::render_mode7_frame(&screen, &mut fb, 0x7C00, 0, false, None, FB_W);
        assert!( cell_contains(&fb, 1, 0, (255, 255, 255)),
                "row 1 should start in white again");
        assert!(!cell_contains(&fb, 1, 0, (0, 255, 0)),
                "row 1 should have no green");
    }

    #[test]
    fn screen_start_wraps_within_buffer() {
        let mut screen = [0x20u8; 0x400];
        screen[0] = b'A';
        let mut fb = vec![0u8; FB_BYTES];
        // Offset 200 is row 0, column 0; offset 0 comes 824 bytes later:
        // 824 = 20 * 40 + 24, so row 20, column 24.
        video_mode7::render_mode7_frame(&screen, &mut fb, 0x7C00 + 200, 0, false, None, FB_W);
        assert!(cell_contains(&fb, 20, 24, (255, 255, 255)),
                "offset 0 should appear at row 20, column 24");
        assert!(cell_is_uniform(&fb, 0, 0, (0, 0, 0)),
                "row 0, column 0 is offset 200, a space");
    }
}

mod mode7_attributes {
    use super::*;
    use crate::video_mode7::render_mode7_frame;
    use crate::video_palette::{FLASH_ON_FRAMES, FLASH_OFF_FRAMES, flash_visible};
    use super::video_rendering_mode7_tests::{cell_contains, cell_is_uniform};

    const BLACK: (u8, u8, u8) = (0, 0, 0);
    const CYAN:  (u8, u8, u8) = (0, 255, 255);
    const RED:   (u8, u8, u8) = (255, 0, 0);
    const WHITE: (u8, u8, u8) = (255, 255, 255);

    // A screen of spaces with `bytes` placed from `offset`.
    fn screen_with(placed: &[(usize, &[u8])]) -> [u8; 0x400] {
        let mut screen = [0x20u8; 0x400];
        for &(offset, bytes) in placed {
            screen[offset..offset + bytes.len()].copy_from_slice(bytes);
        }
        screen
    }

    // Draw `screen` at frame `frames` into a fresh framebuffer.
    fn draw_at(screen: &[u8; 0x400], frames: u64) -> Vec<u8> {
        let mut fb = vec![0u8; FB_BYTES];
        render_mode7_frame(screen, &mut fb, 0x7C00, frames, false, None, FB_W);
        fb
    }

    #[test]
    fn hold_graphics_repeats_last_mosaic_through_control_code() {
        let fb = draw_at(&screen_with(&[(0, &[0x96, 0x7F, 0x9E, 0x83])]), 0);
        assert!(cell_contains(&fb, 0, 3, CYAN), "the yellow code's cell shows the held block");
    }

    #[test]
    fn hold_graphics_resets_at_start_of_row() {
        let fb = draw_at(&screen_with(&[(0, &[0x96, 0xFF, 0x9E]),
                                        (40, &[0x91, 0xFF, 0x83])]), 0);
        assert!(cell_is_uniform(&fb, 1, 2, BLACK), "row 1 never turned hold on");
    }

    #[test]
    fn release_graphics_cell_still_shows_the_held_block() {
        let fb = draw_at(&screen_with(&[(0, &[0x96, 0x7F, 0x9E, 0x9F, 0x93])]), 0);
        assert!(cell_is_uniform(&fb, 0, 3, CYAN), "$1F is set-after");
        assert!(cell_is_uniform(&fb, 0, 4, BLACK), "hold is off after $1F");
    }

    #[test]
    fn held_block_is_dropped_on_a_switch_to_text() {
        let fb = draw_at(&screen_with(&[(0, &[0x96, 0x7F, 0x9E, 0x83, 0x96, 0x93])]), 0);
        assert!(cell_is_uniform(&fb, 0, 3, CYAN), "the alpha code's own cell is still graphics");
        assert!(cell_is_uniform(&fb, 0, 5, BLACK), "the switch to text dropped the held block");
    }

    #[test]
    fn held_block_keeps_its_contiguous_form() {
        let fb = draw_at(&screen_with(&[(0, &[0x96, 0x7F, 0x9E, 0x9A, 0x7F])]), 0);
        assert!(cell_is_uniform(&fb, 0, 3, CYAN), "the held block stays contiguous");
        assert!(!cell_is_uniform(&fb, 0, 4, CYAN), "a new block is separated");
    }

    #[test]
    fn black_background_acts_on_its_own_cell() {
        let fb = draw_at(&screen_with(&[(0, &[0x81, 0x9D, 0x9C])]), 0);
        assert!(cell_contains(&fb, 0, 1, RED), "the band starts at $1D's cell");
        assert!(cell_is_uniform(&fb, 0, 2, BLACK), "$1C is set-at");
    }

    // The color of pixel (x, y) within cell (row, col).
    fn pixel_at(fb: &[u8], row: usize, col: usize, x: usize, y: usize) -> (u8, u8, u8) {
        let px = col * crate::video_mode7::CELL_W + x;
        let py = row * crate::video_mode7::CELL_H + y;
        let i = (py * FB_W + px) * 4;
        (fb[i], fb[i + 1], fb[i + 2])
    }

    #[test]
    fn double_height_row_below_shows_bottom_half() {
        // An apostrophe's pixels are all in the top half of its glyph.
        let fb = draw_at(&screen_with(&[(0, &[0x8D, b'\'']), (41, b"'")]), 0);
        assert!(cell_contains(&fb, 0, 1, WHITE), "row 0 shows the top half");
        assert!(cell_is_uniform(&fb, 1, 1, BLACK), "row 1 shows the blank bottom half");
    }

    #[test]
    fn double_height_does_not_cascade() {
        let fb = draw_at(&screen_with(&[(0, &[0x8D, b'\'']),
                                        (40, &[0x8D, b'\'']),
                                        (80, &[0x8D, b'\''])]), 0);
        assert!(cell_contains(&fb, 0, 1, WHITE), "row 0 is a top half");
        assert!(cell_is_uniform(&fb, 1, 1, BLACK), "row 1 is a bottom half");
        assert!(cell_contains(&fb, 2, 1, WHITE), "row 2 starts a new top half");
    }

    #[test]
    fn normal_height_ends_double_height() {
        // A period's pixels are all in the bottom half, so its top half is blank.
        let fb = draw_at(&screen_with(&[(0, &[0x8D, 0x8C, b'.'])]), 0);
        assert!(cell_contains(&fb, 0, 2, WHITE), "the period is drawn at normal height");
    }

    #[test]
    fn double_height_stretches_block_graphics() {
        let fb = draw_at(&screen_with(&[(0, &[0x8D, 0x96, 0x23]),
                                        (40, &[0x8D, 0x96, 0x23])]), 0);
        assert_eq!(pixel_at(&fb, 0, 2, 3, 10), CYAN, "below a normal block's top row");
        assert_eq!(pixel_at(&fb, 0, 2, 3, 15), BLACK, "past a doubled block's top row");
        assert!(cell_is_uniform(&fb, 1, 2, BLACK), "the lower half has no lit blocks");
    }

    #[test]
    fn new_background_fills_the_whole_cell() {
        let fb = draw_at(&screen_with(&[(0, &[0x81, 0x9D]),
                                        (40, &[0x8D, 0x81, 0x9D]),
                                        (80, &[0x8D, 0x81, 0x9D])]), 0);
        assert!(cell_is_uniform(&fb, 0, 2, RED), "normal height");
        assert!(cell_is_uniform(&fb, 1, 3, RED), "top half");
        assert!(cell_is_uniform(&fb, 2, 3, RED), "bottom half");
    }

    #[test]
    fn flash_hides_text_in_off_phase() {
        let screen = screen_with(&[(0, &[0x88, b'X'])]);
        let mut fb = vec![0u8; FB_BYTES];
        render_mode7_frame(&screen, &mut fb, 0x7C00, 0, false, None, FB_W);
        assert!(cell_contains(&fb, 0, 1, WHITE), "lit phase shows the text");
        render_mode7_frame(&screen, &mut fb, 0x7C00, FLASH_ON_FRAMES, false, None, FB_W);
        assert!(cell_is_uniform(&fb, 0, 1, BLACK), "dark phase hides it");
    }

    #[test]
    fn flash_is_lit_three_times_as_long_as_dark() {
        let cycle = FLASH_ON_FRAMES + FLASH_OFF_FRAMES;
        let lit = (0..cycle).filter(|&f| flash_visible(f)).count() as u64;
        assert_eq!(lit, FLASH_ON_FRAMES);
        assert_eq!(lit, 3 * FLASH_OFF_FRAMES, "3:1 on to off");
        assert!(flash_visible(0), "a cycle starts lit");
        assert!(flash_visible(cycle), "the next cycle starts lit");
    }

    #[test]
    fn flash_cell_shows_the_held_block_steadily() {
        let fb = draw_at(&screen_with(&[(0, &[0x96, 0x7F, 0x9E, 0x88, 0x7F])]), FLASH_ON_FRAMES);
        assert!(cell_is_uniform(&fb, 0, 3, CYAN), "$08 is set-after: its cell holds steadily");
        assert!(cell_is_uniform(&fb, 0, 4, BLACK), "the flashing block is hidden");
    }

    #[test]
    fn cursor_inverts_its_cell_when_passed_one() {
        let screen = [0x20u8; 0x400];
        let mut fb = vec![0u8; FB_BYTES];

        // Column 5, row 2: column first, as mode7_cursor_cell returns it.
        render_mode7_frame(&screen, &mut fb, 0x7C00, 0, false, Some((5, 2)), FB_W);
        assert!(cell_is_uniform(&fb, 2, 5, (255, 255, 255)));
        assert!(cell_is_uniform(&fb, 5, 2, BLACK));

        // No cell, as the app passes in the dark half of the CRTC's blink.
        render_mode7_frame(&screen, &mut fb, 0x7C00, 0, false, None, FB_W);
        assert!(cell_is_uniform(&fb, 2, 5, BLACK));
    }
}

mod one_bpp_mode_tests {
    use super::*;
    use crate::video_modes_bitmap::render_1bpp;

    /// A 0 bit black, a 1 bit white.
    const BLACK_WHITE: [(u8, u8, u8); 2] = [(0, 0, 0), (255, 255, 255)];

    #[test]
    /// Mode 0 like byte -> pixel decoding
    fn one_bpp_byte_msb_left() {
        // 1 cell × 1 character row of screen RAM, all other rows zero.
        let mut ram = vec![0u8; 8];
        ram[0] = 0b10110001;    // top-row scanline: pixels lit at 0,2,3,7
        let mut fb = vec![0u8; 8 * 8 * 4];

        render_1bpp(&ram, &mut fb,
                    /* chars */ 1,
                    /* row_pitch_px */ 8,
                    /* lines */ 0..8,
                    /* palette */ &BLACK_WHITE,
                    /* stride */ 8);

        assert_eq!(read_pixel(&fb, 8, 0, 0), (255,255,255)); // bit 7
        assert_eq!(read_pixel(&fb, 8, 1, 0), (0,0,0));       // bit 6
        assert_eq!(read_pixel(&fb, 8, 2, 0), (255,255,255)); // bit 5
        assert_eq!(read_pixel(&fb, 8, 3, 0), (255,255,255)); // bit 4
        assert_eq!(read_pixel(&fb, 8, 4, 0), (0,0,0));       // bit 3
        assert_eq!(read_pixel(&fb, 8, 5, 0), (0,0,0));       // bit 2
        assert_eq!(read_pixel(&fb, 8, 6, 0), (0,0,0));       // bit 1
        assert_eq!(read_pixel(&fb, 8, 7, 0), (255,255,255)); // bit 0
    }

    #[test]
    fn one_bpp_adjacent_cells_render_horizontally() {
        // Byte 8 is the first byte of the second cell: it is drawn to the
        // right of byte 0, not below it.
        let mut ram = vec![0u8; 16];
        ram[0] = 0xFF;
        ram[8] = 0x80;
        let mut fb = vec![0u8; 16 * 8 * 4];

        render_1bpp(&ram, &mut fb, 2, 8, 0..8, &BLACK_WHITE, 16);

        for x in 0..=8 {
            assert_eq!(read_pixel(&fb, 16, x, 0), (255, 255, 255), "line 0, x {x}");
        }
        for x in 9..16 {
            assert_eq!(read_pixel(&fb, 16, x, 0), (0, 0, 0), "line 0, x {x}");
        }
        for x in 0..16 {
            assert_eq!(read_pixel(&fb, 16, x, 1), (0, 0, 0), "line 1, x {x}");
        }
    }

    #[test]
    fn one_bpp_draws_only_the_lines_requested() {
        let ram = vec![0xFFu8; 8];
        let mut fb = vec![0u8; 8 * 3 * 4];

        render_1bpp(&ram, &mut fb, 1, 8, 1..2, &BLACK_WHITE, 8);

        for x in 0..8 {
            assert_eq!(read_pixel(&fb, 8, x, 1), (255, 255, 255), "line 1, x {x}");
        }
        assert!(fb[0..32].iter().all(|&b| b == 0), "line 0 was drawn");
        assert!(fb[64..96].iter().all(|&b| b == 0), "line 2 was drawn");
    }

    #[test]
    fn one_bpp_stops_at_the_end_of_a_short_screen() {
        // Half a cell: the renderer must stop after the fourth byte.
        let ram = vec![0xFFu8; 4];
        let mut fb = vec![0u8; 8 * 8 * 4];

        render_1bpp(&ram, &mut fb, 1, 8, 0..8, &BLACK_WHITE, 8);

        assert_eq!(read_pixel(&fb, 8, 0, 3), (255, 255, 255));
        assert_eq!(read_pixel(&fb, 8, 0, 4), (0, 0, 0));
    }

    #[test]
    fn one_bpp_pitch_ten_leaves_a_gap() {
        // Row 0's bottom line, row 1's top line, and row 1's line 6.
        let mut ram = vec![0u8; 16];
        ram[7]  = 0xFF;
        ram[8]  = 0xFF;
        ram[14] = 0xFF;
        let mut fb = vec![0u8; 8 * 20 * 4];

        render_1bpp(&ram, &mut fb, 1, 10, 0..20, &BLACK_WHITE, 8);

        assert_eq!(read_pixel(&fb, 8, 0, 7),  (255, 255, 255), "row 0, line 7");
        assert_eq!(read_pixel(&fb, 8, 0, 8),  (0, 0, 0),       "the gap, line 8");
        assert_eq!(read_pixel(&fb, 8, 0, 9),  (0, 0, 0),       "the gap, line 9");
        assert_eq!(read_pixel(&fb, 8, 0, 10), (255, 255, 255), "row 1, line 0");
        assert_eq!(read_pixel(&fb, 8, 0, 14), (0, 0, 0),       "row 1, line 4");
        assert_eq!(read_pixel(&fb, 8, 0, 16), (255, 255, 255), "row 1, line 6");
    }

    #[test]
    fn scanlines_per_row_uses_the_low_five_bits_of_r9() {
        let mut bus = BbcBus::new();
        use chip6502_core::Bus;

        bus.memory_write(0xFE00, 9);
        bus.memory_write(0xFE01, 0xFF);
        assert_eq!(bus.display_geometry().row_pitch, 32);

        bus.memory_write(0xFE01, 0x09);   // R9 still selected
        assert_eq!(bus.display_geometry().row_pitch, 10);
    }

    #[test]
    fn display_geometry_reads_wrap_base_from_ic32() {
        let mut bus = BbcBus::new();
        // IC32 outputs 5 and 4 in bits 5 and 4.
        for (outputs, base) in [(0b00u8, 0x4000u16), (0b01, 0x6000), (0b10, 0x3000), (0b11, 0x5800)] {
            bus.via_system.ic32 = outputs << 4;
            assert_eq!(bus.display_geometry().region_base, base, "outputs {outputs:02b}");
        }
    }

    #[test]
    fn ram_slice_wrapping_continues_from_the_base() {
        let mut bus = BbcBus::new();
        use chip6502_core::Bus;

        bus.memory_write(0x7FFF, 0xAA);
        bus.memory_write(0x3000, 0xBB);
        assert_eq!(bus.ram_slice_wrapping(0x7FFF, 2, 0x3000), vec![0xAA, 0xBB]);

        // A start of zero, the CRTC before the OS sets it, reads as blank.
        bus.memory_write(0x0000, 0xEE);
        assert_eq!(bus.ram_slice_wrapping(0, 4, 0x3000), vec![0; 4]);
    }

    #[test]
    fn ram_slice_wrapping_wraps_again_past_the_region() {
        let mut bus = BbcBus::new();
        use chip6502_core::Bus;

        // A 20 KB picture read from a 10 KB screen memory.
        bus.memory_write(0x5800, 0xCC);
        bus.memory_write(0x5880, 0xDD);
        let screen = bus.ram_slice_wrapping(0x5900, 20 * 1024, 0x5800);

        assert_eq!(screen.len(), 20_480);
        assert_eq!(screen[0x2700], 0xCC);
        assert_eq!(screen[0x2780], 0xDD);
        assert_eq!(screen[0x2700 + 0x2800], 0xCC);
        assert_eq!(screen[0x2780 + 0x2800], 0xDD);
    }

    /// The RGB of pixel (x, y) in an RGBA framebuffer `stride` pixels wide.
    fn read_pixel(fb: &[u8], stride: usize, x: usize, y: usize) -> (u8, u8, u8) {
        let idx = (y * stride + x) * 4;
        (fb[idx], fb[idx + 1], fb[idx + 2])
    }
}

mod colour_mode_tests {
    use crate::video_palette::resolve_physical;
    use crate::video_palette::build_palette_from_slots;

    #[test]
    fn flash_swaps_to_inverse_during_off_phase() {
        // Physical 0b1001 = flash + red. Inverse of red (1) is cyan (6).
        let on_phase  = resolve_physical(0b1001, /* visible */ true);
        let off_phase = resolve_physical(0b1001, /* visible */ false);
        assert_eq!(on_phase,  (255, 0,   0));     // red
        assert_eq!(off_phase, (0,   255, 255));   // cyan
    }

    #[test]
    fn display_geometry_reads_bpp_from_mode_bits() {
        use crate::BbcBus;
        use chip6502_core::Bus;

        // The control bytes the OS writes for Modes 0, 1, 2, 4 and 5.
        for (control, bpp) in [(0x9Cu8, 1u8), (0xD8, 2), (0xF4, 4), (0x88, 1), (0xC4, 2)] {
            for byte in [control, control ^ 0x01, control & 0x1F] {
                let mut bus = BbcBus::new();
                bus.memory_write(0xFE20, byte);
                assert_eq!(bus.display_geometry().bpp, bpp, "control byte ${byte:02X}");
            }
        }
    }

    #[test]
    fn build_palette_from_slots_picks_each_depths_slots() {
        let slots: [u8; 16] = std::array::from_fn(|i| 0x20 + i as u8);
        let mut one = [0u8; 16];
        one[..2].copy_from_slice(&[0x20, 0x2F]);
        assert_eq!(build_palette_from_slots(&slots, 1), one);
        let mut two = [0u8; 16];
        two[..4].copy_from_slice(&[0x20, 0x22, 0x28, 0x2A]);
        assert_eq!(build_palette_from_slots(&slots, 2), two);
        assert_eq!(build_palette_from_slots(&slots, 4), slots);
    }
}

mod two_and_four_bpp_mode_tests {
    use crate::video_modes_bitmap::{decode_2bpp, decode_4bpp, render_2bpp, render_4bpp};

    fn read_pixel(fb: &[u8], stride: usize, x: usize, y: usize) -> (u8, u8, u8) {
        let i = (y * stride + x) * 4;
        (fb[i], fb[i + 1], fb[i + 2])
    }

    #[test]
    fn two_bpp_decode_alternating_colours() {
        let byte = 0b10100101;
        let pixels: Vec<u8> = (0..4).map(|p| decode_2bpp(byte, p)).collect();
        assert_eq!(pixels, vec![2, 1, 2, 1]);
    }

    #[test]
    fn two_bpp_renders_palette_colours() {
        // One cell, 8 bytes. Byte 0b00010100 (top scan line):
        //   pixel 0: 0,0 = logical 0
        //   pixel 1: 0,1 = logical 1
        //   pixel 2: 0,0 = logical 0
        //   pixel 3: 1,0 = logical 2
        let mut ram = vec![0u8; 8];
        ram[0] = 0b00010100;

        // Logical 0 = blue, 1 = green, 2 = red, 3 = black
        let palette = [(0, 0, 255), (0, 255, 0), (255, 0, 0), (0, 0, 0)];

        // One cell is 8 fb pixels wide and 8 high.
        let mut fb = vec![0u8; 8 * 8 * 4];
        render_2bpp(&ram, &mut fb, 1, 8, 0..8, &palette, 8);

        // Each pixel is two fb pixels wide.
        assert_eq!(read_pixel(&fb, 8, 0, 0), (0,   0,   255));  // pixel 0, blue
        assert_eq!(read_pixel(&fb, 8, 1, 0), (0,   0,   255));  // pixel 0, doubled
        assert_eq!(read_pixel(&fb, 8, 2, 0), (0,   255, 0));    // pixel 1, green
        assert_eq!(read_pixel(&fb, 8, 4, 0), (0,   0,   255));  // pixel 2, blue
        assert_eq!(read_pixel(&fb, 8, 6, 0), (255, 0,   0));    // pixel 3, red
        assert_eq!(read_pixel(&fb, 8, 7, 0), (255, 0,   0));    // pixel 3, doubled
    }

    #[test]
    fn two_bpp_pitch_ten_leaves_a_gap() {
        // $80: logical 2 in a byte's first pixel.
        let mut ram = vec![0u8; 16];
        ram[7]  = 0x80;
        ram[8]  = 0x80;
        ram[14] = 0x80;
        let palette = [(0, 0, 0), (0, 0, 0), (255, 0, 0), (0, 0, 0)];
        let mut fb = vec![0u8; 8 * 20 * 4];

        render_2bpp(&ram, &mut fb, 1, 10, 0..20, &palette, 8);

        let red = (255, 0, 0);
        let black = (0, 0, 0);
        assert_eq!(read_pixel(&fb, 8, 0, 7),  red,   "row 0, line 7");
        assert_eq!(read_pixel(&fb, 8, 0, 8),  black, "the gap, line 8");
        assert_eq!(read_pixel(&fb, 8, 0, 9),  black, "the gap, line 9");
        assert_eq!(read_pixel(&fb, 8, 0, 10), red,   "row 1, line 0");
        assert_eq!(read_pixel(&fb, 8, 0, 14), black, "row 1, line 4");
        assert_eq!(read_pixel(&fb, 8, 0, 16), red,   "row 1, line 6");
    }

    /// Each cell's byte is its own, drawn 8 framebuffer pixels right of the
    /// cell before it: $80 is logical 2 in its first pixel, $08 logical 1.
    #[test]
    fn two_bpp_adjacent_cells_render_horizontally() {
        let mut ram = vec![0u8; 16];      // 2 cells, 1 row
        ram[0] = 0x80;
        ram[8] = 0x08;
        let palette = [(0, 0, 0), (0, 255, 0), (255, 0, 0), (0, 0, 0)];
        let mut fb = vec![0u8; 16 * 8 * 4];

        render_2bpp(&ram, &mut fb, 2, 8, 0..8, &palette, 16);

        let (red, green, black) = ((255, 0, 0), (0, 255, 0), (0, 0, 0));
        assert_eq!(read_pixel(&fb, 16, 0, 0),  red,   "cell 0, pixel 0");
        assert_eq!(read_pixel(&fb, 16, 1, 0),  red,   "cell 0, pixel 0, doubled");
        assert_eq!(read_pixel(&fb, 16, 2, 0),  black, "cell 0, pixel 1");
        assert_eq!(read_pixel(&fb, 16, 4, 0),  black, "cell 0, pixel 2");
        assert_eq!(read_pixel(&fb, 16, 8, 0),  green, "cell 1, pixel 0");
        assert_eq!(read_pixel(&fb, 16, 9, 0),  green, "cell 1, pixel 0, doubled");
        assert_eq!(read_pixel(&fb, 16, 10, 0), black, "cell 1, pixel 1");
    }

    #[test]
    fn two_bpp_draws_only_the_lines_requested() {
        let ram = vec![0xFFu8; 8];
        let palette = [(0, 0, 0), (0, 0, 0), (0, 0, 0), (255, 255, 255)];
        let mut fb = vec![0u8; 8 * 3 * 4];

        render_2bpp(&ram, &mut fb, 1, 8, 1..2, &palette, 8);

        for x in 0..8 {
            assert_eq!(read_pixel(&fb, 8, x, 1), (255, 255, 255), "line 1, x {x}");
        }
        assert!(fb[0..32].iter().all(|&b| b == 0), "line 0 was drawn");
        assert!(fb[64..96].iter().all(|&b| b == 0), "line 2 was drawn");
    }

    #[test]
    fn two_bpp_stops_at_the_end_of_a_short_screen() {
        // Half a cell: the renderer must stop after the fourth byte.
        let ram = vec![0xFFu8; 4];
        let palette = [(0, 0, 0), (0, 0, 0), (0, 0, 0), (255, 255, 255)];
        let mut fb = vec![0u8; 8 * 8 * 4];

        render_2bpp(&ram, &mut fb, 1, 8, 0..8, &palette, 8);

        assert_eq!(read_pixel(&fb, 8, 0, 3), (255, 255, 255));
        assert_eq!(read_pixel(&fb, 8, 0, 4), (0, 0, 0));
    }

    #[test]
    fn four_bpp_decode_high_low_separation() {
        // (byte, left pixel, right pixel): each bit set once across the four.
        for (byte, left, right) in [(0b10000001u8, 8u8, 1u8), (0b01000010, 1, 8),
                                    (0b00100100, 4, 2), (0b00011000, 2, 4)] {
            assert_eq!(decode_4bpp(byte, 0), left,  "left pixel of {byte:08b}");
            assert_eq!(decode_4bpp(byte, 1), right, "right pixel of {byte:08b}");
        }
    }

    /// Each 4 bpp pixel is four framebuffer pixels wide, the left one from
    /// bits 7, 5, 3 and 1 and the right one from bits 6, 4, 2 and 0.
    #[test]
    fn four_bpp_renders_each_pixel_four_wide() {
        let mut ram = vec![0u8; 8];
        ram[0] = 0b10000001;            // left: logical 8, right: logical 1
        let mut palette = [(0, 0, 0); 16];
        palette[8] = (255, 0, 0);
        palette[1] = (0, 255, 0);
        let mut fb = vec![0u8; 8 * 8 * 4];

        render_4bpp(&ram, &mut fb, 1, 8, 0..8, &palette, 8);

        for x in 0..4 {
            assert_eq!(read_pixel(&fb, 8, x, 0), (255, 0, 0), "left pixel, x {x}");
        }
        for x in 4..8 {
            assert_eq!(read_pixel(&fb, 8, x, 0), (0, 255, 0), "right pixel, x {x}");
        }
    }

    /// Each cell's byte is its own at 4 bpp: cell 0's $80 is logical 8 in
    /// its left pixel, cell 1's $40 logical 8 in its right pixel.
    #[test]
    fn four_bpp_adjacent_cells_render_horizontally() {
        let mut ram = vec![0u8; 16];      // 2 cells, 1 row
        ram[0] = 0x80;
        ram[8] = 0x40;
        let mut palette = [(0, 0, 0); 16];
        palette[8] = (255, 0, 0);
        let mut fb = vec![0u8; 16 * 8 * 4];

        render_4bpp(&ram, &mut fb, 2, 8, 0..8, &palette, 16);

        for x in 0..4   { assert_eq!(read_pixel(&fb, 16, x, 0), (255, 0, 0), "x {x}"); }
        for x in 4..12  { assert_eq!(read_pixel(&fb, 16, x, 0), (0, 0, 0),   "x {x}"); }
        for x in 12..16 { assert_eq!(read_pixel(&fb, 16, x, 0), (255, 0, 0), "x {x}"); }
    }

    #[test]
    fn four_bpp_draws_only_the_lines_requested() {
        let ram = vec![0xFFu8; 8];
        let mut palette = [(0, 0, 0); 16];
        palette[15] = (255, 255, 255);
        let mut fb = vec![0u8; 8 * 3 * 4];

        render_4bpp(&ram, &mut fb, 1, 8, 1..2, &palette, 8);

        for x in 0..8 {
            assert_eq!(read_pixel(&fb, 8, x, 1), (255, 255, 255), "line 1, x {x}");
        }
        assert!(fb[0..32].iter().all(|&b| b == 0), "line 0 was drawn");
        assert!(fb[64..96].iter().all(|&b| b == 0), "line 2 was drawn");
    }

    #[test]
    fn four_bpp_stops_at_the_end_of_a_short_screen() {
        // Half a cell: passes if the call returns instead of panicking.
        let ram = vec![0xFFu8; 4];
        let palette = [(0, 0, 0); 16];
        let mut fb = vec![0u8; 8 * 8 * 4];
        render_4bpp(&ram, &mut fb, 1, 8, 0..8, &palette, 8);
    }

    #[test]
    fn four_bpp_pitch_ten_leaves_a_gap() {
        // $80: logical 8 in a byte's left pixel.
        let mut ram = vec![0u8; 16];
        ram[7]  = 0x80;
        ram[8]  = 0x80;
        ram[14] = 0x80;
        let mut palette = [(0, 0, 0); 16];
        palette[8] = (255, 0, 0);
        let mut fb = vec![0u8; 8 * 20 * 4];

        render_4bpp(&ram, &mut fb, 1, 10, 0..20, &palette, 8);

        let red = (255, 0, 0);
        let black = (0, 0, 0);
        assert_eq!(read_pixel(&fb, 8, 0, 7),  red,   "row 0, line 7");
        assert_eq!(read_pixel(&fb, 8, 0, 8),  black, "the gap, line 8");
        assert_eq!(read_pixel(&fb, 8, 0, 9),  black, "the gap, line 9");
        assert_eq!(read_pixel(&fb, 8, 0, 10), red,   "row 1, line 0");
        assert_eq!(read_pixel(&fb, 8, 0, 14), black, "row 1, line 4");
        assert_eq!(read_pixel(&fb, 8, 0, 16), red,   "row 1, line 6");
    }
}

mod bitmap_cursor_tests {
    use super::*;
    use crate::bbc_bus::BitmapCursor;
    use crate::video_modes_bitmap::draw_cursor;
    use chip6502_core::Bus;

    /// Write CRTC register `r` through SHEILA, as the OS does.
    fn crtc(bus: &mut BbcBus, r: u8, value: u8) {
        bus.memory_write(0xFE00, r);
        bus.memory_write(0xFE01, value);
    }

    /// Proves the cursor's cell is R14/R15 minus R12/R13, even when the
    /// cursor's address has run past $7FFF. The values are the ones the OS
    /// wrote in Mode 4 after 40 lines of PRINT: start $6340, cursor $8A08,
    /// which is row 31, column 1.
    #[test]
    fn bitmap_cursor_counts_from_the_start_past_the_wrap() {
        let mut bus = BbcBus::new();
        bus.memory_write(0xFE20, 0x88);                      // Mode 4: a 1-byte cursor
        crtc(&mut bus, 1, 40);    crtc(&mut bus, 6, 32);
        crtc(&mut bus, 10, 0x67); crtc(&mut bus, 11, 0x08);  // cursor lines 7 to 8
        crtc(&mut bus, 12, 0x0C); crtc(&mut bus, 13, 0x68);  // $6340 / 8
        crtc(&mut bus, 14, 0x11); crtc(&mut bus, 15, 0x41);  // $8A08 / 8

        let c = bus.bitmap_cursor().expect("the cursor is on");
        assert_eq!((c.col, c.row, c.width), (1, 31, 1));
        assert_eq!((c.first_line, c.last_line), (7, 8));
    }

    #[test]
    fn bitmap_cursor_width_and_off_settings() {
        /// A bus with the CRTC as above, but 80 cells a row and the cursor
        /// at the screen start, and the Video ULA's control byte `control`.
        fn bus_with(control: u8, r10: u8) -> BbcBus {
            let mut bus = BbcBus::new();
            bus.memory_write(0xFE20, control);
            crtc(&mut bus, 1, 80);    crtc(&mut bus, 6, 32);
            crtc(&mut bus, 10, r10);  crtc(&mut bus, 11, 0x08);
            crtc(&mut bus, 12, 0x06); crtc(&mut bus, 13, 0x00);
            crtc(&mut bus, 14, 0x06); crtc(&mut bus, 15, 0x00);
            bus
        }

        for (control, width) in [(0x9Cu8, 1usize), (0xD8, 2), (0xF4, 4)] {
            let c = bus_with(control, 0x67).bitmap_cursor().expect("the cursor is on");
            assert_eq!(c.width, width, "control byte ${control:02X}");
            assert!(bus_with(control & 0x1F, 0x67).bitmap_cursor().is_none(),
                    "control byte ${control:02X} with bits 7-5 clear");
        }
        // R10 bits 6-5 at %01: no cursor.
        assert!(bus_with(0x9C, 0x27).bitmap_cursor().is_none());
    }

    #[test]
    fn draw_cursor_inverts_its_lines_only() {
        let cursor = BitmapCursor { col: 1, row: 0, width: 1, first_line: 7, last_line: 8 };
        let mut fb = vec![0u8; 24 * 16 * 4];
        for px in fb.chunks_exact_mut(4) { px[3] = 0xFF; }

        draw_cursor(&mut fb, 24, 8, &cursor);

        for y in 0..16 {
            for x in 0..24 {
                let i = (y * 24 + x) * 4;
                let lit = y == 7 && (8..16).contains(&x);
                let want = if lit { 255 } else { 0 };
                assert_eq!((fb[i], fb[i + 1], fb[i + 2]), (want, want, want), "x {x}, y {y}");
            }
        }
    }
}

/// Build 21, Stage 1: a frame drawn in bands. The framebuffer is 640 by
/// 256, the most lines a bitmap picture has, so a write past line 255
/// runs off its end and panics.
mod bitmap_frame_tests {
    use super::*;
    use crate::video_modes_bitmap::{Band, bands_from_bus, bands_from_changes, render_bitmap_frame};
    use crate::DisplayChange;
    use chip6502_core::Bus;

    const W: usize = 640;
    const H: usize = 256;
    const BLACK: (u8, u8, u8) = (0, 0, 0);
    const WHITE: (u8, u8, u8) = (255, 255, 255);
    const RED:   (u8, u8, u8) = (255, 0, 0);
    const GREEN: (u8, u8, u8) = (0, 255, 0);
    const BLUE:  (u8, u8, u8) = (0, 0, 255);
    const YELLOW: (u8, u8, u8) = (255, 255, 0);

    /// Write CRTC register `r` through SHEILA, as the OS does.
    fn crtc(bus: &mut BbcBus, r: u8, value: u8) {
        bus.memory_write(0xFE00, r);
        bus.memory_write(0xFE01, value);
    }

    /// A bus set up as Mode 4 with `cells` cells a row, `rows` rows and a
    /// row pitch of `pitch` lines, the screen starting at `$5800` and
    /// wrapping to it, logical color 0 black and 1 white.
    fn mode4_bus(cells: u8, rows: u8, pitch: u8) -> BbcBus {
        let mut bus = BbcBus::new();
        bus.memory_write(0xFE20, 0x88);          // Mode 4's control byte
        bus.via_system.ic32 |= 0x30;             // IC32 outputs 4 and 5: wrap to $5800
        crtc(&mut bus, 1, cells);
        crtc(&mut bus, 6, rows);
        crtc(&mut bus, 9, pitch - 1);
        crtc(&mut bus, 12, 0x0B);                // $5800 / 8 = $0B00
        crtc(&mut bus, 13, 0x00);
        bus.memory_write(0xFE21, 0x07);          // slot 0: black (0 ^ 7)
        bus.memory_write(0xFE21, 0xF0);          // slot 15: white (7 ^ 7)
        bus
    }

    /// Put the cursor on cell `cell` of the picture, lines 7 to 8 of its row.
    fn cursor_on(bus: &mut BbcBus, cell: u16) {
        crtc(bus, 10, 0x67);
        crtc(bus, 11, 0x08);
        let [hi, lo] = (0x0B00 + cell).to_be_bytes();
        crtc(bus, 14, hi);
        crtc(bus, 15, lo);
    }

    /// A band from `first_line` at `bpp`, black but for the colors listed
    /// by logical color.
    fn band(first_line: usize, bpp: u8, colors: &[(usize, (u8, u8, u8))]) -> Band {
        let mut palette = [BLACK; 16];
        for &(logical, rgb) in colors { palette[logical] = rgb; }
        Band { first_line, bpp, palette }
    }

    /// A one-bit band: logical color 1 white.
    fn one_bit_band(first_line: usize) -> Band { band(first_line, 1, &[(1, WHITE)]) }

    /// A two-bit band: logical color 2 red.
    fn two_bit_band(first_line: usize) -> Band { band(first_line, 2, &[(2, RED)]) }

    fn new_fb() -> Vec<u8> { vec![0u8; W * H * 4] }

    fn px(fb: &[u8], x: usize, y: usize) -> (u8, u8, u8) {
        let i = (y * W + x) * 4;
        (fb[i], fb[i + 1], fb[i + 2])
    }

    /// The address of byte `line` (0-7) of cell `cell` in row `row`, for a
    /// 40-cell picture from `$5800`.
    fn addr(row: u16, cell: u16, line: u16) -> u16 {
        0x5800 + row * 320 + cell * 8 + line
    }

    fn draw(bus: &BbcBus, bands: &[Band], cursor_lit: bool) -> Vec<u8> {
        let mut fb = new_fb();
        render_bitmap_frame(bus, bands, &mut fb, W, cursor_lit);
        fb
    }

    #[test]
    fn bands_from_bus_gives_one_band_from_the_bus() {
        let mut bus = mode4_bus(40, 32, 8);
        bus.memory_write(0xFE21, 0x03);          // slot 0: blue (4 ^ 7)
        let bands = bands_from_bus(&bus, true);
        assert_eq!(bands.len(), 1);
        assert_eq!(bands[0].first_line, 0);
        assert_eq!(bands[0].bpp, 1);
        assert_eq!(bands[0].palette[0], BLUE);
        assert_eq!(bands[0].palette[1], WHITE);
        assert!(bands[0].palette[2..].iter().all(|&c| c == BLACK));
    }

    #[test]
    fn frame_takes_one_byte_per_cell_per_line() {
        let mut bus = mode4_bus(40, 32, 8);
        bus.memory_write(addr(0, 0, 3), 0x80);   // cell 0, line 3: leftmost pixel
        bus.memory_write(addr(0, 1, 0), 0x01);   // cell 1, line 0: rightmost pixel
        let fb = draw(&bus, &[one_bit_band(0)], false);
        assert_eq!(px(&fb, 0, 3), WHITE);
        assert_eq!(px(&fb, 0, 2), BLACK);
        assert_eq!(px(&fb, 15, 0), WHITE);
        assert_eq!(px(&fb, 8, 0), BLACK);
    }

    #[test]
    fn frame_spaces_rows_by_the_pitch_at_every_depth() {
        let mut bus = mode4_bus(40, 25, 10);
        bus.memory_write(addr(1, 0, 6), 0x80);   // row 1, line 6
        for (bpp, logical) in [(1u8, 1usize), (2, 2), (4, 8)] {
            let fb = draw(&bus, &[band(0, bpp, &[(logical, RED)])], false);
            assert_eq!(px(&fb, 0, 16), RED, "{bpp} bpp: row 1's line 6 on line 16");
            assert_eq!(px(&fb, 0, 14), BLACK, "{bpp} bpp");
        }
    }

    #[test]
    fn frame_clamps_more_than_eighty_cells() {
        let mut bus = mode4_bus(100, 32, 8);
        bus.memory_write(0x5800 + 79 * 8, 0x01); // cell 79, line 0: its last pixel
        let fb = draw(&bus, &[one_bit_band(0)], false);
        assert_eq!(px(&fb, 639, 0), WHITE);
        assert_eq!(px(&fb, 0, 1), BLACK, "nothing wrapped onto the next line");
    }

    #[test]
    fn frame_taller_than_256_lines_stops_at_256() {
        let mut bus = mode4_bus(40, 32, 10);     // 320 lines
        bus.memory_write(addr(25, 0, 5), 0x80);  // row 25, line 5: picture line 255
        let fb = draw(&bus, &[one_bit_band(0)], false);
        assert_eq!(px(&fb, 0, 255), WHITE);
    }

    #[test]
    fn band_starting_below_the_picture_draws_nothing() {
        let mut bus = mode4_bus(40, 32, 10);
        bus.memory_write(addr(25, 0, 5), 0x80);  // picture line 255
        let fb = draw(&bus, &[one_bit_band(0), two_bit_band(300)], false);
        assert_eq!(px(&fb, 0, 255), WHITE);
    }

    #[test]
    fn frame_clears_the_previous_picture() {
        let bus = mode4_bus(40, 32, 8);
        let mut fb = vec![0xFFu8; W * H * 4];    // white from an earlier frame
        render_bitmap_frame(&bus, &[one_bit_band(0)], &mut fb, W, false);
        assert_eq!(px(&fb, 320, 0), BLACK);
        assert_eq!(px(&fb, 639, 255), BLACK);
    }

    #[test]
    fn frame_draws_the_cursor_only_when_it_is_lit() {
        let mut bus = mode4_bus(40, 32, 8);
        cursor_on(&mut bus, 0);
        let lit = draw(&bus, &[one_bit_band(0)], true);
        assert_eq!(px(&lit, 0, 7), WHITE);
        assert_eq!(px(&lit, 7, 7), WHITE);
        assert_eq!(px(&lit, 0, 6), BLACK);
        let unlit = draw(&bus, &[one_bit_band(0)], false);
        assert_eq!(px(&unlit, 0, 7), BLACK);
    }

    #[test]
    fn frame_switches_band_partway_through_a_row() {
        let mut bus = mode4_bus(40, 32, 8);
        bus.memory_write(addr(23, 0, 4), 0x80);  // picture line 188
        bus.memory_write(addr(23, 0, 5), 0x80);  // picture line 189, line 5 of row 23
        let fb = draw(&bus, &[one_bit_band(0), two_bit_band(189)], false);
        assert_eq!(px(&fb, 0, 188), WHITE);
        assert_eq!(px(&fb, 1, 188), BLACK, "one white pixel");
        assert_eq!(px(&fb, 0, 189), RED);
        assert_eq!(px(&fb, 1, 189), RED, "a two-bit pixel is two wide");
        assert_eq!(px(&fb, 2, 189), BLACK);
    }

    #[test]
    fn band_ends_where_the_next_band_starts() {
        let mut bus = mode4_bus(40, 32, 8);
        bus.memory_write(addr(12, 0, 3), 0x80);  // picture line 99
        bus.memory_write(addr(12, 0, 4), 0x80);  // picture line 100
        let fb = draw(&bus, &[one_bit_band(0), band(100, 3, &[])], false);
        assert_eq!(px(&fb, 0, 99), WHITE);
        assert_eq!(px(&fb, 0, 100), BLACK, "the skipped band's lines are not the first band's");
    }

    #[test]
    fn band_starting_on_a_gap_line_applies_from_the_next_drawn_line() {
        let mut bus = mode4_bus(40, 25, 10);
        bus.memory_write(addr(0, 0, 7), 0x80);   // picture line 7
        bus.memory_write(addr(1, 0, 0), 0x80);   // picture line 10
        let fb = draw(&bus, &[one_bit_band(0), two_bit_band(8)], false);
        assert_eq!(px(&fb, 0, 7), WHITE);
        assert_eq!(px(&fb, 0, 10), RED);
        assert_eq!(px(&fb, 1, 10), RED);
    }

    #[test]
    fn band_of_no_known_depth_is_not_drawn() {
        let mut bus = mode4_bus(40, 32, 8);
        bus.memory_write(addr(6, 0, 2), 0x80);   // picture line 50
        bus.memory_write(addr(18, 0, 6), 0x80);  // picture line 150
        let fb = draw(&bus, &[band(0, 3, &[(1, WHITE)]), one_bit_band(100)], false);
        assert_eq!(px(&fb, 0, 50), BLACK);
        assert_eq!(px(&fb, 0, 150), WHITE);
    }

    #[test]
    fn no_bands_draws_only_the_cursor() {
        let mut bus = mode4_bus(40, 32, 8);
        cursor_on(&mut bus, 0);
        bus.memory_write(addr(0, 0, 0), 0xFF);
        let fb = draw(&bus, &[], true);
        assert_eq!(px(&fb, 0, 0), BLACK, "no picture");
        assert_eq!(px(&fb, 0, 7), WHITE, "the cursor");
    }

    #[test]
    fn frame_passes_all_four_colors_at_two_bpp() {
        let mut bus = mode4_bus(40, 32, 8);
        for (cell, byte) in [(0u16, 0x00u8), (1, 0x08), (2, 0x80), (3, 0x88)] {
            bus.memory_write(addr(0, cell, 0), byte);
        }
        let colors = [(0, BLUE), (1, RED), (2, GREEN), (3, YELLOW)];
        let fb = draw(&bus, &[band(0, 2, &colors)], false);
        assert_eq!(px(&fb, 0, 0), BLUE);
        assert_eq!(px(&fb, 8, 0), RED);
        assert_eq!(px(&fb, 16, 0), GREEN);
        assert_eq!(px(&fb, 24, 0), YELLOW);
    }

    #[test]
    fn frame_pitch_ten_leaves_a_gap() {
        let mut bus = mode4_bus(40, 25, 10);
        for line in 0..8 { bus.memory_write(addr(0, 0, line), 0xFF); }
        bus.memory_write(addr(1, 0, 0), 0xFF);
        let fb = draw(&bus, &[one_bit_band(0)], false);
        assert_eq!(px(&fb, 0, 7), WHITE);
        assert_eq!(px(&fb, 0, 8), BLACK);
        assert_eq!(px(&fb, 0, 9), BLACK);
        assert_eq!(px(&fb, 0, 10), WHITE, "the second row starts on line 10");
    }

    #[test]
    fn frame_stops_at_the_last_displayed_row() {
        let mut bus = mode4_bus(40, 20, 8);
        for a in 0x5800..0x8000u16 { bus.memory_write(a, 0xFF); }
        let fb = draw(&bus, &[one_bit_band(0)], false);
        assert_eq!(px(&fb, 0, 159), WHITE);
        assert_eq!(px(&fb, 0, 160), BLACK);
        assert_eq!(px(&fb, 0, 255), BLACK);
    }

    #[test]
    fn frame_forty_cell_mode_leaves_the_right_half_black() {
        let bus = mode4_bus(40, 32, 8);
        let fb = draw(&bus, &[band(0, 1, &[(0, BLUE), (1, WHITE)])], false);
        for y in [0, 128, 255] {
            assert_eq!(px(&fb, 0, y), BLUE);
            assert_eq!(px(&fb, 319, y), BLUE);
            assert_eq!(px(&fb, 320, y), BLACK);
            assert_eq!(px(&fb, 639, y), BLACK);
        }
    }

    #[test]
    fn lines_above_the_first_band_stay_black() {
        let mut bus = mode4_bus(40, 32, 8);
        bus.memory_write(addr(1, 0, 2), 0xFF);   // picture line 10
        bus.memory_write(addr(7, 0, 4), 0xFF);   // picture line 60
        let fb = draw(&bus, &[one_bit_band(50)], false);
        assert_eq!(px(&fb, 0, 10), BLACK);
        assert_eq!(px(&fb, 0, 60), WHITE);
    }

    #[test]
    fn frame_draws_the_last_row_at_pitch_ten() {
        let mut bus = mode4_bus(40, 25, 10);
        bus.memory_write(addr(24, 0, 0), 0x80);
        bus.memory_write(addr(24, 0, 7), 0x80);
        let fb = draw(&bus, &[one_bit_band(0)], false);
        assert_eq!(px(&fb, 0, 240), WHITE);
        assert_eq!(px(&fb, 0, 247), WHITE);
    }

    #[test]
    fn frame_draws_the_cursor_on_its_row_at_pitch_ten() {
        let mut bus = mode4_bus(40, 25, 10);
        cursor_on(&mut bus, 40);                 // row 1, cell 0
        let fb = draw(&bus, &[one_bit_band(0)], true);
        assert_eq!(px(&fb, 0, 16), BLACK);
        assert_eq!(px(&fb, 0, 17), WHITE);
        assert_eq!(px(&fb, 0, 18), WHITE);
        assert_eq!(px(&fb, 0, 19), BLACK);
    }

    #[test]
    fn frame_reads_from_the_screen_start_and_wraps_to_the_base() {
        let mut bus = mode4_bus(40, 32, 8);
        crtc(&mut bus, 12, 0x0B);                // $5940 / 8 = $0B28: one row on
        crtc(&mut bus, 13, 0x28);
        bus.memory_write(0x5940, 0x80);
        bus.memory_write(0x5800, 0x80);
        let fb = draw(&bus, &[one_bit_band(0)], false);
        assert_eq!(px(&fb, 0, 0), WHITE, "the picture's first byte is $5940");
        assert_eq!(px(&fb, 0, 248), WHITE, "its last row comes from $5800");
    }

    #[test]
    fn frame_reads_eight_bytes_a_cell_at_a_pitch_under_eight() {
        let mut bus = mode4_bus(40, 32, 4);
        bus.memory_write(0x7EC3, 0x80);          // row 31, line 3
        let fb = draw(&bus, &[one_bit_band(0)], false);
        assert_eq!(px(&fb, 0, 127), WHITE);
    }

    // Build 21, Stage 4: bands from the record of changes.

    const ONE_BPP_BITS: u8 = 0b010;   // Modes 4 and 6
    const TWO_BPP_BITS: u8 = 0b001;   // Mode 5
    const FOUR_BPP_BITS: u8 = 0b101;  // Mode 2
    const ELITE_PICTURE_TOP: usize = 38;

    /// Slots all 0 but `slot`, which holds actual color `color`.
    fn slots_with(slot: usize, color: u8) -> [u8; 16] {
        let mut slots = [0u8; 16];
        slots[slot] = color;
        slots
    }

    fn change(line: u16, mode_bits: u8, palette: [u8; 16]) -> DisplayChange {
        DisplayChange { line, mode_bits, palette }
    }

    /// The four changes measured for Elite: the panel's settings carried
    /// over, the 3D view's mode, its palette, and the panel's again. The
    /// 3D view's palette makes logical color 1 white, the panel's makes
    /// logical color 2 red.
    fn elite_changes() -> [DisplayChange; 4] {
        let view  = slots_with(15, 7);
        let panel = slots_with(8, 1);
        [
            change(0,   TWO_BPP_BITS, panel),
            change(1,   ONE_BPP_BITS, panel),
            change(2,   ONE_BPP_BITS, view),
            change(230, TWO_BPP_BITS, panel),
        ]
    }

    #[test]
    fn bands_from_changes_puts_each_change_on_its_picture_line() {
        let changes = [
            change(0,   TWO_BPP_BITS,  [0; 16]),
            change(1,   ONE_BPP_BITS,  [0; 16]),
            change(2,   FOUR_BPP_BITS, [0; 16]),
            change(230, TWO_BPP_BITS,  [0; 16]),
        ];
        let bands = bands_from_changes(&changes, ELITE_PICTURE_TOP, true);
        let lines: Vec<(usize, u8)> = bands.iter().map(|b| (b.first_line, b.bpp)).collect();
        assert_eq!(lines, [(0, 2), (0, 1), (0, 4), (192, 2)]);
    }

    #[test]
    fn bands_from_changes_reads_the_recorded_palette_at_its_depth() {
        let changes = [
            change(0,  ONE_BPP_BITS, slots_with(15, 7)),
            change(50, TWO_BPP_BITS, slots_with(8, 1)),
        ];
        let bands = bands_from_changes(&changes, 0, true);
        assert_eq!(bands[0].palette[1], WHITE, "slot 15 is logical 1 at one bit");
        assert_eq!(bands[1].palette[2], RED, "slot 8 is logical 2 at two bits");
    }

    #[test]
    fn bands_from_changes_applies_the_flash_phase() {
        let changes = [change(0, ONE_BPP_BITS, slots_with(15, 9))];   // flashing red/cyan
        assert_eq!(bands_from_changes(&changes, 0, true)[0].palette[1], RED);
        assert_eq!(bands_from_changes(&changes, 0, false)[0].palette[1], (0, 255, 255));
    }

    #[test]
    fn bands_from_changes_of_nothing_is_no_bands() {
        assert!(bands_from_changes(&[], ELITE_PICTURE_TOP, true).is_empty());
    }

    #[test]
    fn elite_changes_draw_the_split_at_the_top_of_row_24() {
        let mut bus = mode4_bus(32, 31, 8);
        // 32 cells a row: row r, line l is at $5800 + r * 256 + l
        bus.memory_write(0x5800 + 23 * 256 + 7, 0x80);   // picture line 191
        bus.memory_write(0x5800 + 24 * 256, 0x80);       // picture line 192
        let bands = bands_from_changes(&elite_changes(), ELITE_PICTURE_TOP, true);
        let fb = draw(&bus, &bands, false);
        assert_eq!(px(&fb, 0, 191), WHITE);
        assert_eq!(px(&fb, 1, 191), BLACK, "one white pixel");
        assert_eq!(px(&fb, 0, 192), RED);
        assert_eq!(px(&fb, 1, 192), RED, "a two-bit pixel is two wide");
        assert_eq!(px(&fb, 2, 192), BLACK);
    }
}

/// Build 21, Stage 2: the record of a frame's display changes, driven by
/// cycle counts alone.
mod display_change_log_tests {
    use crate::video_mode_change_log::{DisplayChange, DisplayChangeLog};

    const MODE4_BITS: u8 = 0b010;   // $88 >> 2 & 7
    const MODE5_BITS: u8 = 0b001;   // $C4 >> 2 & 7
    const ZEROS: [u8; 16] = [0; 16];

    fn entry(line: u16, mode_bits: u8, palette: [u8; 16]) -> DisplayChange {
        DisplayChange { line, mode_bits, palette }
    }

    /// A palette whose slot 0 holds `color` and the rest 0.
    fn slot0(color: u8) -> [u8; 16] {
        let mut p = ZEROS;
        p[0] = color;
        p
    }

    #[test]
    fn new_log_starts_with_a_line_zero_entry() {
        let log = DisplayChangeLog::new();
        assert_eq!(log.current, [entry(0, 0, ZEROS)]);
        assert!(log.last_frame().is_empty());
    }

    #[test]
    fn observe_without_a_change_adds_nothing() {
        let mut log = DisplayChangeLog::new();
        for cycles in (0..40_000).step_by(97) {
            log.observe(cycles, 0, &ZEROS);
        }
        assert_eq!(log.current.len(), 1);
    }

    #[test]
    fn observe_a_change_on_the_same_line_overwrites() {
        let mut log = DisplayChangeLog::new();
        log.observe(100, MODE4_BITS, &ZEROS);
        assert_eq!(log.current, [entry(0, MODE4_BITS, ZEROS)]);
    }

    #[test]
    fn observe_a_change_on_a_new_line_adds_an_entry() {
        let mut log = DisplayChangeLog::new();
        log.observe(29_312, MODE4_BITS, &ZEROS);
        assert_eq!(log.current, [entry(0, 0, ZEROS), entry(229, MODE4_BITS, ZEROS)]);
    }

    #[test]
    fn palette_writes_within_a_line_make_one_entry() {
        let mut log = DisplayChangeLog::new();
        for color in 0..16u8 {
            log.observe(29_312 + 4 * u64::from(color), 0, &slot0(color + 1));
        }
        assert_eq!(log.current, [entry(0, 0, ZEROS), entry(229, 0, slot0(16))]);
    }

    #[test]
    fn observe_a_change_on_the_next_line_adds_another() {
        let mut log = DisplayChangeLog::new();
        log.observe(29_312, MODE4_BITS, &ZEROS);
        log.observe(29_312 + 128, MODE5_BITS, &ZEROS);
        assert_eq!(log.current.len(), 3);
        assert_eq!(log.current[2], entry(230, MODE5_BITS, ZEROS));
    }

    #[test]
    fn observe_keeps_a_line_past_255() {
        let mut log = DisplayChangeLog::new();
        log.observe(38_400, MODE4_BITS, &ZEROS);
        assert_eq!(log.current[1].line, 300);
    }

    #[test]
    fn end_frame_hands_the_finished_frame_to_last() {
        let mut log = DisplayChangeLog::new();
        log.observe(29_312, MODE4_BITS, &ZEROS);
        log.observe(38_400, MODE5_BITS, &ZEROS);
        log.end_frame(MODE5_BITS, &ZEROS);
        assert_eq!(log.last_frame(), [
            entry(0, 0, ZEROS), entry(229, MODE4_BITS, ZEROS), entry(300, MODE5_BITS, ZEROS),
        ]);
    }

    #[test]
    fn end_frame_starts_the_next_frame_with_the_settings_in_force() {
        let mut log = DisplayChangeLog::new();
        log.observe(29_312, MODE4_BITS, &slot0(5));
        log.end_frame(MODE4_BITS, &slot0(5));
        assert_eq!(log.current, [entry(0, MODE4_BITS, slot0(5))]);
        log.observe(69, MODE4_BITS, &slot0(5));
        log.observe(20_000, MODE4_BITS, &slot0(5));
        assert_eq!(log.current.len(), 1);
    }

    #[test]
    fn end_frame_replaces_the_previous_last_frame() {
        let mut log = DisplayChangeLog::new();
        log.observe(29_312, MODE4_BITS, &ZEROS);
        log.end_frame(MODE4_BITS, &ZEROS);
        log.end_frame(MODE4_BITS, &ZEROS);
        assert_eq!(log.last_frame(), [entry(0, MODE4_BITS, ZEROS)]);
    }

    #[test]
    fn end_frame_reuses_the_two_buffers() {
        let mut log = DisplayChangeLog::new();
        // Grow both lists past anything the frames below add
        for _ in 0..2 {
            for line in 1..=40u16 {
                log.observe(u64::from(line) * 128, (line % 2) as u8, &ZEROS);
            }
            log.end_frame(0, &ZEROS);
        }
        let a = log.current.as_ptr();
        let b = log.last_frame().as_ptr();
        assert_ne!(a, b);
        for frame in 0..6 {
            log.observe(29_312, MODE4_BITS, &ZEROS);
            log.end_frame(0, &ZEROS);
            let expected = if frame % 2 == 0 { b } else { a };
            assert_eq!(log.current.as_ptr(), expected, "frame {frame}");
        }
    }
}

mod mode7_cursor_tests {
    use crate::bbc_bus::BbcBus;
    use chip6502_core::Bus;

    /// A bus in Mode 7 with the screen start and the cursor at the given
    /// addresses, written to R12–R15 through SHEILA as the OS encodes them:
    /// $2800 plus the offset from $7C00.
    fn bus_with(start: u16, cursor: u16) -> BbcBus {
        let mut bus = BbcBus::new();
        bus.memory_write(0xFE20, 0x02);
        let start_reg = 0x2800 + (start - 0x7C00);
        let cursor_reg = 0x2800 + (cursor - 0x7C00);
        for (reg, value) in [
            (12, (start_reg >> 8) as u8), (13, start_reg as u8),
            (14, (cursor_reg >> 8) as u8), (15, cursor_reg as u8),
        ] {
            bus.memory_write(0xFE00, reg);
            bus.memory_write(0xFE01, value);
        }
        bus
    }

    #[test]
    fn cursor_cell_at_normal_start() {
        let bus = bus_with(0x7C00, 0x7C55);
        assert_eq!(bus.screen_start(), 0x7C00);
        assert_eq!(bus.mode7_cursor_cell(), Some((5, 2)));   // 85 bytes in
    }

    #[test]
    fn cursor_cell_wraps_after_scroll() {
        let bus = bus_with(0x7FC0, 0x7C10);
        assert_eq!(bus.mode7_cursor_cell(), Some((0, 2)));   // 64 + 16 bytes
    }

    #[test]
    fn screen_start_uses_only_the_low_10_bits() {
        for (r12, r13, expected) in [(0x20, 0x00, 0x7C00), (0x23, 0xFF, 0x7FFF), (0x3C, 0x28, 0x7C28)] {
            let mut bus = BbcBus::new();
            bus.memory_write(0xFE20, 0x02);
            bus.memory_write(0xFE00, 12);
            bus.memory_write(0xFE01, r12);
            bus.memory_write(0xFE00, 13);
            bus.memory_write(0xFE01, r13);
            assert_eq!(bus.screen_start(), expected, "R12 = ${r12:02X}, R13 = ${r13:02X}");
        }
    }

    #[test]
    fn cursor_hidden_by_r10() {
        let mut bus = bus_with(0x7C00, 0x7C55);
        bus.memory_write(0xFE00, 10);
        bus.memory_write(0xFE01, 0x20);
        assert_eq!(bus.mode7_cursor_cell(), None);
    }

    #[test]
    fn cursor_in_unused_bytes_is_not_drawn() {
        let bus = bus_with(0x7C00, 0x7FE8);              // offset 1,000
        assert_eq!(bus.mode7_cursor_cell(), None);
    }
}

mod mode7_dump_tests {
    use crate::bbc_bus::BbcBus;
    use crate::mode7_dump;
    use chip6502_core::Bus;

    /// Teletext, a screen start of $7C00, "HI", $81 and $7F at $7C00, and
    /// the cursor at column 2, row 0.
    fn bus_for_dump() -> BbcBus {
        let mut bus = BbcBus::new();
        bus.memory_write(0xFE20, 0x02);
        bus.memory_write(0xFE00, 12);
        bus.memory_write(0xFE01, 0x28);
        bus.memory_write(0xFE00, 13);
        bus.memory_write(0xFE01, 0x00);
        for (i, b) in [b'H', b'I', 0x81, 0x7F].into_iter().enumerate() {
            bus.memory_write(0x7C00 + i as u16, b);
        }
        bus.memory_write(0x0318, 2);
        bus.memory_write(0x0319, 0);
        bus
    }

    #[test]
    fn dump_has_25_rows_and_the_workspace() {
        let dump = mode7_dump(&bus_for_dump());
        let lines: Vec<&str> = dump.lines().collect();
        assert_eq!(lines.len(), 34);
        assert_eq!(lines[0], "--- Mode 7 screen RAM dump @ $7C00 ---");
        assert_eq!(lines[25], format!("row 24 $7FC0: |{}|", ".".repeat(40)));
        assert_eq!(lines[33], "--- end dump ---");
        assert!(dump.ends_with('\n'));
    }

    #[test]
    fn dump_shows_printable_bytes_and_dots() {
        let dump = mode7_dump(&bus_for_dump());
        let line1 = dump.lines().nth(1).expect("screen row 0");
        assert_eq!(line1, format!("row  0 $7C00: |HI..{}|", ".".repeat(36)));
    }

    #[test]
    fn dump_reports_cursor_and_screen_start() {
        let dump = mode7_dump(&bus_for_dump());
        assert!(dump.contains("col=$02(2) row=$00(0)"), "{dump}");
        assert!(dump.contains("CRTC screen_start = $7C00"), "{dump}");
    }

    #[test]
    fn dump_does_not_log_to_sheila() {
        let mut bus = bus_for_dump();
        let _ = bus.drain_sheila_log();
        let _ = mode7_dump(&bus);
        assert_eq!(bus.drain_sheila_log().count(), 0, "the dump must not log");
    }
}

mod keyboard_tests {
    use super::*;

    #[test]
    fn char_mapping_handles_shifted_symbols() {
        use crate::bbc_key_for_char as f;
        // The two that started all this: '+' = SHIFT+';', '*' = SHIFT+':'.
        assert_eq!(f('+'), Some((5, 7, true)));
        assert_eq!(f('*'), Some((4, 8, true)));
        // Unshifted forms of those same keys.
        assert_eq!(f(';'), Some((5, 7, false)));
        assert_eq!(f(':'), Some((4, 8, false)));
        // '@' is unshifted on the BBC even though a PC types it with SHIFT.
        assert_eq!(f('@'), Some((4, 7, false)));
        // '"' is SHIFT+2; '=' is SHIFT+'-'.
        assert_eq!(f('"'), Some((3, 1, true)));
        assert_eq!(f('='), Some((1, 7, true)));
        // Plain letter/digit.
        assert_eq!(f('a'), Some((4, 1, false)));
        assert_eq!(f('A'), Some((4, 1, true)));
        assert_eq!(f('8'), Some((1, 5, false)));
        // Unmapped glyph.
        assert_eq!(f('£'), None);
    }

    #[test]
    // Proves: writing a key down then reading it back returns the same bit.
    fn key_set_and_clear() {
        let mut kb = Keyboard::new();
        kb.set(2, 3, true);
        assert!(kb.is_down(2, 3));
        kb.set(2, 3, false);
        assert!(!kb.is_down(2, 3));
    }

    #[test]
    fn any_down() {
        let mut kb = Keyboard::new();
        assert!(!kb.any_down());
        kb.set(0, 0, true);        // SHIFT
        assert!(kb.any_down(), "SHIFT, in row 0, counts");
        kb.clear_all();
        assert!(!kb.any_down());
    }

    #[test]
    fn out_of_range_ignored() {
        let mut kb = Keyboard::new();
        kb.set(10, 10, true);
        assert!(!kb.is_down(10, 10));
    }
}

mod hostfs_test_helpers {
    use chip6502_core::Bus;

    pub struct MockBus {
        memory:   Vec<u8>,           // 64 KB, indexed by u16
    }

    impl MockBus {
        pub fn new() -> Self {
            Self { memory: vec![0; 0x10000] }
        }
    }

    impl chip6502_core::Bus for MockBus {
        fn memory_read (&mut self, a: u16)         -> u8 {
            self.memory[a as usize]
        }
        fn memory_write(&mut self, a: u16, v: u8)         {
            self.memory[a as usize] = v;
        }
    }

    pub fn mock_cpu(a: u8, x: u8, y: u8) -> chip6502_core::Chip6502 {
        let mut cpu = chip6502_core::Chip6502::new();
        cpu.set_a(a);
        cpu.set_x(x);
        cpu.set_y(y);
        cpu
    }

    /// Create a temp directory (unique per call) and write one file into
    /// it. Returns the directory path — pass this as `root` to
    /// `HostFs::new`. Unique-per-call so parallel tests using the same
    /// file name don't collide.
    pub fn create_test_dir_with_file(name: &str, contents: &[u8])
        -> std::path::PathBuf {
        create_test_dir_with_files(&[(name, contents)])
    }

    pub fn create_test_dir_with_files(files: &[(&str, &[u8])]) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::SeqCst);
        // The time keeps the name new even when Windows reuses a process
        // ID; create_dir fails, rather than reuse, if the folder exists.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir()
            .join(format!("hostfs_test_{}_{}_{}", std::process::id(), nanos, seq));
        std::fs::create_dir(&dir).unwrap();
        for (name, contents) in files {
            std::fs::write(dir.join(name), contents).unwrap();
        }
        dir
    }

    pub fn write_cr_string(bus: &mut MockBus, addr: u16, s: &str) {
        for (i, b) in s.bytes().enumerate() {
            bus.memory_write(addr + i as u16, b);
        }
        bus.memory_write(addr + s.len() as u16, 0x0D);
    }

    pub fn create_test_file(contents: &[u8]) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::SeqCst);
        let tmp = std::env::temp_dir()
            .join(format!("hostfs_test_{}_{}.dat", std::process::id(), seq));
        std::fs::write(&tmp, contents).unwrap();
        tmp
    }

    /// Write an OSFILE control block for LOAD ($FF). Only the fields
    /// LOAD cares about are set; the rest stays zero (MockBus starts
    /// all-zeroed).
    pub fn write_cb(bus: &mut MockBus, cb_addr: u16, filename_addr: u16,
        load_addr: u32) {
        // Bytes 0-1: filename pointer (little-endian)
        bus.memory_write(cb_addr,     (filename_addr & 0xFF) as u8);
        bus.memory_write(cb_addr + 1, (filename_addr >> 8) as u8);
        // Bytes 2-5: load address (u32 LE)
        for (i, b) in load_addr.to_le_bytes().iter().enumerate() {
            bus.memory_write(cb_addr + 2 + i as u16, *b);
        }
    }

    /// Write an OSFILE control block for SAVE ($00).
    pub fn write_cb_for_save(bus: &mut MockBus, cb_addr: u16, filename_addr: u16,
                            start_addr: u32, end_addr: u32) {
        // Bytes 0-1: filename pointer
        bus.memory_write(cb_addr,     (filename_addr & 0xFF) as u8);
        bus.memory_write(cb_addr + 1, (filename_addr >> 8) as u8);
        // Bytes $0A-$0D: start address (u32 LE)
        for (i, b) in start_addr.to_le_bytes().iter().enumerate() {
            bus.memory_write(cb_addr + 0x0A + i as u16, *b);
        }
        // Bytes $0E-$11: end address (u32 LE)
        for (i, b) in end_addr.to_le_bytes().iter().enumerate() {
            bus.memory_write(cb_addr + 0x0E + i as u16, *b);
        }
    }
}

mod hostfs_tests_load_save {
    use super::hostfs_test_helpers::*;
    use crate::hostfs::{HostFs, normalise_to_host_path, read_filename};
    use chip6502_core::Bus;

    #[test]
    fn read_filename_drops_a_surrounding_pair_of_quotes() {
        let mut bus = MockBus::new();
        write_cr_string(&mut bus, 0x0E00, "\"FOO\"");
        assert_eq!(read_filename(&mut bus, 0x0E00), "FOO");
        write_cr_string(&mut bus, 0x0E00, "FOO");
        assert_eq!(read_filename(&mut bus, 0x0E00), "FOO");
        write_cr_string(&mut bus, 0x0E00, "\"!BOOT\"");
        assert_eq!(read_filename(&mut bus, 0x0E00), "!BOOT");
    }

    #[test]
    fn load_roundtrip() {
        let root = create_test_dir_with_file("FOO", b"\x01\x02\x03");
        let filesystem = HostFs::new(root);

        let mut bus = MockBus::new();
        // Filename "FOO\r" at $0E00
        for (i, b) in b"FOO\r".iter().enumerate() {
            bus.memory_write(0x0E00 + i as u16, *b);
        }
        // CB at $0F00 pointing at that filename, loading at $2000
        write_cb(&mut bus, 0x0F00, 0x0E00, 0x2000);

        let mut cpu = mock_cpu(0xFF, 0x00, 0x0F);   // A=$FF LOAD, X:Y=$0F00
        filesystem.handle_osfile(&mut bus, &mut cpu);

        assert_eq!(bus.memory_read(0x2000), 0x01);
        assert_eq!(bus.memory_read(0x2001), 0x02);
        assert_eq!(bus.memory_read(0x2002), 0x03);
    }

    /// Build 10, Stage 1: the low byte of the control block's exec field,
    /// offset $06, picks the address: non-zero loads at the `.inf`
    /// file's address, zero at the control block's (BASIC's `LOAD`).
    #[test]
    fn load_uses_inf_address_when_cb_asks() {
        use crate::hostfs::{inf_path, write_inf};
        let root = create_test_dir_with_file("FOO", b"\x01\x02");
        write_inf(&inf_path(&root.join("FOO")), "FOO", 0xFFFF3000, 0xFFFF3000).unwrap();
        let filesystem = HostFs::new(root);

        for (exec_low, loaded_at) in [(0xFF_u8, 0x3000_u16), (0x00, 0x2000)] {
            let mut bus = MockBus::new();
            for (i, b) in b"FOO\r".iter().enumerate() {
                bus.memory_write(0x0E00 + i as u16, *b);
            }
            write_cb(&mut bus, 0x0F00, 0x0E00, 0x2000);
            bus.memory_write(0x0F06, exec_low);

            let mut cpu = mock_cpu(0xFF, 0x00, 0x0F);   // A=$FF LOAD, X:Y=$0F00
            filesystem.handle_osfile(&mut bus, &mut cpu);
            assert_eq!(bus.memory_read(loaded_at), 0x01, "exec low byte {exec_low:#04X}");
        }
    }

    #[test]
    fn save_roundtrip() {
        // A fresh folder holding an old FOO, so the save must replace it.
        let root = create_test_dir_with_file("FOO", b"older and longer");
        let filesystem = HostFs::new(root.clone());

        let mut bus = MockBus::new();
        for (i, b) in b"FOO\r".iter().enumerate() {
            bus.memory_write(0x0E00 + i as u16, *b);
        }
        for (i, b) in [0xAA, 0xBB, 0xCC].iter().enumerate() {
            bus.memory_write(0x2000 + i as u16, *b);
        }
        write_cb_for_save(&mut bus, 0x0F00, 0x0E00, 0x2000, 0x2003);

        let mut cpu = mock_cpu(0x00, 0x00, 0x0F);   // A=$00 SAVE, X:Y=$0F00
        filesystem.handle_osfile(&mut bus, &mut cpu);

        assert_eq!(std::fs::read(root.join("FOO")).unwrap(), [0xAA, 0xBB, 0xCC]);
    }

    /// An end address below the start saves an empty file instead of
    /// underflowing in a debug build.
    #[test]
    fn save_with_end_below_start_writes_an_empty_file() {
        let root = create_test_dir_with_files(&[]);
        let filesystem = HostFs::new(root.clone());
        let mut bus = MockBus::new();
        write_cr_string(&mut bus, 0x0E00, "FOO");
        write_cb_for_save(&mut bus, 0x0F00, 0x0E00, 0x2003, 0x2000);

        let mut cpu = mock_cpu(0x00, 0x00, 0x0F);   // A=$00 SAVE, X:Y=$0F00
        filesystem.handle_osfile(&mut bus, &mut cpu);

        assert_eq!(std::fs::read(root.join("FOO")).expect("FOO saved"), b"");
    }

    #[test]
    fn load_missing_file_signals_brk_error() {
        let root = create_test_dir_with_file("EXISTS", b"");  // exists file
        let filesystem = HostFs::new(root);

        let mut bus = MockBus::new();

        // OSFILE CB: filename = "GHOST" (missing), LOAD action
        write_cr_string(&mut bus, 0x0E20, "GHOST");
        bus.memory_write(0x0E00, 0x20);   // filename ptr low
        bus.memory_write(0x0E01, 0x0E);   // filename ptr high
        let mut cpu = mock_cpu(0xFF, 0x00, 0x0E);   // A=$FF LOAD

        filesystem.handle_osfile(&mut bus, &mut cpu);

        // Assert the BRK error block is at $0100
        assert_eq!(bus.memory_read(0x0100), 0x00);      // BRK opcode
        assert_eq!(bus.memory_read(0x0101), 0xD6);      // "File not found" number
        let msg: String = (0..16)
            .map(|i| bus.memory_read(0x0102 + i) as char)
            .take_while(|&c| c != '\0')
            .collect();
        assert_eq!(msg, "File not found");
        assert_eq!(cpu.registers().pc, 0x0100);         // PC redirected to BRK
    }

    #[test]
    fn save_bad_filename_signals_brk_error() {
        let root = create_test_dir_with_files(&[]);
        let filesystem = HostFs::new(root);

        let mut bus = MockBus::new();
        write_cr_string(&mut bus, 0x0E20, "CON");   // a Windows device name
        write_cb_for_save(&mut bus, 0x0E00, 0x0E20, 0x2000, 0x2003);
        let mut cpu = mock_cpu(0x00, 0x00, 0x0E);   // A=$00 SAVE

        filesystem.handle_osfile(&mut bus, &mut cpu);

        assert_eq!(bus.memory_read(0x0100), 0x00);      // BRK opcode
        assert_eq!(bus.memory_read(0x0101), 0xCC);      // "Bad name" number
        let msg: String = (0..16)
            .map(|i| bus.memory_read(0x0102 + i) as char)
            .take_while(|&c| c != '\0')
            .collect();
        assert_eq!(msg, "Bad name");
        assert_eq!(cpu.registers().pc, 0x0100);
    }

    #[test]
    fn strips_drive_directory_prefix() {
        let root = std::path::Path::new("/tmp/hostfs");
        let p = normalise_to_host_path(root, ":0.PROG", '$').unwrap();
        assert_eq!(p, std::path::Path::new("/tmp/hostfs/PROG"));
    }

    #[test]
    fn rejects_path_traversal() {
        let root = std::path::Path::new("/tmp/hostfs");
        assert!(normalise_to_host_path(root, "../../etc/passwd", '$').is_err());
        // No "..": a guard that only looks for ".." lets this through.
        assert!(normalise_to_host_path(root, ":0./etc/passwd", '$').is_err());
    }

    #[test]
    fn case_insensitive() {
        let root = std::path::Path::new("/tmp/hostfs");
        let lower = normalise_to_host_path(root, "prog", '$').unwrap();
        let upper = normalise_to_host_path(root, "PROG", '$').unwrap();
        assert_eq!(lower, upper);
    }
    /// Build 11, Stage 1: a host I/O error other than a missing file or
    /// a name in use becomes DFS's "Disk fault", $C7 (DFS User Guide, p. 84).
    #[test]
    fn other_io_errors_become_disk_fault() {
        use crate::hostfs::signal_hostfs_error;
        use crate::hostfs_error::HostFsError;
        let mut bus = MockBus::new();
        let mut cpu = mock_cpu(0x00, 0x00, 0x00);

        let error = HostFsError::Io(std::io::Error::other("device not ready"));
        signal_hostfs_error(&mut bus, &mut cpu, &error);

        assert_eq!(bus.memory_read(0x0101), 0xC7);
        let msg: String = (0..16)
            .map(|i| bus.memory_read(0x0102 + i) as char)
            .take_while(|&c| c != '\0')
            .collect();
        assert_eq!(msg, "Disk fault");
        assert_eq!(cpu.registers().pc, 0x0100);
    }
}

mod hostfs_name_tests {
    use super::hostfs_test_helpers::*;
    use crate::hostfs::{HostFs, normalise_to_host_path, resolve_bbc_name};
    use chip6502_core::Bus;

    #[test]
    fn resolves_bbc_name_via_inf() {
        let root = create_test_dir_with_files(&[
            ("ZALAGA_", b"game"), ("ZALAGA_.inf", b"$.ZALAGA? FFFF1900 FFFF8023"),
        ]);
        assert_eq!(resolve_bbc_name(&root, "$.ZALAGA?"), root.join("ZALAGA_"));
    }

    #[test]
    fn resolves_bbc_name_falls_back_to_host_name() {
        let root = create_test_dir_with_files(&[("HELLO", b"hi")]);
        assert_eq!(resolve_bbc_name(&root, "$.HELLO"), root.join("HELLO"));
    }

    #[test]
    fn resolves_dotted_bbc_name_via_inf() {
        let root = create_test_dir_with_files(&[
            ("SABRE.W", b"game"), ("SABRE.W.inf", b"$.SABRE.W FFFF1900 FFFF8023"),
        ]);
        assert_eq!(resolve_bbc_name(&root, "$.SABRE.W"), root.join("SABRE.W"));
    }

    #[test]
    fn resolves_the_same_name_in_two_directories() {
        let root = create_test_dir_with_files(&[
            ("T", b"dollar"), ("T.inf", b"$.T FFFF1900 FFFF8023"),
            ("S.T", b"ess"),  ("S.T.inf", b"S.T FFFF1900 FFFF8023"),
        ]);
        assert_eq!(resolve_bbc_name(&root, "$.T"), root.join("T"));
        assert_eq!(resolve_bbc_name(&root, "S.T"), root.join("S.T"));
    }

    #[test]
    fn normalise_finds_a_bbc_name_in_any_case() {
        let root = create_test_dir_with_files(&[
            ("ZALAGA_", b"game"), ("ZALAGA_.inf", b"$.ZALAGA? FFFF1900 FFFF8023"),
        ]);
        assert_eq!(normalise_to_host_path(&root, "zalaga?", '$').unwrap(),
                   root.join("ZALAGA_"));
        assert_eq!(normalise_to_host_path(&root, ":0.$.ZALAGA?", 'S').unwrap(),
                   root.join("ZALAGA_"));
    }

    /// Proves the ways of writing a DFS name meet in one form: the
    /// drive is dropped, the current directory is added when the name
    /// has none, and a dot is a directory only as the second character.
    #[test]
    fn canonical_bbc_name_gives_one_form() {
        use crate::hostfs::canonical_bbc_name;
        for (name, dir, expected) in [
            ("T",       '$', "$.T"),
            ("s.t",     '$', "S.T"),
            (":0.S.T",  '$', "S.T"),
            ("SABRE.W", '$', "$.SABRE.W"),   // a dotted name, not directory S
            ("T",       'S', "S.T"),         // after *DIR S
            ("$.T",     'S', "$.T"),         // an explicit directory wins
        ] {
            assert_eq!(canonical_bbc_name(name, dir), expected,
                       "for {name:?} in {dir}");
        }
    }

    /// SAVE `name` from one byte, `value`, at $2000.
    fn save_one_byte(filesystem: &HostFs, name: &str, value: u8) {
        let mut bus = MockBus::new();
        write_cr_string(&mut bus, 0x0E00, name);
        bus.memory_write(0x2000, value);
        write_cb_for_save(&mut bus, 0x0F00, 0x0E00, 0x2000, 0x2001);
        let mut cpu = mock_cpu(0x00, 0x00, 0x0F);   // A=$00 SAVE, X:Y=$0F00
        filesystem.handle_osfile(&mut bus, &mut cpu);
    }

    /// Proves `S.T` and `W.T` are two files, each with its directory in
    /// its `.inf`. Before directories, both were saved as `T`.
    #[test]
    fn save_in_two_directories_keeps_two_files() {
        let root = create_test_dir_with_files(&[]);
        let filesystem = HostFs::new(root.clone());
        save_one_byte(&filesystem, "S.T", 0xAA);
        save_one_byte(&filesystem, "W.T", 0xBB);

        assert_eq!(std::fs::read(root.join("S.T")).unwrap(), vec![0xAA]);
        assert_eq!(std::fs::read(root.join("W.T")).unwrap(), vec![0xBB]);
        let inf = std::fs::read_to_string(root.join("S.T.inf")).unwrap();
        assert!(inf.starts_with("S.T "), "the .inf keeps the directory: {inf:?}");
    }

    #[test]
    fn host_file_name_keeps_directories_apart() {
        use crate::hostfs::host_file_name;
        assert_eq!(host_file_name("$.T"), "T");
        assert_eq!(host_file_name("S.T"), "S.T");
        assert_eq!(host_file_name("$.ZALAGA?"), "ZALAGA_");
    }

    #[test]
    fn save_records_the_bbc_name_not_the_host_name() {
        let root = create_test_dir_with_files(&[]);
        let filesystem = HostFs::new(root.clone());
        save_one_byte(&filesystem, "ZALAGA?", 0xCC);
        let inf = std::fs::read_to_string(root.join("ZALAGA_.inf")).unwrap();
        assert!(inf.starts_with("$.ZALAGA? "), "{inf:?}");
        assert_eq!(normalise_to_host_path(&root, "ZALAGA?", '$').unwrap(),
                   root.join("ZALAGA_"));
    }
}

mod hostfs_tests_channel {
    use super::hostfs_test_helpers::*;
    use crate::hostfs::{read_inf_load_exec, write_inf};
    use crate::hostfs_channel::{ChannelTable, OpenMode};

    #[test]
    fn open_channel_read_byte_advances_pos() {
        let mut chans = ChannelTable::new();
        let id = chans.open(create_test_file(b"AB"), OpenMode::Input).unwrap();
        let c = chans.get(id).unwrap();
        assert_eq!(c.get_pos(), 0);
        assert_eq!(c.read_byte().unwrap(), Some(b'A'));
        assert_eq!(c.get_pos(), 1);
        assert_eq!(c.read_byte().unwrap(), Some(b'B'));
        assert_eq!(c.get_pos(), 2);
        assert_eq!(c.read_byte().unwrap(), None, "the end is Ok(None)");
        assert_eq!(c.get_pos(), 2);
    }

    #[test]
    fn open_channel_set_pos_jumps_cursor() {
        let mut chans = ChannelTable::new();
        let id = chans.open(create_test_file(b"HELLO"), OpenMode::Input).unwrap();
        let c = chans.get(id).unwrap();
        c.set_pos(3);
        assert_eq!(c.read_byte().unwrap(), Some(b'L'));
        assert_eq!(c.read_byte().unwrap(), Some(b'O'));
        assert_eq!(c.read_byte().unwrap(), None);
    }

    #[test]
    fn open_channel_len_returns_file_size() {
        let mut chans = ChannelTable::new();
        let id = chans.open(create_test_file(b"12345"), OpenMode::Input).unwrap();
        let c = chans.get(id).unwrap();
        assert_eq!(c.len().unwrap(), 5);
    }

    #[test]
    fn channel_table_close_drops_channel() {
        let mut chans = ChannelTable::new();
        let id = chans.open(create_test_file(b""), OpenMode::Input).unwrap();
        assert!(chans.get(id).is_some());
        chans.close(id);
        assert!(chans.get(id).is_none());
        assert!(chans.is_empty());
    }

    #[test]
    fn inf_roundtrip() {
        let tmp = create_test_file(b"");
        write_inf(tmp.as_path(), "PROG", 0xFFFF1900, 0xFFFF8023).unwrap();
        assert_eq!(
            read_inf_load_exec(&tmp),
            Some((0xFFFF1900, 0xFFFF8023))
        );
    }
    /// Build 10, Stage 1: the sidecar's name adds `.inf` to the whole
    /// name, so a name with a dot keeps it.
    #[test]
    fn inf_path_keeps_dots() {
        use crate::hostfs::inf_path;
        let sidecar = inf_path(std::path::Path::new("SABRE.W"));
        assert_eq!(sidecar, std::path::PathBuf::from("SABRE.W.inf"));
    }
}

mod hostfs_handler_tests {
    use super::hostfs_test_helpers::*;
    use crate::hostfs::{DispatchResult, HostFs};
    use crate::hostfs::{read_u32_zp, write_u32_zp};
    use crate::hostfs_channel::OpenMode;
    use crate::hostfs_oscli::{normalise_star_command, print_via_oswrch};
    use chip6502_core::{Bus, StatusFlag};

    #[test]
    fn osfind_open_returns_channel_id_then_close_frees_it() {
        let root = create_test_dir_with_file("FOO", b"AB");
        let mut filesystem = HostFs::new(root);
        let mut bus = MockBus::new();

        // OSFIND open input "FOO": A=$40, X:Y = filename address
        write_cr_string(&mut bus, 0x0E00, "FOO");
        let mut cpu = mock_cpu(0x40, 0x00, 0x0E);
        filesystem.handle_osfind(&mut bus, &mut cpu);
        let ch = cpu.registers().a;
        assert_ne!(ch, 0, "open should return a non-zero channel ID");

        // OSFIND close: A=$00, Y = channel
        let mut cpu = mock_cpu(0x00, 0x00, ch);
        filesystem.handle_osfind(&mut bus, &mut cpu);
        assert!(filesystem.channels.is_empty());
    }

    #[test]
    fn osfind_open_missing_file_returns_zero() {
        let root = create_test_dir_with_files(&[]);
        let mut filesystem = HostFs::new(root);
        let mut bus = MockBus::new();
        write_cr_string(&mut bus, 0x0E00, "GHOST");
        let mut cpu = mock_cpu(0x40, 0x00, 0x0E);
        filesystem.handle_osfind(&mut bus, &mut cpu);
        assert_eq!(cpu.registers().a, 0, "OPENIN of a missing file returns 0");
    }

    /// `OPENIN` of a missing file reports it through A alone, not as an
    /// error: BASIC's `OPENIN` gives 0 and the program goes on (Build 11).
    #[test]
    fn osfind_missing_file_still_returns_zero_without_error() {
        let mut filesystem = HostFs::new(create_test_dir_with_files(&[]));
        let mut bus = MockBus::new();
        write_cr_string(&mut bus, 0x0E00, "GHOST");
        let mut cpu = mock_cpu(0x40, 0x00, 0x0E);
        let r = filesystem.handle_osfind(&mut bus, &mut cpu);
        assert!(matches!(r, DispatchResult::Handled));
        assert_eq!(cpu.registers().a, 0);
        assert_ne!(cpu.registers().pc, 0x0100, "no error block");
    }

    /// An action OSFIND does not know returns A = 0 and leaves carry
    /// alone: OSFIND reports through A only.
    #[test]
    fn osfind_unknown_action_returns_zero_and_keeps_carry() {
        let mut filesystem = HostFs::new(create_test_dir_with_file("F", b""));
        let mut bus = MockBus::new();
        write_cr_string(&mut bus, 0x0E00, "F");
        let mut cpu = mock_cpu(0x55, 0x00, 0x0E);
        cpu.set_flag(StatusFlag::Carry, true);
        filesystem.handle_osfind(&mut bus, &mut cpu);
        assert_eq!(cpu.registers().a, 0);
        assert!(cpu.get_flag(StatusFlag::Carry));
    }

    /// Build 10, Stage 3: closing a channel clears the OS's `*EXEC` and
    /// `*SPOOL` channel variables at $0256 and $0257 when they name it.
    #[test]
    fn close_clears_exec_and_spool_handles() {
        let mut filesystem = HostFs::new(create_test_dir_with_file("FOO", b"AB"));
        let mut bus   = MockBus::new();

        write_cr_string(&mut bus, 0x0E00, "FOO");
        let mut cpu = mock_cpu(0x40, 0x00, 0x0E);
        filesystem.handle_osfind(&mut bus, &mut cpu);
        let ch = cpu.registers().a;
        assert_ne!(ch, 0, "open should return a channel");
        bus.memory_write(0x0256, ch);       // *EXEC reads from this channel
        bus.memory_write(0x0257, ch);       // *SPOOL writes to it

        let mut cpu = mock_cpu(0x00, 0x00, ch);
        filesystem.handle_osfind(&mut bus, &mut cpu);
        assert_eq!(bus.memory_read(0x0256), 0);
        assert_eq!(bus.memory_read(0x0257), 0);
    }

    #[test]
    fn osbget_returns_bytes_then_eof() {
        let root = create_test_dir_with_file("F", b"AB");
        let mut filesystem = HostFs::new(root.clone());
        let mut bus = MockBus::new();
        let ch = filesystem.channels.open(root.join("F"), OpenMode::Input).unwrap();

        let mut cpu = mock_cpu(0x00, 0x00, ch);
        cpu.set_flag(StatusFlag::Carry, true);
        filesystem.handle_osbget(&mut bus, &mut cpu);
        assert_eq!(cpu.registers().a, b'A');
        assert!(!cpu.get_flag(StatusFlag::Carry));

        cpu.set_flag(StatusFlag::Carry, true);
        filesystem.handle_osbget(&mut bus, &mut cpu);
        assert_eq!(cpu.registers().a, b'B');
        assert!(!cpu.get_flag(StatusFlag::Carry));

        filesystem.handle_osbget(&mut bus, &mut cpu);
        assert_eq!(cpu.registers().a, 0xFE, "end of file");
        assert!(cpu.get_flag(StatusFlag::Carry));
    }

    #[test]
    fn osbput_extends_file_and_clears_carry() {
        let root = create_test_dir_with_file("F", b"");
        let mut filesystem = HostFs::new(root.clone());
        let mut bus = MockBus::new();
        let ch = filesystem.channels.open(root.join("F"), OpenMode::Output).unwrap();

        for byte in [b'X', b'Y', b'Z'] {
            let mut cpu = mock_cpu(byte, 0x00, ch);
            cpu.set_flag(StatusFlag::Carry, true);
            filesystem.handle_osbput(&mut bus, &mut cpu);
            assert!(!cpu.get_flag(StatusFlag::Carry), "a write that worked clears carry");
        }
        filesystem.channels.close(ch);
        assert_eq!(std::fs::read(root.join("F")).unwrap(), b"XYZ");
    }

    #[test]
    fn osargs_ptr_write_then_read_roundtrips() {
        let root = create_test_dir_with_file("F", b"0123456789");
        let mut filesystem = HostFs::new(root.clone());
        let mut bus = MockBus::new();
        let ch = filesystem.channels.open(root.join("F"), OpenMode::Input).unwrap();

        write_u32_zp(&mut bus, 0x70, 5);
        let mut cpu = mock_cpu(0x01, 0x70, ch);      // PTR#C=5
        filesystem.handle_osargs(&mut bus, &mut cpu);

        write_u32_zp(&mut bus, 0x70, 0);             // so the read must write it
        let mut cpu = mock_cpu(0x00, 0x70, ch);      // PTR#C
        filesystem.handle_osargs(&mut bus, &mut cpu);
        assert_eq!(read_u32_zp(&mut bus, 0x70), 5);
    }

    #[test]
    fn osargs_ext_returns_file_length() {
        let root = create_test_dir_with_file("F", b"0123456789");
        let mut filesystem = HostFs::new(root.clone());
        let mut bus = MockBus::new();
        let ch = filesystem.channels.open(root.join("F"), OpenMode::Input).unwrap();

        let mut cpu = mock_cpu(0x02, 0x70, ch);      // EXT#C
        filesystem.handle_osargs(&mut bus, &mut cpu);
        assert_eq!(read_u32_zp(&mut bus, 0x70), 10);
    }

    #[test]
    fn fscv_eof_reports_end_of_file_in_x() {
        let root = create_test_dir_with_file("F", b"AB");
        let mut filesystem = HostFs::new(root.clone());
        let mut bus = MockBus::new();
        let ch = filesystem.channels.open(root.join("F"), OpenMode::Input).unwrap();

        // The registers OSBYTE &7F leaves: A = 1, X = the channel.
        let mut cpu = mock_cpu(0x01, ch, 0x00);
        assert!(matches!(filesystem.handle_fscv_eof(&mut cpu), DispatchResult::Handled));
        assert_eq!(cpu.registers().x, 0, "not at the end yet");

        let mut reader = mock_cpu(0x00, 0x00, ch);
        filesystem.handle_osbget(&mut bus, &mut reader);
        filesystem.handle_osbget(&mut bus, &mut reader);

        let mut cpu = mock_cpu(0x01, ch, 0x00);
        assert!(matches!(filesystem.handle_fscv_eof(&mut cpu), DispatchResult::Handled));
        assert_ne!(cpu.registers().x, 0, "at the end");

        let mut cpu = mock_cpu(0x01, 0x42, 0x00);    // a channel that is not open
        assert!(matches!(filesystem.handle_fscv_eof(&mut cpu), DispatchResult::PassThrough));
    }

    // The error block at $0100: BRK, the number, the message, a zero.
    fn error_block(bus: &mut MockBus) -> (u8, u8, String) {
        let msg: String = (0..32)
            .map(|i| bus.memory_read(0x0102 + i) as char)
            .take_while(|&c| c != '\0')
            .collect();
        (bus.memory_read(0x0100), bus.memory_read(0x0101), msg)
    }

    /// Proves the command-line rewriting rules: abbreviations expand by
    /// first match in KNOWN_VERBS and need their trailing dot, a verb
    /// glued to its argument gets a space, unknown verbs are left alone,
    /// and `*.` is *CAT, not the first verb in the list.
    #[test]
    fn normalise_star_command_expands_and_separates() {
        for (typed, expected) in [
            ("R.ZALAGA",   "RUN ZALAGA"),
            ("RU. ZALAGA", "RUN ZALAGA"),
            ("RUN\"FOO\"", "RUN \"FOO\""),
            ("RE.A B",     "RENAME A B"),
            ("DEL.GAME",   "DELETE GAME"),
            ("L.FOO",      "LOAD FOO"),     // not LIB: the OS loads it
            ("DEL GAME",   "DEL GAME"),     // no dot: not an abbreviation
            ("FX.1",       "FX .1"),        // not a HostFS verb: the dot stays
                                            // (the OS reads the original line)
            (".",          "CAT"),          // *. is *CAT, not *RUN
            ("MO.X",       "MOUNT X"),
        ] {
            assert_eq!(normalise_star_command(typed), expected, "for {typed:?}");
        }
    }

    #[test]
    fn oscli_fx_returns_passthrough_untouched_state() {
        let mut filesystem = HostFs::new(std::env::temp_dir());
        let mut bus = MockBus::new();
        write_cr_string(&mut bus, 0x0100, "FX 200,3");
        let mut cpu = mock_cpu(0xAA, 0x00, 0x01);
        let r = filesystem.handle_oscli(&mut bus, &mut cpu);
        assert!(matches!(r, DispatchResult::PassThrough));
        assert_eq!(cpu.registers().a, 0xAA, "A is untouched");
    }

    #[test]
    fn star_run_loads_the_file_and_jumps_to_it() {
        let root = create_test_dir_with_files(&[
            ("GAME", &[0xEA, 0x60]),
            ("GAME.inf", b"$.GAME 00002000 00002001"),
        ]);
        let mut filesystem = HostFs::new(root);
        for line in ["RUN GAME", "RUN \"GAME\""] {
            let mut bus = MockBus::new();
            write_cr_string(&mut bus, 0x0700, line);
            let mut cpu = mock_cpu(0x00, 0x00, 0x07);
            let r = filesystem.handle_oscli(&mut bus, &mut cpu);
            assert!(matches!(r, DispatchResult::Redirected), "for {line:?}");
            assert_eq!(bus.memory_read(0x2000), 0xEA, "for {line:?}");
            assert_eq!(cpu.registers().pc, 0x2001, "for {line:?}");
        }
    }

    #[test]
    fn rename_onto_an_existing_name_raises_exists() {
        let root = create_test_dir_with_files(&[("A", b"first"), ("B", b"second")]);
        let mut filesystem = HostFs::new(root.clone());
        let mut bus = MockBus::new();
        write_cr_string(&mut bus, 0x0700, "RENAME A B");
        let mut cpu = mock_cpu(0x00, 0x00, 0x07);
        let r = filesystem.handle_oscli(&mut bus, &mut cpu);
        assert!(matches!(r, DispatchResult::Redirected));
        assert_eq!(error_block(&mut bus), (0x00, 0xC4, "Exists".to_string()));
        assert_eq!(std::fs::read(root.join("A")).unwrap(), b"first");
        assert_eq!(std::fs::read(root.join("B")).unwrap(), b"second");
    }

    #[test]
    fn oscli_cat_returns_handled() {
        let mut filesystem = HostFs::new(create_test_dir_with_file("PROG", &[]));
        let mut bus = MockBus::new();
        write_cr_string(&mut bus, 0x0100, "CAT");
        let mut cpu = mock_cpu(0x00, 0x00, 0x01);
        let r = filesystem.handle_oscli(&mut bus, &mut cpu);
        assert!(matches!(r, DispatchResult::Handled | DispatchResult::Redirected));
    }

    /// `*.`, short for `*CAT`, is carried out by HostFS, not passed on.
    #[test]
    fn oscli_dot_returns_handled() {
        let mut filesystem = HostFs::new(create_test_dir_with_file("PROG", &[]));
        let mut bus = MockBus::new();
        write_cr_string(&mut bus, 0x0100, ".");
        let mut cpu = mock_cpu(0x00, 0x00, 0x01);
        let r = filesystem.handle_oscli(&mut bus, &mut cpu);
        assert!(matches!(r, DispatchResult::Handled | DispatchResult::Redirected));
    }

    #[test]
    fn trampoline_setup_writes_code_and_string_and_pc() {
        let mut bus = MockBus::new();
        let mut cpu = mock_cpu(0, 0, 0);
        print_via_oswrch(&mut bus, &mut cpu, "AB");
        assert_eq!(bus.memory_read(0x0900), b'A');
        assert_eq!(bus.memory_read(0x0901), b'B');
        assert_eq!(bus.memory_read(0x0902), 0x00);
        assert_eq!(bus.memory_read(0x0A00), 0xA0, "LDY #$00");
        assert_eq!(bus.memory_read(0x0A0D), 0x60, "RTS");
        assert_eq!(cpu.registers().pc, 0x0A00);
    }

    #[test]
    fn catalog_names_and_osgbpb_listing_agree() {
        let root = create_test_dir_with_files(&[
            ("ZALAGA_", b"game"),
            ("ZALAGA_.inf", b"$.ZALAGA? FFFF1900 FFFF8023"),
            ("B", b""),
            ("S.T", b""),
        ]);
        std::fs::create_dir(root.join("SUB")).unwrap();
        let mut names = crate::hostfs::catalog_names(&root).unwrap();
        names.sort();
        assert_eq!(names, ["$.B", "$.ZALAGA?", "S.T"]);

        let mut filesystem = HostFs::new(root);
        let mut bus = MockBus::new();
        write_gbpb_cb(&mut bus, 0x0E00, 0x1000, 3);
        let mut cpu = mock_cpu(0x08, 0x00, 0x0E);
        filesystem.handle_osgbpb(&mut bus, &mut cpu);
        let mut listed = read_gbpb_records(&mut bus, 0x1000, 2);
        listed.sort();
        assert_eq!(listed, ["B", "ZALAGA?"]);
        assert_eq!(read_u32_zp(&mut bus, 0x0E05), 1, "count on exit: one is in S");
    }

    #[test]
    fn osgbpb_08_writes_length_prefixed_names_to_buffer() {
        let root = create_test_dir_with_files(&[("A", b""), ("BB", b"")]);
        let mut filesystem = HostFs::new(root);
        let mut bus = MockBus::new();
        write_gbpb_cb(&mut bus, 0x0E00, 0x1000, 10);
        let mut cpu = mock_cpu(0x08, 0x00, 0x0E);
        filesystem.handle_osgbpb(&mut bus, &mut cpu);
        let mut listed = read_gbpb_records(&mut bus, 0x1000, 2);
        listed.sort();
        assert_eq!(listed, ["A", "BB"]);
    }

    /// A host name with a multi-byte character across byte 12 is cut, not
    /// a panic: a host file can have one, though no BBC file can.
    #[test]
    fn osgbpb_08_cuts_a_non_ascii_name() {
        let mut filesystem = HostFs::new(create_test_dir_with_file("ABCDEFGHIJK\u{e9}X", b""));
        let mut bus = MockBus::new();
        write_gbpb_cb(&mut bus, 0x0E00, 0x1000, 1);
        let mut cpu = mock_cpu(0x08, 0x00, 0x0E);
        filesystem.handle_osgbpb(&mut bus, &mut cpu);
        assert_eq!(bus.memory_read(0x1000), 12, "length byte");
        assert_eq!(bus.memory_read(0x1001), b'A');
    }

    #[test]
    fn osgbpb_unknown_action_sets_carry_no_silent_success() {
        let mut filesystem = HostFs::new(std::env::temp_dir());
        let mut bus = MockBus::new();
        let mut cpu = mock_cpu(0x99, 0x00, 0x0E);
        cpu.set_flag(StatusFlag::Carry, false);
        filesystem.handle_osgbpb(&mut bus, &mut cpu);
        assert!(cpu.get_flag(StatusFlag::Carry));
    }

    #[test]
    fn osgbpb_03_reads_count_bytes_from_the_pointer() {
        let root = create_test_dir_with_file("BLOB", b"HELLO WORLD");
        let mut filesystem = HostFs::new(root.clone());
        let mut bus = MockBus::new();
        let ch = filesystem.channels.open(root.join("BLOB"), OpenMode::Input).unwrap();

        // CB at $0E00: channel, buffer=$1000, count=5, pointer=6 ("WORLD")
        bus.memory_write(0x0E00, ch);
        write_u32_zp(&mut bus, 0x0E01, 0x1000);
        write_u32_zp(&mut bus, 0x0E05, 5);
        write_u32_zp(&mut bus, 0x0E09, 6);

        let mut cpu = mock_cpu(0x03, 0x00, 0x0E);   // read at the CB's pointer
        filesystem.handle_osgbpb(&mut bus, &mut cpu);

        let got: Vec<u8> = (0..5)
            .map(|i| bus.memory_read(0x1000 + i))
            .collect();
        assert_eq!(&got, b"WORLD");
        assert_eq!(read_u32_zp(&mut bus, 0x0E01), 0x1005);   // just past the last byte
        assert_eq!(read_u32_zp(&mut bus, 0x0E05), 0);        // nothing left to transfer
        assert_eq!(read_u32_zp(&mut bus, 0x0E09), 11);       // new pointer
        assert!(!cpu.get_flag(StatusFlag::Carry));
    }

    #[test]
    fn osgbpb_04_stops_at_end_of_file_and_sets_carry() {
        let root = create_test_dir_with_file("SHORT", b"ABC");
        let mut filesystem = HostFs::new(root.clone());
        let mut bus = MockBus::new();
        let ch = filesystem.channels.open(root.join("SHORT"), OpenMode::Input).unwrap();

        // CB at $0E00: channel, buffer=$1000, count=100
        bus.memory_write(0x0E00, ch);
        write_u32_zp(&mut bus, 0x0E01, 0x1000);
        write_u32_zp(&mut bus, 0x0E05, 100);

        let mut cpu = mock_cpu(0x04, 0x00, 0x0E);   // read at the channel's pointer
        filesystem.handle_osgbpb(&mut bus, &mut cpu);

        assert_eq!(bus.memory_read(0x1002), b'C');
        assert_eq!(read_u32_zp(&mut bus, 0x0E05), 97);       // 3 of 100 transferred
        assert_eq!(read_u32_zp(&mut bus, 0x0E09), 3);
        assert!(cpu.get_flag(StatusFlag::Carry));
    }

    #[test]
    fn osgbpb_02_writes_at_the_channel_pointer() {
        let root = create_test_dir_with_files(&[]);
        let mut filesystem = HostFs::new(root.clone());
        let mut bus = MockBus::new();
        let ch = filesystem.channels.open(root.join("OUT"), OpenMode::Output).unwrap();

        for (i, b) in b"DATA".iter().enumerate() {
            bus.memory_write(0x1000 + i as u16, *b);
        }
        // CB at $0E00: channel, buffer=$1000, count=4
        bus.memory_write(0x0E00, ch);
        write_u32_zp(&mut bus, 0x0E01, 0x1000);
        write_u32_zp(&mut bus, 0x0E05, 4);

        let mut cpu = mock_cpu(0x02, 0x00, 0x0E);
        filesystem.handle_osgbpb(&mut bus, &mut cpu);

        filesystem.channels.close(ch);
        assert_eq!(std::fs::read(root.join("OUT")).unwrap(), b"DATA");
        assert_eq!(read_u32_zp(&mut bus, 0x0E05), 0);
        assert_eq!(read_u32_zp(&mut bus, 0x0E09), 4);
        assert!(!cpu.get_flag(StatusFlag::Carry));
    }

    #[test]
    fn osgbpb_05_reads_the_title() {
        let mut filesystem = HostFs::new(create_test_dir_with_files(&[]));
        let mut bus = MockBus::new();
        write_u32_zp(&mut bus, 0x0E01, 0x1000);
        bus.memory_write(0x1007, 0xFF);
        let mut cpu = mock_cpu(0x05, 0x00, 0x0E);
        cpu.set_flag(StatusFlag::Carry, true);
        filesystem.handle_osgbpb(&mut bus, &mut cpu);
        let got: Vec<u8> = (0..8).map(|i| bus.memory_read(0x1000 + i)).collect();
        assert_eq!(got, [6, b'H', b'o', b's', b't', b'F', b'S', 0]);
        assert!(!cpu.get_flag(StatusFlag::Carry));
    }

    #[test]
    fn osgbpb_07_reads_the_library() {
        let mut filesystem = HostFs::new(create_test_dir_with_files(&[]));
        filesystem.lib = 'G';
        let mut bus = MockBus::new();
        write_u32_zp(&mut bus, 0x0E01, 0x1000);
        let mut cpu = mock_cpu(0x07, 0x00, 0x0E);
        cpu.set_flag(StatusFlag::Carry, true);
        filesystem.handle_osgbpb(&mut bus, &mut cpu);
        let got: Vec<u8> = (0..4).map(|i| bus.memory_read(0x1000 + i)).collect();
        assert_eq!(got, [1, b'0', 1, b'G']);
        assert!(!cpu.get_flag(StatusFlag::Carry));
    }

    #[test]
    fn osgbpb_04_on_a_closed_channel_signals_channel() {
        let mut filesystem = HostFs::new(create_test_dir_with_files(&[]));
        let mut bus = MockBus::new();
        bus.memory_write(0x0E00, 7);                // no channel 7 is open

        let mut cpu = mock_cpu(0x04, 0x00, 0x0E);
        let r = filesystem.handle_osgbpb(&mut bus, &mut cpu);

        assert!(matches!(r, DispatchResult::Redirected));
        assert_eq!(cpu.registers().pc, 0x0100);     // the error block
        assert_eq!(bus.memory_read(0x0101), 0xDE);  // "Channel"
    }

    /// An OSGBPB control block at `addr`: channel 0, `buffer`, `count`,
    /// pointer 0.
    fn write_gbpb_cb(bus: &mut MockBus, addr: u16, buffer: u32, count: u32) {
        bus.memory_write(addr, 0);
        write_u32_zp(bus, addr + 1, buffer);
        write_u32_zp(bus, addr + 5, count);
        write_u32_zp(bus, addr + 9, 0);
    }

    /// Read `n` length-prefixed names from `addr`.
    fn read_gbpb_records(bus: &mut MockBus, mut addr: u16, n: usize) -> Vec<String> {
        let mut names = Vec::new();
        for _ in 0..n {
            let len = bus.memory_read(addr);
            let bytes: Vec<u8> = (1..=u16::from(len)).map(|i| bus.memory_read(addr + i)).collect();
            names.push(String::from_utf8_lossy(&bytes).into_owned());
            addr += 1 + u16::from(len);
        }
        names
    }

    /// Run `command` through `handle_oscli`, as if typed after `*`.
    fn oscli(filesystem: &mut HostFs, bus: &mut MockBus, command: &str)
        -> DispatchResult {
        write_cr_string(bus, 0x0700, command);
        let mut cpu = mock_cpu(0, 0x00, 0x07);   // X:Y = $0700
        filesystem.handle_oscli(bus, &mut cpu)
    }

    /// Read the NUL-terminated string `print_via_oswrch` leaves at $0900
    /// for the trampoline to print.
    fn trampoline_string(bus: &mut MockBus) -> String {
        (0x0900u16..0x0A00)
            .map(|a| bus.memory_read(a))
            .take_while(|&b| b != 0)
            .map(char::from)
            .collect()
    }

    #[test]
    fn dir_and_lib_set_the_directories() {
        let mut filesystem = HostFs::new(create_test_dir_with_files(&[]));
        let mut bus = MockBus::new();
        oscli(&mut filesystem, &mut bus, "DIR S");
        oscli(&mut filesystem, &mut bus, "LIB :0.W");
        assert_eq!((filesystem.dir, filesystem.lib), ('S', 'W'));

        let r = oscli(&mut filesystem, &mut bus, "DIR AB");
        assert!(matches!(r, DispatchResult::Redirected));
        assert_eq!(bus.memory_read(0x0101), 0xCC, "Bad name");
        assert_eq!(filesystem.dir, 'S');

        oscli(&mut filesystem, &mut bus, "DIR :0.$");
        oscli(&mut filesystem, &mut bus, "LIB");
        assert_eq!((filesystem.dir, filesystem.lib), ('$', '$'));
    }

    #[test]
    fn cat_lists_the_current_directory_first() {
        let mut filesystem = HostFs::new(create_test_dir_with_files(&[("A", b""), ("S.T", b"")]));
        let mut bus = MockBus::new();
        oscli(&mut filesystem, &mut bus, "CAT");
        assert_eq!(trampoline_string(&mut bus), "HostFS\r\nA\r\nS.T\r\n");
        oscli(&mut filesystem, &mut bus, "DIR S");
        oscli(&mut filesystem, &mut bus, "CAT");
        assert_eq!(trampoline_string(&mut bus), "HostFS\r\nT\r\n$.A\r\n");
    }

    /// `*INFO` prints one line: the name padded to eight, then load, exec
    /// and length in hex, the two addresses from the file's `.inf`.
    #[test]
    fn oscli_info_prints_addresses_and_length() {
        let mut filesystem = HostFs::new(create_test_dir_with_files(&[
            ("TEST", &[0u8; 16]),
            ("TEST.inf", b"$.TEST FFFF0E00 FFFF8023"),
        ]));
        let mut bus = MockBus::new();
        let r = oscli(&mut filesystem, &mut bus, "INFO TEST");
        assert!(matches!(r, DispatchResult::Redirected));
        assert_eq!(trampoline_string(&mut bus), "TEST     FFFF0E00 FFFF8023  00000010\r\n");
    }

    /// A file with no `.inf` still gets a line, with zeros for both addresses.
    #[test]
    fn oscli_info_without_inf_shows_zero_addresses() {
        let mut filesystem = HostFs::new(create_test_dir_with_file("PROG", &[0u8; 3]));
        let mut bus = MockBus::new();
        oscli(&mut filesystem, &mut bus, "INFO PROG");
        assert_eq!(trampoline_string(&mut bus), "PROG     00000000 00000000  00000003\r\n");
    }

    /// `*INFO` of a file that is not there raises `File not found` instead
    /// of printing a line.
    #[test]
    fn oscli_info_missing_file_is_file_not_found() {
        let mut filesystem = HostFs::new(create_test_dir_with_file("PROG", b""));
        let mut bus = MockBus::new();
        let r = oscli(&mut filesystem, &mut bus, "INFO GHOST");
        assert!(matches!(r, DispatchResult::Redirected));
        assert_eq!(error_block(&mut bus), (0x00, 0xD6, "File not found".to_string()));
        assert_eq!(trampoline_string(&mut bus), "", "nothing printed");
    }

    /// `*DELETE` removes the file and its `.inf` with it (Build 11).
    #[test]
    fn star_delete_removes_the_file_and_its_inf() {
        let root = create_test_dir_with_files(&[
            ("TEST", b"x"), ("TEST.inf", b"$.TEST FFFF0E00 FFFF8023"),
        ]);
        let mut filesystem = HostFs::new(root.clone());
        let mut bus = MockBus::new();
        let r = oscli(&mut filesystem, &mut bus, "DELETE TEST");
        assert!(matches!(r, DispatchResult::Handled));
        assert!(!root.join("TEST").exists(), "the file is still there");
        assert!(!root.join("TEST.inf").exists(), "its .inf is still there");
    }

    #[test]
    fn fscv_command_runs_a_program_from_the_library() {
        let root = create_test_dir_with_files(&[
            ("S.GAME", &[0xEA]), ("S.GAME.inf", b"S.GAME 00002000 00002000"),
        ]);
        let mut filesystem = HostFs::new(root);
        let mut bus = MockBus::new();
        write_cr_string(&mut bus, 0x0800, "GAME");
        let mut cpu = mock_cpu(3, 0x00, 0x08);
        let r = filesystem.handle_fscv_command(&mut bus, &mut cpu);
        assert!(matches!(r, DispatchResult::PassThrough));

        oscli(&mut filesystem, &mut bus, "LIB S");
        write_cr_string(&mut bus, 0x0800, "GAME");
        let mut cpu = mock_cpu(3, 0x00, 0x08);
        let r = filesystem.handle_fscv_command(&mut bus, &mut cpu);
        assert!(matches!(r, DispatchResult::Redirected));
        assert_eq!(cpu.registers().pc, 0x2000);
        assert_eq!(bus.memory_read(0x2000), 0xEA);
    }

    #[test]
    fn rename_rewrites_the_inf_name() {
        let root = create_test_dir_with_files(&[
            ("PROG", b"code"), ("PROG.inf", b"$.PROG FFFF1900 FFFF8023"),
        ]);
        let mut filesystem = HostFs::new(root.clone());
        let mut bus = MockBus::new();
        oscli(&mut filesystem, &mut bus, "RENAME PROG NEW");
        assert_eq!(std::fs::read_to_string(root.join("NEW.inf")).unwrap(),
                   "$.NEW FFFF1900 FFFF8023");
        assert!(!root.join("PROG.inf").exists());
        let found = crate::hostfs::normalise_to_host_path(&root, "PROG", '$').unwrap();
        assert!(!found.exists(), "PROG resolves to {found:?}, which should not exist");
    }

    #[test]
    fn osfind_bad_name_signals_brk_error() {
        let mut filesystem = HostFs::new(create_test_dir_with_files(&[]));
        let mut bus = MockBus::new();
        write_cr_string(&mut bus, 0x0E00, "A/B");
        let mut cpu = mock_cpu(0x40, 0x00, 0x0E);
        filesystem.handle_osfind(&mut bus, &mut cpu);
        assert_eq!(error_block(&mut bus), (0x00, 0xCC, "Bad name".to_string()));
        assert_eq!(cpu.registers().pc, 0x0100);
    }

    #[test]
    fn osbget_on_a_closed_channel_signals_channel() {
        let mut filesystem = HostFs::new(create_test_dir_with_files(&[]));
        let mut bus = MockBus::new();
        let mut cpu = mock_cpu(0x00, 0x00, 0x42);
        filesystem.handle_osbget(&mut bus, &mut cpu);
        assert_eq!(error_block(&mut bus), (0x00, 0xDE, "Channel".to_string()));
        assert_eq!(cpu.registers().pc, 0x0100);
    }

    #[test]
    fn osbput_on_a_closed_channel_signals_channel() {
        let mut filesystem = HostFs::new(create_test_dir_with_files(&[]));
        let mut bus = MockBus::new();
        let mut cpu = mock_cpu(b'X', 0x00, 0x42);
        filesystem.handle_osbput(&mut bus, &mut cpu);
        assert_eq!(error_block(&mut bus), (0x00, 0xDE, "Channel".to_string()));
        assert_eq!(cpu.registers().pc, 0x0100);
    }

    /// Proves `$01` writes at the control block's pointer, not the
    /// channel's, and leaves the rest of the file alone.
    #[test]
    fn osgbpb_01_writes_at_the_control_block_pointer() {
        let root = create_test_dir_with_file("SCORES", b"AAAAAA");
        let mut filesystem = HostFs::new(root.clone());
        let mut bus = MockBus::new();
        let ch = filesystem.channels.open(root.join("SCORES"), OpenMode::Update).unwrap();

        bus.memory_write(0x1000, b'X');
        bus.memory_write(0x1001, b'Y');
        bus.memory_write(0x0E00, ch);
        write_u32_zp(&mut bus, 0x0E01, 0x1000);
        write_u32_zp(&mut bus, 0x0E05, 2);
        write_u32_zp(&mut bus, 0x0E09, 3);

        let mut cpu = mock_cpu(0x01, 0x00, 0x0E);
        filesystem.handle_osgbpb(&mut bus, &mut cpu);

        filesystem.channels.close(ch);
        assert_eq!(std::fs::read(root.join("SCORES")).unwrap(), b"AAAXYA");
        assert_eq!(read_u32_zp(&mut bus, 0x0E09), 5);
    }

    /// A block write to a channel opened for input only is refused by the
    /// host and reported as `Disk fault`, and the file is unchanged
    /// (Build 14).
    #[test]
    fn osgbpb_01_to_a_read_only_channel_signals_disk_fault() {
        let root = create_test_dir_with_file("RO", b"ABC");
        let mut filesystem = HostFs::new(root.clone());
        let mut bus = MockBus::new();
        let ch = filesystem.channels.open(root.join("RO"), OpenMode::Input).expect("open RO");
        bus.memory_write(0x0E00, ch);
        write_u32_zp(&mut bus, 0x0E01, 0x1000);
        write_u32_zp(&mut bus, 0x0E05, 1);

        let mut cpu = mock_cpu(0x01, 0x00, 0x0E);
        let r = filesystem.handle_osgbpb(&mut bus, &mut cpu);

        assert!(matches!(r, DispatchResult::Redirected));
        assert_eq!(cpu.registers().pc, 0x0100);
        assert_eq!(error_block(&mut bus), (0x00, 0xC7, "Disk fault".to_string()));
        filesystem.channels.close(ch);
        assert_eq!(std::fs::read(root.join("RO")).expect("read RO"), b"ABC");
    }

    /// Proves a control block that runs past $FFFF wraps to $0000, for
    /// OSGBPB and OSFILE, instead of overflowing in a debug build.
    #[test]
    fn control_blocks_wrap_at_the_top_of_memory() {
        let root = create_test_dir_with_file("F", b"AB");
        let mut filesystem = HostFs::new(root.clone());
        let mut bus = MockBus::new();
        let ch = filesystem.channels.open(root.join("F"), OpenMode::Input).unwrap();

        // OSGBPB's 13 bytes at $FFFA: buffer $1000 at $FFFB, count 2 from $FFFF
        bus.memory_write(0xFFFA, ch);
        bus.memory_write(0xFFFC, 0x10);
        bus.memory_write(0xFFFF, 2);
        let mut cpu = mock_cpu(0x04, 0xFA, 0xFF);
        filesystem.handle_osgbpb(&mut bus, &mut cpu);
        assert_eq!((bus.memory_read(0x1000), bus.memory_read(0x1001)), (b'A', b'B'));

        // OSFILE's 18 bytes at $FFFE: the name's address, then $2000 from $0000
        let mut bus = MockBus::new();
        write_cr_string(&mut bus, 0x0E00, "F");
        bus.memory_write(0xFFFF, 0x0E);
        bus.memory_write(0x0001, 0x20);
        let mut cpu = mock_cpu(0xFF, 0xFE, 0xFF);
        filesystem.handle_osfile(&mut bus, &mut cpu);
        assert_eq!((bus.memory_read(0x2000), bus.memory_read(0x2001)), (b'A', b'B'));
    }

    /// Proves a `*` command that fails raises the BBC error the book's
    /// table gives it, at the error block, and not a silent return.
    #[test]
    fn star_command_errors_reach_the_error_block() {
        for (command, number) in [
            ("DELETE GHOST", 0xD6),        // File not found
            ("DELETE CON", 0xCC),          // Bad name
            ("RENAME GHOST NEW", 0xD6),
            ("INFO CON", 0xCC),
            ("RUN GHOST", 0xD6),
        ] {
            let mut filesystem = HostFs::new(create_test_dir_with_files(&[]));
            let mut bus = MockBus::new();
            let result = oscli(&mut filesystem, &mut bus, command);
            assert!(matches!(result, DispatchResult::Redirected), "for {command:?}");
            assert_eq!(bus.memory_read(0x0101), number, "for {command:?}");
        }
    }

    /// Proves OSFIND reports a bad name, and OSBGET and OSBPUT a channel
    /// that is not open, as BBC errors.
    #[test]
    fn channel_call_errors_reach_the_error_block() {
        let mut filesystem = HostFs::new(create_test_dir_with_files(&[]));

        let mut bus = MockBus::new();
        write_cr_string(&mut bus, 0x0E00, "CON");
        let mut cpu = mock_cpu(0x40, 0x00, 0x0E);
        assert!(matches!(filesystem.handle_osfind(&mut bus, &mut cpu), DispatchResult::Redirected));
        assert_eq!(bus.memory_read(0x0101), 0xCC);      // Bad name

        let mut bus = MockBus::new();
        let mut cpu = mock_cpu(0, 0, 7);
        assert!(matches!(filesystem.handle_osbget(&mut bus, &mut cpu), DispatchResult::Redirected));
        assert_eq!(bus.memory_read(0x0101), 0xDE);      // Channel

        let mut bus = MockBus::new();
        let mut cpu = mock_cpu(b'X', 0, 7);
        assert!(matches!(filesystem.handle_osbput(&mut bus, &mut cpu), DispatchResult::Redirected));
        assert_eq!(bus.memory_read(0x0101), 0xDE);
    }

    /// Proves a listing too long for the trampoline's page is cut at the
    /// end of a line: a folder's size must not stop the emulator.
    #[test]
    fn cat_of_a_large_folder_is_cut_at_a_line_end() {
        let names: Vec<String> = (0..60).map(|i| format!("FILE{i:03}")).collect();
        let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
        let mut filesystem = HostFs::new(create_test_dir_with_files(&files));
        let mut bus = MockBus::new();

        oscli(&mut filesystem, &mut bus, "CAT");

        let printed = trampoline_string(&mut bus);
        assert!(printed.len() < 255, "{} characters", printed.len());
        assert!(printed.ends_with("\r\n"));
        // "HostFS" and CR LF take 8 characters, each name 9: 27 names fit in 254
        assert_eq!(printed.lines().count(), 28);
    }

    /// Proves SHIFT+BREAK's `*/!BOOT` passes on to the OS instead of
    /// running a text file as machine code, and that `*/` runs any other.
    #[test]
    fn slash_runs_a_file_but_not_the_boot_file() {
        let mut filesystem = HostFs::new(create_test_dir_with_files(&[
            ("!BOOT", b"*CAT\r"), ("!BOOT.inf", b"$.!BOOT 00000000 00000000"),
            ("G", &[0xEA]), ("G.inf", b"$.G 00002000 00002000"),
        ]));
        let mut bus = MockBus::new();
        for command in ["/!BOOT", "*/!BOOT", "/ !boot"] {
            let result = oscli(&mut filesystem, &mut bus, command);
            assert!(matches!(result, DispatchResult::PassThrough), "for {command:?}");
        }
        assert_eq!(bus.memory_read(0x0000), 0, "nothing loaded");

        assert!(matches!(oscli(&mut filesystem, &mut bus, "*/G"), DispatchResult::Redirected));
        assert_eq!(bus.memory_read(0x2000), 0xEA);
    }
}

mod hostfs_mount_tests {
    use super::*;
    use crate::hostfs_error::HostFsError;
    use crate::hostfs_channel::OpenMode;

    /// Create a unique temp directory holding the named subdirectories,
    /// and return it as a mount `base`. Unique-per-call so parallel
    /// tests using the same folder names don't collide.
    fn create_test_library(folders: &[&str]) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::SeqCst);
        // The time keeps the name new even when Windows reuses a process
        // ID; create_dir fails, rather than reuse, if the folder exists.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let base = std::env::temp_dir()
            .join(format!("hostfs_mount_{}_{}_{}", std::process::id(), nanos, seq));
        std::fs::create_dir(&base).unwrap();
        for folder in folders {
            std::fs::create_dir_all(base.join(folder)).unwrap();
        }
        base
    }

    /// Proves mounting closes every open file: a channel opened on the old
    /// disk is gone after the mount.
    #[test]
    fn mount_swaps_root_and_closes_channels() {
        let base = create_test_library(&["GAME"]);
        std::fs::write(base.join("F"), b"x").unwrap();

        let mut filesystem = HostFs::new(base.clone());
        let ch = filesystem.channels.open(base.join("F"), OpenMode::Input).unwrap();

        filesystem.mount("GAME").unwrap();
        assert_eq!(filesystem.root, base.join("GAME"));
        assert!(filesystem.channels.get(ch).is_none(), "mount must close channels");
    }

    #[test]
    fn mount_rejects_traversal() {
        let mut filesystem = HostFs::new(create_test_library(&["ZALAGA"]));
        assert!(matches!(filesystem.mount(".."), Err(HostFsError::InvalidMount(_))));
        assert!(matches!(filesystem.mount("a/b"), Err(HostFsError::InvalidMount(_))));
    }

    #[test]
    fn mount_finds_uppercase_folder() {
        let base = create_test_library(&["ZALAGA"]);
        let mut filesystem = HostFs::new(base.clone());
        filesystem.mount("ZALAGA").unwrap();
        assert_eq!(filesystem.root, base.join("ZALAGA"));
    }

    #[test]
    fn mount_finds_lowercase_folder_from_uppercase_name() {
        let base = create_test_library(&["zalaga"]);
        let mut filesystem = HostFs::new(base.clone());
        filesystem.mount("ZALAGA").unwrap();
        assert_eq!(filesystem.root.canonicalize().unwrap(),
                   base.join("zalaga").canonicalize().unwrap());
    }

    #[test]
    fn mount_unknown_name_is_invalid_mount() {
        let mut filesystem = HostFs::new(create_test_library(&["zalaga"]));
        assert!(matches!(filesystem.mount("GHOST"), Err(HostFsError::InvalidMount(_))));
    }

    #[test]
    fn mount_missing_base_is_io_error() {
        let base = create_test_library(&[]).join("does_not_exist");
        let mut filesystem = HostFs::new(base);
        assert!(matches!(filesystem.mount("ZALAGA"), Err(HostFsError::Io(_))));
    }

    #[test]
    fn mount_rejects_a_plain_file() {
        let base = create_test_library(&[]);
        std::fs::write(base.join("zalaga"), b"").unwrap();
        let mut filesystem = HostFs::new(base);
        assert!(matches!(filesystem.mount("ZALAGA"), Err(HostFsError::InvalidMount(_))));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn mount_prefers_exact_match_over_case_fold() {
        let base = create_test_library(&["zalaga", "ZALAGA"]);
        let mut filesystem = HostFs::new(base.clone());
        filesystem.mount("ZALAGA").unwrap();
        assert_eq!(filesystem.root, base.join("ZALAGA"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn mount_case_collision_resolves_stably() {
        let base = create_test_library(&["zalaga", "Zalaga"]);
        for _ in 0..5 {
            let mut filesystem = HostFs::new(base.clone());
            filesystem.mount("ZALAGA").unwrap();
            assert_eq!(filesystem.root, base.join("Zalaga"));
        }
    }
}

mod sound_tests {
    use crate::sound_sn76489::Sn76489;

    #[test]
    fn latch_tone_channel_0_period() {
        let mut sound_chip = Sn76489::new();
        // Latch byte: 1 00 0 XXXX = channel 0, tone period, low nibble
        sound_chip.write_byte(0b1000_1010);   // low nibble = $A
        // Data byte:  0 -DDDDDD → upper 6 bits of period
        sound_chip.write_byte(0b0000_0111);   // upper 6 bits = $07

        assert_eq!(sound_chip.channel_period(0), 0x07A);
    }

    #[test]
    fn divider_284_produces_440hz() {
        let mut sound_chip = Sn76489::new();
        sound_chip.write_byte(0x8C); // latch channel 0 frequency, low 4 bits = $C
        sound_chip.write_byte(0x11); // data: upper 6 bits = $11, divider $11C
        sound_chip.write_byte(0x90); // channel 0 attenuation 0: full volume
        assert_eq!(sound_chip.channel_period(0), 284);

        let samples = sound_chip.generate_samples(44_100, 44_100.0);
        let rising = samples.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((438..=442).contains(&rising), "{rising} rising zero crossings");
    }

    #[test]
    fn silent_channel_produces_zero_samples() {
        let mut sound_chip = Sn76489::new();
        sound_chip.write_byte(0x9F); // channel 0 attenuation 15: off
        let samples = sound_chip.generate_samples(100, 44_100.0);
        assert!(samples.iter().all(|&s| s == 0.0));
    }
}

mod sound_bus_tests {
    use crate::bbc_bus::BbcBus;
    use chip6502_core::Bus;

    #[test]
    fn strobe_through_fe40_reaches_the_chip() {
        let mut bus = BbcBus::new();
        bus.memory_write(0xFE43, 0xFF);   // DDRA: port A all outputs
        bus.memory_write(0xFE4F, 0x8C);   // latch: channel 0 frequency, low 4 bits = $C
        bus.memory_write(0xFE40, 0x08);   // IC32 bit 0 := 1
        bus.memory_write(0xFE40, 0x00);   // IC32 bit 0 := 0, the falling edge
        bus.memory_write(0xFE40, 0x08);   // back to 1
        assert_eq!(bus.sound.channel_period(0), 0x00C);
    }

    #[test]
    fn strobe_through_the_fe50_mirror_reaches_the_chip() {
        let mut bus = BbcBus::new();
        bus.memory_write(0xFE43, 0xFF);
        bus.memory_write(0xFE4F, 0xA3);   // latch: channel 1 frequency, low 4 bits = $3
        bus.memory_write(0xFE50, 0x08);
        bus.memory_write(0xFE50, 0x00);
        bus.memory_write(0xFE50, 0x08);
        assert_eq!(bus.sound.channel_period(1), 0x003);
    }
}

/// Build 21, Stage 3: which line a change belongs to, with the mode-change
/// program run as the OS ROM.
mod display_change_recording_tests {
    use crate::bbc_micro::{BbcMicro, dev_host_root};
    use crate::DisplayChange;
    use chip6502_core::Bus;

    const MODE4_BITS: u8 = 0b010;   // $88 >> 2 & 7
    const MODE5_BITS: u8 = 0b001;   // $C4 >> 2 & 7
    const FRAME_CYCLES: u64 = 40_000;

    fn split_program() -> Vec<u8> {
        vec![
            0xA9, 0x88,        // C000 LDA #$88
            0x8D, 0x20, 0xFE,  // C002 STA $FE20     ULA control: Mode 4
            0xA0, 0x0A,        // C005 LDY #10       the delay: 10 turns
            0xA2, 0x00,        // C007 LDX #0        (X counts 256 times)
            0xCA,              // C009 DEX
            0xD0, 0xFD,        // C00A BNE $C009
            0x88,              // C00C DEY
            0xD0, 0xF8,        // C00D BNE $C007
            0xA9, 0xC4,        // C00F LDA #$C4
            0x8D, 0x20, 0xFE,  // C011 STA $FE20     ULA control: Mode 5
            0xA9, 0xF0,        // C014 LDA #$F0      slot 15, actual color 7
            0x8D, 0x21, 0xFE,  // C016 STA $FE21
            0x4C, 0x19, 0xC0,  // C019 JMP $C019     loop forever
        ]
    }

    /// A machine running the mode-change program in place of the OS,
    /// with R1 = 40.
    fn split_machine() -> BbcMicro {
        let program = split_program();
        assert_eq!(program.len(), 28);
        let mut image = vec![0u8; 0x4000];
        image[..program.len()].copy_from_slice(&program);
        image[0x3FFC] = 0x00;                    // reset vector: $C000
        image[0x3FFD] = 0xC0;
        let mut bbc = BbcMicro::new_for_tests(&image, &[0u8; 0x4000], &dev_host_root());
        set_crtc(&mut bbc, 1, 40);
        bbc
    }

    fn set_crtc(bbc: &mut BbcMicro, r: u8, value: u8) {
        bbc.bus_mut().memory_write(0xFE00, r);
        bbc.bus_mut().memory_write(0xFE01, value);
    }

    /// Run until `frames()` reaches `frames`.
    fn run_to_frame(bbc: &mut BbcMicro, frames: u64) {
        while bbc.frames() < frames { bbc.step(); }
    }

    /// Slot 15 holding actual color 7, the rest 0: the program's palette.
    fn program_palette() -> [u8; 16] {
        let mut p = [0u8; 16];
        p[15] = 7;
        p
    }

    #[test]
    fn half_displayed_cycles_follows_r1_and_the_clock_bit() {
        let mut bbc = split_machine();
        bbc.bus_mut().memory_write(0xFE20, 0x88);   // Mode 4: 1 MHz character clock
        assert_eq!(bbc.half_displayed_cycles(), 40);
        bbc.bus_mut().memory_write(0xFE20, 0x9C);   // Mode 0: 2 MHz
        set_crtc(&mut bbc, 1, 80);
        assert_eq!(bbc.half_displayed_cycles(), 40);
        bbc.bus_mut().memory_write(0xFE20, 0x88);
        set_crtc(&mut bbc, 1, 32);
        assert_eq!(bbc.half_displayed_cycles(), 32);
    }

    #[test]
    fn step_records_a_mid_frame_mode_change() {
        let mut bbc = split_machine();
        run_to_frame(&mut bbc, 1);
        let lines: Vec<(u16, u8)> = bbc.display_changes_last_frame().iter()
            .map(|c| (c.line, c.mode_bits)).collect();
        assert_eq!(lines, [(0, MODE4_BITS), (101, MODE5_BITS)]);
    }

    #[test]
    fn step_records_the_palette_with_the_mode() {
        let mut bbc = split_machine();
        run_to_frame(&mut bbc, 1);
        let frame = bbc.display_changes_last_frame();
        assert_eq!(frame.len(), 2);
        assert_eq!(frame[1].palette, program_palette());
    }

    #[test]
    fn the_next_frame_starts_with_the_settings_in_force() {
        let mut bbc = split_machine();
        run_to_frame(&mut bbc, 2);
        assert_eq!(bbc.display_changes_last_frame(),
                   [DisplayChange { line: 0, mode_bits: MODE5_BITS, palette: program_palette() }]);
    }

    #[test]
    fn a_change_at_the_pulse_is_recorded_in_the_frame_it_ends() {
        let mut bbc = split_machine();
        let mut cycles = 0u64;
        while FRAME_CYCLES - cycles > 6 {
            cycles += u64::from(bbc.step());
        }
        assert_eq!(bbc.pc(), 0xC019, "in the loop");
        assert_eq!(bbc.frames(), 0);
        bbc.set_pc(0xC000);
        bbc.step();                              // LDA #$88
        assert_eq!(bbc.frames(), 0, "the load stays in the frame");
        bbc.step();                              // STA $FE20 crosses 40,000 cycles
        assert_eq!(bbc.frames(), 1);
        let lines: Vec<(u16, u8)> = bbc.display_changes_last_frame().iter()
            .map(|c| (c.line, c.mode_bits)).collect();
        assert_eq!(lines, [(0, MODE4_BITS), (101, MODE5_BITS), (313, MODE4_BITS)]);
    }
}
