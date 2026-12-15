// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! Functional tests: the whole machine, booted with Acorn's real ROMs.
//!
//! The ROMs are read from `chip6502_bbc/roms/` when the tests run, never
//! compiled in, because they are Acorn's and are not distributed with this
//! crate. A test that cannot find them prints a note and passes, so the
//! crate's tests still build and run on a machine without them.
//!
//! Introduced in Build 2 — The Machine, Its Memory Map and Timing.

use crate::bbc_micro::{BbcMicro, dev_host_root};
use crate::bbc_bus::BbcBus;
use chip6502_core::Bus;

/// The HostFS banner ROM (Build 15), this project's own, compiled in.
const HOSTFS_ROM: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/roms/HOSTFS.ROM"));

/// Loads OS 1.20 and BASIC II from chip6502_bbc/roms/, or None if absent.
pub(crate) fn roms() -> Option<(Vec<u8>, Vec<u8>)> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/roms/");
    let os    = std::fs::read(format!("{dir}OS120.ROM")).ok()?;
    let basic = std::fs::read(format!("{dir}BASIC2.ROM")).ok()?;
    Some((os, basic))
}

mod functional_tests {
    use super::*;

    #[test]
    fn os_reaches_the_system_via() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        for _ in 0..200_000 {
            bbc.step();
        }
        let entries: Vec<_> = bbc.bus_mut().drain_sheila_log().collect();
        let via_writes = entries.iter()
            .filter(|e| e.device == "SystemVIA" && e.is_write)
            .count();
        assert!(via_writes > 0, "no System VIA writes in 200,000 instructions: {:?}",
            entries.iter().take(20).collect::<Vec<_>>());
    }

    #[test]
    fn basic_boot() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        for _ in 0..10_000 {
            bbc.step();
        }
        assert!(bbc.pc() >= 0xC000, "PC ${:04X} left the OS", bbc.pc());
    }

    #[test]
    fn via_irq_reaches_the_processor() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        // $DC1C is where the IRQ vector at $FFFE points in OS 1.20
        let entered = (0..1_000_000).any(|_| { bbc.step(); bbc.pc() == 0xDC1C });
        assert!(entered, "the processor never entered the OS's IRQ handler");
    }

    /// Read the OS's five-byte centisecond clock at `$0292`–`$0296`, most significant first.
    fn os_clock(bbc: &mut BbcMicro) -> u64 {
        (0x0292..=0x0296).fold(0, |acc, addr| (acc << 8) | u64::from(bbc.bus_mut().memory_read(addr)))
    }

    /// Step until the cycles `step` returns add up to at least `cycles`.
    fn run_cycles(bbc: &mut BbcMicro, cycles: u64) {
        let mut done = 0;
        while done < cycles {
            done += u64::from(bbc.step());
        }
    }

    #[test]
    fn os_clock_counts_100_per_second() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        run_cycles(&mut bbc, 2_000_000);
        let before = os_clock(&mut bbc);
        run_cycles(&mut bbc, 2_000_000);
        let gained = os_clock(&mut bbc) - before;
        assert!((99..=101).contains(&gained), "the clock gained {gained} in one second");
    }

    #[test]
    fn crtc_mirrors_reach_the_same_ports() {
        let mut bus = BbcBus::new();

        bus.memory_write(0xFE02, 12);       // mirror of $FE00: select R12
        bus.memory_write(0xFE07, 0x28);     // mirror of $FE01: R12 = $28
        bus.memory_write(0xFE00, 12);
        assert_eq!(bus.memory_read(0xFE01), 0x28);
        assert_eq!(bus.memory_read(0xFE05), 0x28);   // a read mirror too
    }

    #[test]
    fn crtc_writes_through_sheila_update_screen_start() {
        let mut bus = BbcBus::new();
        bus.memory_write(0xFE20, 0x02);
        bus.memory_write(0xFE00, 12);
        bus.memory_write(0xFE01, 0x28);
        bus.memory_write(0xFE00, 13);
        bus.memory_write(0xFE01, 0x00);
        assert_eq!(bus.screen_start(), 0x7C00);
    }

    /// CRTC writes routed through SHEILA update the screen-start address in Modes 0-6.
    #[test]
    fn crtc_writes_through_sheila_update_screen_start_modes_0_6() {
        let mut bus = BbcBus::new();

        // Mode 0's control byte: bit 1 (teletext) clear, so not Mode 7.
        bus.memory_write(0xFE20, 0x9C);

        // For Mode 0 the OS writes start_addr / 8.
        // $3000 / 8 = $0600, so R12 = $06, R13 = $00.
        bus.memory_write(0xFE00, 12);  bus.memory_write(0xFE01, 0x06);
        bus.memory_write(0xFE00, 13);  bus.memory_write(0xFE01, 0x00);

        assert_eq!(bus.screen_start(), 0x3000);
    }

    #[test]
    fn oswrch_pc_trap_captures_output() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        for _ in 0..400_000 {
            bbc.step();
        }
        let bytes: Vec<u8> = bbc.bus_mut().drain_console().collect();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("BBC Computer"), "console: {text:?}");
        assert!(text.contains("BASIC"), "console: {text:?}");
    }

    #[test]
    fn boot_writes_banner_and_prompt_to_screen() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &dev_host_root());
        let mut cycles = 0u64;
        while cycles < 2_000_000 { cycles += u64::from(bbc.step()); }

        let screen = bbc.bus().screen_ram_mode7();
        let base = (bbc.bus().screen_start().wrapping_sub(0x7C00)) as usize & 0x3FF;
        let row = |r: usize| -> String {
            (0..40)
                .map(|c| (screen[(base + r * 40 + c) & 0x3FF] & 0x7F) as char)
                .collect()
        };
        assert!(row(1).starts_with("BBC Computer 32K"), "row 1: {:?}", row(1));
        assert!(row(3).starts_with("BASIC"),            "row 3: {:?}", row(3));
        assert!(row(5).starts_with('>'),                "row 5: {:?}", row(5));
    }

    #[test]
    fn boot_banner_announces_hostfs() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc =
            BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        for _ in 0..2_500_000 {
            bbc.step();
        }
        let console = bbc.bus().console_output_as_string();
        let os_line = console.find("BBC Computer").expect("no OS banner");
        let ours    = console.find("HOSTFS").expect("no HOSTFS banner");
        let basic   = console.find("BASIC").expect("no BASIC banner");
        assert!(os_line < ours && ours < basic, "banner order: {console:?}");
    }

    #[test]
    fn os_acknowledges_end_of_frame() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        let mut cycles = 0u64;
        let mut acks = 0;
        while cycles < 4_000_000 {
            cycles += u64::from(bbc.step());
            acks += bbc.bus_mut().drain_sheila_log()
                .filter(|e| e.is_write && e.addr == 0xFE4D && e.value == Some(0x02))
                .count();
        }
        assert!(acks > 0, "the OS never acknowledged an end of frame");
    }

    /// Steps (one instruction each) to give BASIC to boot to the `>`
    /// prompt before any paste starts. Measured empirically: by ~2M
    /// steps the "BBC Computer 32K"
    /// banner is done and BASIC's keyboard-poll loop is running. Below
    /// this, pasted keys fall on the floor (no one is polling yet).
    const BOOT_STEPS: u64 = 2_500_000;

    /// Boot, type `source` and a RETURN through the paste queue, run
    /// `post_paste_steps` more steps, and return the console capture.
    fn run_basic_and_capture(bbc: &mut BbcMicro, source: &str, post_paste_steps: u64)
        -> String {
        // 1. Boot phase — step *without* any paste queued so BASIC comes
        //    up cleanly. Only after this is done can pasted keys register.
        for _ in 0..BOOT_STEPS { bbc.step_with_paste(); }

        // 2. Queue every char (plus a final RETURN). Each char occupies
        //    60k steps in the paste state machine (see PASTE_STEPS_PER_KEY
        //    in bbc_micro.rs), so typing the source takes source.len() * 60k.
        for ch in source.chars() { bbc.paste_char(ch); }
        bbc.paste_char('\r');

        // 3. Post-paste phase — step long enough for the paste queue to
        //    drain (typing time) AND for BASIC to actually execute the
        //    result. Caller sizes this based on what the command does.
        for _ in 0..post_paste_steps { bbc.step_with_paste(); }

        bbc.bus().console_output_as_string()
    }

    // Helper — unique tempdir per test so parallel boot tests
    // don't share state.
    fn fresh_test_root(tag: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::SeqCst);
        // The time keeps the name new even when Windows reuses a process
        // ID; create_dir fails, rather than reuse, if the folder exists.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir()
            .join(format!("hostfs_l3_{}_{}_{}_{}", tag, std::process::id(), nanos, seq));
        std::fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn typed_print_result_appears_in_screen_memory() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        run_basic_and_capture(&mut bbc, "PRINT 6*7", 1_500_000);

        let screen = bbc.bus().screen_ram_mode7();
        assert!(screen.windows(2).any(|w| w == b"42"), "no 42 in screen memory");
    }

    #[test]
    fn pasted_doubled_keys_are_both_typed() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        run_basic_and_capture(&mut bbc, "X=11:PRINT X*100", 2_000_000);

        let screen = bbc.bus().screen_ram_mode7();
        assert!(screen.windows(4).any(|w| w == b"1100"), "no 1100 in screen memory");
    }

    /// The cursor cell decoded from the CRTC (R14/R15) next to the one the
    /// OS keeps in its workspace ($0318 column, $0319 row).
    fn cursor_from_crtc_and_workspace(bbc: &BbcMicro)
        -> (Option<(usize, usize)>, (usize, usize)) {
        let bus = bbc.bus();
        let workspace =
            (usize::from(bus.peek_ram(0x0318)), usize::from(bus.peek_ram(0x0319)));
        (bus.mode7_cursor_cell(), workspace)
    }

    #[test]
    fn cursor_registers_agree_with_workspace_after_scroll() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        run_basic_and_capture(&mut bbc, "FOR I=1 TO 30:PRINT I:NEXT", 4_000_000);

        assert_ne!(bbc.bus().screen_start(), 0x7C00, "the screen should have scrolled");
        let (crtc, workspace) = cursor_from_crtc_and_workspace(&bbc);
        assert_eq!(crtc, Some(workspace));
    }

    #[test]
    fn cursor_registers_agree_with_workspace_at_prompt() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        for _ in 0..BOOT_STEPS { bbc.step_with_paste(); }
        let (crtc, workspace) = cursor_from_crtc_and_workspace(&bbc);
        assert_eq!(crtc, Some(workspace));
    }

    #[test]
    fn vdu23_hides_the_cursor() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        run_basic_and_capture(&mut bbc, "VDU 23,1,0;0;0;0;", 3_000_000);
        assert_eq!(bbc.bus().mode7_cursor_cell(), None, "R10 should hide the cursor");
    }

    /// Boot test: in Mode 4, after the screen has scrolled far enough to
    /// wrap, the bitmap cursor decoded from the CRTC is the cell the OS
    /// has recorded. Mode 4 has one cell per character, so the two agree.
    #[test]
    fn bitmap_cursor_agrees_with_workspace_after_scroll() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("bitmap_cursor_scroll");
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &root);
        run_basic_and_capture(&mut bbc, "MODE 4:FOR I=1 TO 40:PRINT I:NEXT", 9_000_000);

        let bus = bbc.bus();
        let cursor = bus.bitmap_cursor().expect("the cursor is on");
        assert_eq!(cursor.row, 31, "the cursor should be on Mode 4's last row");
        assert_ne!(bus.screen_start(), 0x5800, "the screen should have scrolled");
        // The OS's own record of the cursor: $0318 column, $0319 row.
        let workspace =
            (usize::from(bus.peek_ram(0x0318)), usize::from(bus.peek_ram(0x0319)));
        assert_eq!((cursor.col, cursor.row), workspace);
    }

    /// A write to $7C00 lands where the Mode 7 renderer reads it.
    /// The one connection Builds 2 to 6 left untested: the bus's RAM arm
    /// and the slice `screen_ram_mode7` borrows.
    #[test]
    fn write_to_7c00_visible_in_screen_ram_mode7() {
        let mut bus = BbcBus::new();
        bus.memory_write(0x7C00, b'A');
        bus.memory_write(0x7C01, b'B');

        let screen = bus.screen_ram_mode7();
        assert_eq!(screen[0], b'A');
        assert_eq!(screen[1], b'B');
    }

    #[test]
    fn key_press_sets_port_a_bit_7_in_manual_scan() {
        let mut bus = BbcBus::new();
        bus.via_system.ic32 = 0x00;         // IC32 bit 3 = 0: the OS drives the scan
        bus.keyboard.set(4, 9, true);       // RETURN

        bus.via_system.ora = 0x49;          // row 4, column 9: RETURN
        assert_eq!(bus.port_a_input(), 0x80);

        bus.via_system.ora = 0x48;          // row 4, column 8: ':' is not down
        assert_eq!(bus.port_a_input(), 0x00);
    }

    #[test]
    fn key_press_sets_port_a_bit_7_in_auto_scan() {
        let mut bus = BbcBus::new();
        bus.via_system.ic32 = 0x08;             // IC32 output 3 on: auto-scan
        bus.keyboard.set(4, 9, true);           // RETURN, with nothing written to ora
        assert_eq!(bus.port_a_input(), 0x80);
        bus.keyboard.clear_all();
        assert_eq!(bus.port_a_input(), 0x00);
    }

    #[test]
    fn selecting_a_column_with_a_key_down_raises_ca2() {
        let mut bus = BbcBus::new();
        bus.keyboard.set(4, 9, true);           // RETURN
        bus.memory_write(0xFE40, 0x03);         // IC32 output 3 to 0: the manual scan
        bus.memory_write(0xFE4F, 0x0F);         // column 15, which has no keys
        bus.memory_write(0xFE4D, 0x01);         // clear the CA2 flag
        assert_eq!(bus.via_system.ifr & 0x01, 0, "column 15 has no key down");
        bus.memory_write(0xFE4F, 0x09);         // select column 9
        assert_eq!(bus.via_system.ifr & 0x01, 0x01, "RETURN is down in column 9");
    }

    #[test]
    fn shift_alone_does_not_raise_ca2() {
        let mut bus = BbcBus::new();
        bus.keyboard.set(0, 0, true);           // SHIFT
        bus.memory_write(0xFE40, 0x03);         // the manual scan
        bus.memory_write(0xFE4D, 0x01);         // clear the CA2 flag
        bus.memory_write(0xFE4F, 0x00);         // select column 0
        assert_eq!(bus.via_system.ifr & 0x01, 0, "row 0 is not wired to CA2");
    }

    #[test]
    #[ignore = "writes os_disassembly.txt; run with --ignored"]
    fn dump_os_disassembly() {
        use chip6502_core::{disassemble_at, instruction_len_at, Bus, FlatBus};
        let Some((os, _basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        assert_eq!(os.len(), 0x4000, "the OS ROM is 16 KB");
        let mut bus = FlatBus::new();
        for (offset, &byte) in os.iter().enumerate() {
            let offset = u16::try_from(offset).expect("checked above");
            bus.memory_write(0xC000 + offset, byte);
        }
        let mut out = String::new();
        let mut pc: u16 = 0xC000;
        while pc >= 0xC000 {                       // stops when pc wraps past $FFFF
            out.push_str(&disassemble_at(pc, &mut bus));
            out.push('\n');
            let opcode = bus.memory_read(pc);
            pc = pc.wrapping_add(u16::from(instruction_len_at(opcode)));
        }
        std::fs::write("os_disassembly.txt", out).expect("write os_disassembly.txt");
    }

    #[test]
    fn save_load_roundtrip_preserves_program() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("save_load");
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &root);

        run_basic_and_capture(&mut bbc,
            "10 PRINT 6*7\rSAVE \"MYPROG\"\rNEW\rLOAD \"MYPROG\"\rRUN\r",
            5_000_000,
        );
        let screen = bbc.bus().screen_ram_mode7();
        assert!(screen.windows(2).any(|w| w == b"42"),
                "no 42 from RUN in screen memory");
        assert!(root.join("MYPROG").exists());
        assert!(root.join("MYPROG.inf").exists());
    }

    #[test]
    fn eof_hash_works_on_a_hostfs_channel() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("eof_hash");
        std::fs::write(root.join("F"), b"AB").unwrap();
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &root);

        // 64 characters and RETURN: 65 x 60,000 = 3,900,000 steps to type.
        run_basic_and_capture(&mut bbc,
            "C=OPENIN \"F\":P%=EOF#C:A=BGET#C:B=BGET#C:Q%=EOF#C:PRINT P%;\"/\";Q%",
            4_000_000,
        );
        let screen: Vec<u8> = bbc.bus().screen_ram_mode7().iter().map(|b| b & 0x7F).collect();
        assert!(screen.windows(4).any(|w| w == b"0/-1"),
                "EOF# should be FALSE before reading and TRUE after");
        assert!(!screen.windows(7).any(|w| w == b"Channel"), "the FSCV trap should answer");
    }

    /// SHIFT+BREAK in a folder with a text `!BOOT`: the boot command goes
    /// on to the OS, which looks for a tape, and the text is not run as
    /// machine code.
    #[test]
    fn shift_break_does_not_run_a_text_boot_file() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("shift_break");
        std::fs::write(root.join("!BOOT"), b"*CAT\r").unwrap();
        std::fs::write(root.join("!BOOT.inf"), b"$.!BOOT 00000000 00000000").unwrap();
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &root);
        for _ in 0..BOOT_STEPS { bbc.step(); }

        bbc.bus_mut().keyboard_mut().set(0, 0, true);      // SHIFT
        bbc.break_reset();
        for _ in 0..BOOT_STEPS { bbc.step(); }

        let screen: String = bbc.bus().screen_ram_mode7().iter()
            .map(|&b| char::from(b & 0x7F)).collect();
        assert!(screen.contains("Searching"), "screen: {screen:?}");
    }

    /// Proves `*RUN` of a HostFS file runs it on the real ROMs, in full,
    /// abbreviated and with the name glued to the verb, instead of
    /// reaching the cassette filing system. `HI` prints `Q` with OSWRCH
    /// and returns, so each command leaves `Q>` on the screen.
    #[test]
    fn star_run_runs_a_program() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("star_run");
        // LDA #'Q' : JSR OSWRCH : RTS
        std::fs::write(root.join("HI"), [0xA9, b'Q', 0x20, 0xEE, 0xFF, 0x60])
            .expect("write the program");
        std::fs::write(root.join("HI.inf"), "$.HI 00002000 00002000")
            .expect("write its .inf");
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &root);
        run_basic_and_capture(&mut bbc, "*RUN HI\r*R.HI\r*RUN\"HI\"", 5_000_000);

        let screen: String = bbc.bus().screen_ram_mode7().iter()
            // Bit 7 cleared, as the Mode 7 renderer clears it.
            .map(|&b| char::from(b & 0x7F))
            .collect();
        assert_eq!(screen.matches("Q>").count(), 3,
                   "expected three Q> on screen: {screen:?}");
        assert!(!screen.contains("Searching"), "{screen:?}");
    }

    #[test]
    fn star_load_loads_in_every_form() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("star_load");
        std::fs::write(root.join("D"), [0xA5]).expect("write the file");
        std::fs::write(root.join("D.inf"), "$.D 00003456 00003456").expect("write its .inf");
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &root);
        run_basic_and_capture(&mut bbc,
            "*LOAD D\rP.~?&3456\r?&3456=0\r\
             *L.D\rP.~?&3456\r?&3456=0\r\
             *LOAD\"D\"\rP.~?&3456\r\
             *LOAD D 3567\rP.~?&3567",
            9_000_000);

        let screen: String = bbc.bus().screen_ram_mode7().iter()
            .map(|&b| char::from(b & 0x7F))
            .collect();
        assert_eq!(screen.matches("A5").count(), 4, "{screen:?}");
        assert!(!screen.contains("Searching"), "{screen:?}");
        assert!(!screen.contains("Bad"), "{screen:?}");
    }

    /// Proves the OS hands HostFS a command it does not know, through
    /// FSCV with A = 3, and HostFS runs the program of that name from the
    /// library. `S.HI` prints `Q` with OSWRCH and returns, so BASIC's
    /// prompt follows it on the same line.
    #[test]
    fn star_command_runs_a_program_from_the_library() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("library_run");
        // LDA #'Q' : JSR OSWRCH : RTS
        std::fs::write(root.join("S.HI"), [0xA9, b'Q', 0x20, 0xEE, 0xFF, 0x60])
            .expect("write the program");
        std::fs::write(root.join("S.HI.inf"), "S.HI 00002000 00002000")
            .expect("write its .inf");
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &root);
        run_basic_and_capture(&mut bbc, "*LIB S\r*HI", 4_000_000);

        let screen: String = bbc.bus().screen_ram_mode7().iter()
            // Bit 7 cleared, as the Mode 7 renderer clears it.
            .map(|&b| char::from(b & 0x7F))
            .collect();
        assert!(screen.contains("Q>"), "expected Q> on screen: {screen:?}");
        assert!(!screen.contains("Bad command"), "{screen:?}");
    }

    #[test]
    fn cat_lists_saved_programs() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("cat");
        std::fs::write(root.join("PROG_A"), []).expect("write PROG_A");
        std::fs::write(root.join("PROG_B"), []).expect("write PROG_B");
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &root);
        let captured = run_basic_and_capture(&mut bbc, "*CAT", 2_000_000);
        assert!(captured.contains("PROG_A"), "{captured:?}");
        assert!(captured.contains("PROG_B"), "{captured:?}");
    }

    /// Test helper: write mono f32 samples as a 16-bit PCM WAV file.
    #[cfg(test)]
    fn write_wav(path: &str, samples: &[f32], sample_rate: u32) {
        use std::io::Write;
        if let Some(dir) = std::path::Path::new(path).parent() {
            std::fs::create_dir_all(dir).expect("create wav output dir");
        }
        let data_len = (samples.len() * 2) as u32;          // 2 bytes per sample
        let mut f = std::fs::File::create(path).expect("create wav file");

        f.write_all(b"RIFF").unwrap();
        f.write_all(&(36 + data_len).to_le_bytes()).unwrap();
        f.write_all(b"WAVE").unwrap();

        f.write_all(b"fmt ").unwrap();                      // the tag includes a space
        f.write_all(&16u32.to_le_bytes()).unwrap();         // fmt chunk length
        f.write_all(&1u16.to_le_bytes()).unwrap();          // format 1 = PCM
        f.write_all(&1u16.to_le_bytes()).unwrap();          // mono
        f.write_all(&sample_rate.to_le_bytes()).unwrap();
        f.write_all(&(sample_rate * 2).to_le_bytes()).unwrap();  // byte rate
        f.write_all(&2u16.to_le_bytes()).unwrap();          // block align
        f.write_all(&16u16.to_le_bytes()).unwrap();         // bits per sample

        f.write_all(b"data").unwrap();
        f.write_all(&data_len.to_le_bytes()).unwrap();
        for &s in samples {
            let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
            f.write_all(&v.to_le_bytes()).unwrap();
        }
    }

    #[test]
    #[ignore = "Layer 2 — writes .wav file for manual listen"]
    fn sound_capture_test_tone() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("sound_capture");
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &root);

        // Boot BASIC, then type "SOUND 1,-15,100,20"
        let mut wav_samples = Vec::new();
        let sample_rate = 44100.0;

        for _ in 0..BOOT_STEPS { bbc.step_with_paste(); }
        for c in "SOUND 1,-15,100,20\r".chars() { bbc.paste_char(c); }
        for _ in 0..2_000_000 {
            bbc.step_with_paste();
            wav_samples.extend(bbc.bus_mut().drain_audio_samples(1, sample_rate));
        }

        write_wav("test_output/sound_tone.wav", &wav_samples, sample_rate as u32);
    }

    /// Run cycles until the OS has reached BASIC's `>` prompt.
    const BOOT_CYCLES: u64 = 4_000_000;

    /// Type `text` and RETURN on a machine already at the `>` prompt,
    /// through the paste queue, and give BASIC time to run it.
    fn type_line(bbc: &mut BbcMicro, text: &str) {
        for ch in text.chars() { bbc.paste_char(ch); }
        bbc.paste_char('\r');
        let typing = (text.chars().count() as u64 + 1) * 60_000;
        for _ in 0..typing + 300_000 { bbc.step_with_paste(); }
    }

    /// The Mode 7 screen as 25 lines of text, control codes shown as spaces.
    fn screen_text(bbc: &BbcMicro) -> String {
        let ram = bbc.bus().screen_ram_mode7();
        let base = usize::from(bbc.bus().screen_start().wrapping_sub(0x7C00)) & 0x3FF;
        let mut text = String::new();
        for row in 0..25 {
            for col in 0..40 {
                let byte = ram[(base + row * 40 + col) & 0x3FF] & 0x7F;
                text.push(if byte >= 0x20 { char::from(byte) } else { ' ' });
            }
            text.push('\n');
        }
        text
    }

    /// The console capture holds the line as typed, but not BASIC's result:
    /// a program's output is read from the screen, not the console.
    #[test]
    fn typed_line_is_echoed_to_the_console_but_its_result_is_not() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        let console = run_basic_and_capture(&mut bbc, "PRINT 6*7", 1_500_000);
        assert!(console.contains("PRINT 6*7"), "console: {console:?}");
        assert!(!console.contains("42"), "console: {console:?}");
    }

    /// The F11 dump at the `>` prompt (Build 7): a full-screen text window,
    /// the cursor at column 1, and one screen start from the CRTC and the OS.
    #[test]
    fn f11_dump_at_the_prompt() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        for _ in 0..BOOT_STEPS { bbc.step(); }
        let dump = crate::mode7_dump(bbc.bus());
        assert!(dump.contains("left=$00(0) bottom=$18(24) right=$27(39) top=$00(0)"), "{dump}");
        assert!(dump.contains("cursor:      col=$01(1)"), "{dump}");
        assert!(dump.contains("CRTC screen_start = $7C00    OS window-area $350/$351 = $7C00"),
                "{dump}");
    }

    /// Build 6's milestone, typed key by key through the matrix: a `PRINT`,
    /// a program, its `RUN` and its `LIST`. CAPS LOCK is on at start-up, so
    /// every letter comes out as a capital.
    #[test]
    fn basic_milestone_typed_through_the_matrix() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        run_cycles(&mut bbc, BOOT_CYCLES);
        type_line(&mut bbc, "PRINT \"Hello\"");
        let screen = screen_text(&bbc);
        assert!(screen.contains(">PRINT \"HELLO\""), "{screen}");
        assert!(screen.contains("\nHELLO "), "{screen}");
        type_line(&mut bbc, "10 for i=1 to 5: print i: next");
        type_line(&mut bbc, "run");
        let screen = screen_text(&bbc);
        let numbers: Vec<&str> = screen.lines().map(str::trim)
            .filter(|l| l.parse::<u8>().is_ok()).collect();
        assert_eq!(numbers, ["1", "2", "3", "4", "5"], "{screen}");
        type_line(&mut bbc, "list");
        assert!(screen_text(&bbc).contains("FOR I=1 TO 5: PRINT I: NEXT"), "{}", screen_text(&bbc));
    }

    /// BREAK is a soft reset (Build 6): no "32K" banner line, and `OLD`
    /// brings back the program typed before it.
    #[test]
    fn break_keeps_the_program_for_old() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        run_cycles(&mut bbc, BOOT_CYCLES);
        type_line(&mut bbc, "10 print 42");
        bbc.break_reset();
        run_cycles(&mut bbc, BOOT_CYCLES);
        let screen = screen_text(&bbc);
        assert!(screen.contains("BBC Computer"), "{screen}");
        assert!(!screen.contains("32K"), "BREAK taken for a power-on:\n{screen}");
        type_line(&mut bbc, "old");
        type_line(&mut bbc, "list");
        assert!(screen_text(&bbc).contains("10 PRINT 42"), "{}", screen_text(&bbc));
    }

    /// Samples a second, as the sound tests below take them.
    const RATE: usize = 44_100;

    /// Run the machine for `millis` of emulated time (2,000 cycles a
    /// millisecond), taking samples at 44.1 kHz in step with the cycles run.
    fn sample_in_emulated_time(bbc: &mut BbcMicro, millis: u64) -> Vec<f32> {
        let mut samples = Vec::new();
        let mut cycles = 0u64;
        while cycles < millis * 2_000 {
            cycles += u64::from(bbc.step());
            let owed = usize::try_from(cycles * 44_100 / 2_000_000).unwrap_or(usize::MAX);
            let n = owed - samples.len();
            samples.extend(bbc.bus_mut().drain_audio_samples(n, 44_100.0));
        }
        samples
    }

    /// The indexes of the first and last samples that are not silence.
    fn sounding_span(samples: &[f32]) -> Option<(usize, usize)> {
        let first = samples.iter().position(|&s| s != 0.0)?;
        let last = samples.iter().rposition(|&s| s != 0.0)?;
        Some((first, last))
    }

    /// Boot to the prompt, type `line` and RETURN, and step until the
    /// paste is done.
    fn boot_and_type(bbc: &mut BbcMicro, line: &str) {
        for _ in 0..BOOT_STEPS { bbc.step_with_paste(); }
        for c in line.chars() { bbc.paste_char(c); }
        bbc.paste_char('\r');
        for _ in 0..(line.len() as u64 + 1) * 60_000 { bbc.step_with_paste(); }
    }

    /// The OS's start-up beep reaches the chip after the banner, and the
    /// chip is silent at the prompt (Build 18).
    #[test]
    fn startup_beep_then_silence_at_the_prompt() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &dev_host_root());
        let samples = sample_in_emulated_time(&mut bbc, 3_000);
        let (start, end) = sounding_span(&samples).expect("no start-up beep");
        assert!(end - start > RATE / 20 && end < 2 * RATE, "beep in samples {start} to {end}");
        let tail = &samples[5 * RATE / 2..];
        assert!(tail.iter().all(|&s| s == 0.0), "not silent at the prompt");
    }

    /// `SOUND 1,-15,100,20` plays one note for about a second, at the pitch
    /// the divider the OS writes predicts: 237 on chip channel 2, so
    /// 4,000,000 / (32 × 237) = 527 Hz (Build 18).
    #[test]
    fn sound_statement_plays_the_predicted_pitch_and_length() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &dev_host_root());
        boot_and_type(&mut bbc, "SOUND 1,-15,100,20");
        let samples = sample_in_emulated_time(&mut bbc, 2_000);
        let (start, end) = sounding_span(&samples).expect("no note");
        let length = end - start;
        assert!((RATE * 9 / 10..=RATE * 115 / 100).contains(&length), "note lasts {length} samples");
        assert_eq!(bbc.bus().sound.channel_period(2), 237);
        let note = &samples[start..=end];
        let cycles = note.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        let hz = cycles * RATE / length;
        assert!((520..=535).contains(&hz), "pitch {hz} Hz");
    }

    /// `SOUND 0,-15,5,20` plays a second of noise (Build 18).
    #[test]
    fn sound_channel_0_plays_a_second_of_noise() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &dev_host_root());
        boot_and_type(&mut bbc, "SOUND 0,-15,5,20");
        let samples = sample_in_emulated_time(&mut bbc, 2_000);
        let (start, end) = sounding_span(&samples).expect("no noise");
        assert!((RATE * 9 / 10..=RATE * 115 / 100).contains(&(end - start)),
                "noise lasts {} samples", end - start);
    }

    /// Boot, type one BASIC command, and return every byte the OS hands the
    /// sound chip while it runs. The OS puts the byte on System VIA port A
    /// (`$FE41` or `$FE4F`), then writes `$FE40` with the low nibble 0,
    /// which takes IC32 output 0, the chip's write enable, low. Reading the
    /// SHEILA log shows what the ROMs send, not what the chip model makes
    /// of it.
    fn sound_chip_bytes_for(os: &[u8], basic: &[u8], command: &str) -> Vec<u8> {
        let mut bbc = BbcMicro::new_for_tests(os, basic, &dev_host_root());
        for _ in 0..BOOT_STEPS { bbc.step_with_paste(); }
        bbc.bus_mut().drain_sheila_log().for_each(drop);   // drop the boot's writes and its beep

        for c in command.chars().chain(std::iter::once('\r')) { bbc.paste_char(c); }
        let mut port_a = 0u8;
        let mut chip_bytes = Vec::new();
        for _ in 0..3_000_000 {
            bbc.step_with_paste();
            for entry in bbc.bus_mut().drain_sheila_log() {
                let (true, Some(value)) = (entry.is_write, entry.value) else { continue };
                match entry.addr {
                    0xFE41 | 0xFE4F => port_a = value,
                    0xFE40 if value & 0x0F == 0x00 => chip_bytes.push(port_a),
                    _ => {}
                }
            }
        }
        chip_bytes
    }

    /// Assert that `command` writes latch bytes (bit 7 set) for
    /// `chip_channel`, in bits 6 and 5, and for no other channel.
    fn assert_sound_drives(command: &str, chip_channel: u8) {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let bytes = sound_chip_bytes_for(&os, &basic, command);
        let channels: Vec<u8> = bytes.iter()
            .filter(|&&b| b & 0x80 != 0)
            .map(|&b| (b >> 5) & 0x03)
            .collect();
        assert!(!channels.is_empty(), "{command}: no latch bytes reached the chip: {bytes:02X?}");
        assert!(channels.iter().all(|&c| c == chip_channel),
                "{command}: expected chip channel {chip_channel} only, \
                 bytes {bytes:02X?}, channels {channels:?}");
    }

    // SOUND's tone channels 1 to 3 reach the chip's tone channels in
    // reverse order, 2 to 0, and SOUND channel 0 the noise channel, 3
    // (Build 18).

    #[test]
    fn sound_1_drives_chip_channel_2() { assert_sound_drives("SOUND 1,-15,100,5", 2); }

    #[test]
    fn sound_2_drives_chip_channel_1() { assert_sound_drives("SOUND 2,-15,100,5", 1); }

    #[test]
    fn sound_3_drives_chip_channel_0() { assert_sound_drives("SOUND 3,-15,60,5", 0); }

    #[test]
    fn sound_0_drives_chip_channel_3_noise() { assert_sound_drives("SOUND 0,-15,4,5", 3); }

    /// Each `MODE` sets IC32 outputs 5 and 4, the screen size, to the
    /// values Build 16's table gives: (1, 0) for 20 KB from `$3000`,
    /// (0, 0) for 16 KB from `$4000`, (1, 1) for 10 KB from `$5800` and
    /// (0, 1) for 8 KB from `$6000`.
    #[test]
    fn mode_sets_screen_size_outputs_as_build_16_says() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        for mode in 0..=6u8 {
            let mut bbc = BbcMicro::new_for_tests(&os, &basic, &dev_host_root());
            for _ in 0..BOOT_STEPS { bbc.step_with_paste(); }
            type_line(&mut bbc, &format!("MODE {mode}"));
            let ic32 = bbc.bus().ic32();
            let outputs = ((ic32 >> 5) & 1, (ic32 >> 4) & 1);
            let book = match mode {
                0..=2 => (1, 0),
                3     => (0, 0),
                4 | 5 => (1, 1),
                _     => (0, 1),
            };
            assert_eq!(outputs, book, "MODE {mode}: (output 5, output 4)");
        }
    }

    /// With the real OS, each `MODE` leaves the CRTC and IC32 describing
    /// the picture Build 16's tables give.
    #[test]
    fn each_mode_sets_the_display_geometry() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &dev_host_root());
        run_cycles(&mut bbc, BOOT_CYCLES);
        for (mode, cells, rows, pitch, base) in [
            (0, 80, 32, 8, 0x3000), (3, 80, 25, 10, 0x4000),
            (4, 40, 32, 8, 0x5800), (6, 40, 25, 10, 0x6000),
        ] {
            type_line(&mut bbc, &format!("MODE {mode}"));
            let g = bbc.bus().display_geometry();
            assert_eq!((g.bytes_per_line, g.char_rows, g.row_pitch, g.region_base),
                       (cells, rows, pitch, base), "MODE {mode}");
            assert_eq!(bbc.bus().screen_start(), base, "MODE {mode} screen start");
            assert!(!bbc.bus().is_mode7(), "MODE {mode}");
        }
    }

    /// Build 12 at the prompt: `S.T` and `W.T` are two files, `GAME?` saves
    /// as `GAME_` and loads by its BBC name, `*DIR S` makes `SAVE "U"`
    /// write `S.U`, and `*HI` is `Bad command` until `*LIB S`.
    #[test]
    fn directories_and_names_at_the_prompt() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("b12_names");
        // LDA #'Q' : JSR OSWRCH : RTS
        std::fs::write(root.join("S.HI"), [0xA9, b'Q', 0x20, 0xEE, 0xFF, 0x60])
            .expect("write the program");
        std::fs::write(root.join("S.HI.inf"), "S.HI 00002000 00002000").expect("write its .inf");
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &root);
        run_cycles(&mut bbc, BOOT_CYCLES);
        type_line(&mut bbc, "10 PRINT 6*7");
        for name in ["S.T", "W.T", "GAME?"] {
            type_line(&mut bbc, &format!("SAVE \"{name}\""));
        }
        assert!(root.join("S.T").exists() && root.join("W.T").exists());
        let inf = std::fs::read_to_string(root.join("GAME_.inf")).expect("GAME_.inf saved");
        assert!(inf.starts_with("$.GAME? "), "{inf:?}");
        type_line(&mut bbc, "NEW");
        type_line(&mut bbc, "LOAD \"GAME?\"");
        type_line(&mut bbc, "CLS");
        type_line(&mut bbc, "RUN");
        assert!(screen_text(&bbc).contains("\n        42"), "{}", screen_text(&bbc));

        type_line(&mut bbc, "*DIR S");
        type_line(&mut bbc, "SAVE \"U\"");
        assert!(root.join("S.U").exists());
        type_line(&mut bbc, "*DIR");
        type_line(&mut bbc, "CLS");
        type_line(&mut bbc, "*HI");
        type_line(&mut bbc, "*LIB S");
        type_line(&mut bbc, "*HI");
        let screen = screen_text(&bbc);
        let rows: Vec<&str> = screen.lines().map(str::trim_end).collect();
        assert_eq!(&rows[0..5], [">*HI", "", "Bad command", ">*LIB S", ">*HI"], "{screen}");
        assert!(rows[5].starts_with("Q>"), "{screen}");
    }

    /// The HostFS ROM on the screen (Build 15): `HOSTFS` between the OS's
    /// line and BASIC's at boot, and `*HELP` prints it above `OS 1.20`.
    #[test]
    fn hostfs_rom_on_the_boot_screen_and_in_help() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &dev_host_root()).expect("ROM load");
        run_cycles(&mut bbc, BOOT_CYCLES);
        let screen = screen_text(&bbc);
        let rows: Vec<&str> = screen.lines().map(str::trim_end).collect();
        assert_eq!(&rows[1..8],
                   ["BBC Computer 32K", "", "HOSTFS", "", "BASIC", "", ">"], "{screen}");

        type_line(&mut bbc, "CLS");
        type_line(&mut bbc, "*HELP");
        let screen = screen_text(&bbc);
        let ours = screen.find("HOSTFS").expect("*HELP printed no HOSTFS");
        let os_line = screen.find("OS 1.20").expect("*HELP printed no OS 1.20");
        assert!(ours < os_line, "{screen}");
    }

    /// Build 15's `MKROM`, as shipped in `hostfs/`, run on the real ROMs in
    /// a folder of its own: it saves a 16 KB image the same as `HOSTFS.ROM`.
    #[test]
    fn mkrom_assembles_the_hostfs_rom() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("mkrom");
        for name in ["MKROM", "MKROM.inf"] {
            std::fs::copy(dev_host_root().join(name), root.join(name)).expect("copy MKROM");
        }
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &root);
        run_cycles(&mut bbc, BOOT_CYCLES);
        type_line(&mut bbc, "CHAIN \"MKROM\"");
        for _ in 0..2_000_000 { bbc.step_with_paste(); }
        assert!(!screen_text(&bbc).contains("rror"), "{}", screen_text(&bbc));

        let image = std::fs::read(root.join("HOSTFS")).expect("MKROM saved no HOSTFS");
        assert_eq!(image.len(), 0x4000);
        assert_eq!(image[6], 0x82, "ROM type: service entry, 6502 code");
        assert_eq!(&image[9..0x10], b"HOSTFS\0", "title");
        assert_eq!(&image[0x10..0x14], b"\0(C)", "copyright string");
        assert!(image == HOSTFS_ROM, "the image differs from roms/HOSTFS.ROM");
    }

    /// `*CAT` and `*INFO` print on the Mode 7 screen, and the prompt
    /// returns after each, an error included (Build 11).
    #[test]
    fn cat_and_info_print_on_the_screen() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("cat_screen");
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &root);
        run_cycles(&mut bbc, BOOT_CYCLES);
        type_line(&mut bbc, "10 PRINT \"HELLO\"");
        type_line(&mut bbc, "SAVE \"TEST\"");
        type_line(&mut bbc, "CLS");
        type_line(&mut bbc, "*CAT");
        type_line(&mut bbc, "*INFO TEST");
        type_line(&mut bbc, "*INFO GHOST");
        let screen = screen_text(&bbc);
        let rows: Vec<&str> = screen.lines().map(str::trim_end).collect();
        let length = std::fs::metadata(root.join("TEST")).expect("TEST saved").len();
        // BASIC starts an error message on a fresh line after a blank one.
        assert_eq!(&rows[0..8], [
            ">*CAT", "HostFS", "TEST", ">*INFO TEST",
            &format!("TEST     FFFF0E00 FFFF8023  {length:08X}"),
            ">*INFO GHOST", "", "File not found",
        ], "{screen}");
        assert_eq!(rows[8], ">", "{screen}");
    }

    /// HostFS failures typed at the prompt print as BBC errors, `OPENIN` of
    /// a missing file still gives 0, and `*KEY` passes on to the OS
    /// untouched (Build 11).
    #[test]
    fn hostfs_errors_print_as_bbc_errors() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("errors");
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &root);
        run_cycles(&mut bbc, BOOT_CYCLES);
        type_line(&mut bbc, "LOAD \"NOSUCH\"");
        type_line(&mut bbc, "SAVE \"A/B\"");
        type_line(&mut bbc, "PRINT OPENIN \"NOSUCH\"");
        type_line(&mut bbc, "*DELETE GHOST");
        type_line(&mut bbc, "*KEY 0 LIST|M");
        let screen = screen_text(&bbc);
        let rows: Vec<&str> = screen.lines().map(str::trim_end).collect();
        for expected in ["File not found", "Bad name", "         0", "File not found"] {
            assert!(rows.contains(&expected), "{expected:?}:\n{screen}");
        }
        let after_key = rows.iter().position(|r| r.starts_with(">*KEY 0")).expect("no *KEY line");
        assert_eq!(rows[after_key + 1], ">", "*KEY gave an error:\n{screen}");
    }

    /// Build 10's data-file program, typed in and run: it prints 5, ABCDE
    /// and C, and leaves a five-byte `DATA` with no `.inf`. Line 60 is then
    /// changed to use `EOF#`, which prints the same.
    #[test]
    fn data_file_program_prints_length_bytes_and_third_byte() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("data_file");
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &root);
        run_cycles(&mut bbc, BOOT_CYCLES);
        for line in [
            "10 C=OPENOUT \"DATA\"",
            "20 FOR I=1 TO 5:BPUT#C,64+I:NEXT",
            "30 CLOSE#C",
            "40 C=OPENIN \"DATA\"",
            "50 PRINT EXT#C",
            "60 REPEAT:PRINT CHR$BGET#C;:UNTIL PTR#C=EXT#C",
            "70 PTR#C=2:PRINT ' CHR$BGET#C",
            "80 CLOSE#C",
        ] {
            type_line(&mut bbc, line);
        }
        for line_60 in ["", "60 REPEAT:PRINT CHR$BGET#C;:UNTIL EOF#C"] {
            if !line_60.is_empty() { type_line(&mut bbc, line_60); }
            type_line(&mut bbc, "CLS");
            type_line(&mut bbc, "RUN");
            run_cycles(&mut bbc, 2_000_000);
            let screen = screen_text(&bbc);
            let rows: Vec<&str> = screen.lines().map(str::trim).collect();
            assert_eq!(&rows[1..4], ["5", "ABCDE", "C"], "{line_60}\n{screen}");
        }
        assert_eq!(std::fs::read(root.join("DATA")).expect("DATA written"), b"ABCDE");
        assert!(!root.join("DATA.inf").exists());
    }

    /// Build 9's sine wave program saved, cleared with `NEW`, loaded,
    /// listed and run, with the file the size `TOP-PAGE` gives and an
    /// `.inf` holding `PAGE` and BASIC's entry point.
    #[test]
    fn sine_wave_survives_save_new_load() {
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("sine");
        let mut bbc = BbcMicro::new_for_tests(&os, &basic, &root);
        run_cycles(&mut bbc, BOOT_CYCLES);
        for line in [
            "10 MODE 7",
            "20 PRINT CHR$(141);CHR$(131);\"     MODE 7 SINE WAVE\"",
            "30 PRINT CHR$(141);CHR$(131);\"     MODE 7 SINE WAVE\"",
            "35 FOR LOOP = 0 TO 10",
            "40 FOR X=0 TO 38",
            "50 Y=12+8*SIN(X/3)",
            "55 COLOR = X + LOOP",
            "60 PRINT TAB(X,Y);CHR$(145+(COLOR MOD 6));CHR$(255);",
            "65 NEXT",
            "70 NEXT",
            "80 END",
        ] {
            type_line(&mut bbc, line);
        }
        type_line(&mut bbc, "CLS:PRINT TOP-PAGE");
        let length: u64 = screen_text(&bbc)
            .lines()
            .next()
            .and_then(|l| l.trim().parse().ok())
            .unwrap_or_else(|| panic!("no length:\n{}", screen_text(&bbc)));
        type_line(&mut bbc, "SAVE \"SINE\"");
        let saved = std::fs::metadata(root.join("SINE")).expect("SINE saved").len();
        assert_eq!(saved, length, "file size against TOP-PAGE");
        assert_eq!(std::fs::read_to_string(root.join("SINE.inf")).expect("SINE.inf saved"),
                   "$.SINE FFFF0E00 FFFF8023");
        type_line(&mut bbc, "NEW");
        type_line(&mut bbc, "LOAD \"SINE\"");
        type_line(&mut bbc, "CLS");
        type_line(&mut bbc, "LIST");
        // LIST wraps long lines at 40 columns; join the rows to read them.
        let listing = screen_text(&bbc).replace('\n', "");
        assert_eq!(listing.matches("\"     MODE 7 SINE WAVE\"").count(), 2, "{listing}");
        assert!(listing.contains("55 COLOR = X + LOOP"), "{listing}");
        assert!(listing.contains("80 END"), "{listing}");
        type_line(&mut bbc, "RUN");
        run_cycles(&mut bbc, 20_000_000);
        let blocks = bbc.bus().screen_ram_mode7().iter().filter(|&&b| b == 0xFF).count();
        // A point's color code lands in the cell of the previous point's
        // block when both sit on one row, so fewer than 39 remain.
        assert!(blocks >= 20, "{blocks} solid blocks:\n{}", screen_text(&bbc));
        assert!(screen_text(&bbc).contains("MODE 7 SINE WAVE"), "{}", screen_text(&bbc));
    }

    /// Build 21's multi-mode program.
    const MULTI_MODE: [&str; 17] = [
        "10 MODE 4",
        "20 PRINT:PRINT:FOR I%=1 TO 12:PRINT \"MODE 4 TEXT, 40 COLUMNS ACROSS  \";I%:NEXT",
        "30 DIM S% 4480",
        "40 FOR A%=0 TO 4476 STEP 4:S%!A%=!(&5800+A%):NEXT",
        "50 MODE 5",
        "60 PRINT TAB(0,18);",
        "70 FOR I%=1 TO 12:COLOUR 1+I% MOD 3:PRINT \"MODE 5 TEXT \";I%:NEXT",
        "80 FOR A%=0 TO 4476 STEP 4:!(&5800+A%)=S%!A%:NEXT",
        "90 REPEAT",
        "100 *FX19",
        "110 ?&FE20=&88",
        "120 FOR C%=6 TO 4 STEP -1:?&FE21=C%:FOR D%=1 TO 2:NEXT:NEXT",
        "130 ?&FE21=7:?&FE20=&C4:?&FE21=3",
        "140 FOR D%=1 TO 2:NEXT:?&FE21=2",
        "150 FOR D%=1 TO 2:NEXT:?&FE21=1",
        "160 FOR D%=1 TO 2:NEXT:?&FE21=0",
        "170 UNTIL FALSE",
    ];

    /// Build 21's multi-mode program, fed in by `*EXEC`, is recorded as
    /// eight bars of color, with the change to Mode 5 between the two
    /// blocks of text.
    #[test]
    fn multi_mode_basic_program_is_recorded_in_bands() {
        use crate::video_modes_bitmap::bands_from_changes;
        use crate::video_palette::PHYSICAL_COLOURS;
        let Some((os, basic)) = roms() else { eprintln!("skipped: no ROMs"); return };
        let root = fresh_test_root("multi_mode");
        let text = MULTI_MODE.iter().chain(&["RUN"])
            .fold(String::new(), |text, line| text + line + "\r");
        std::fs::write(root.join("SPLIT"), text).expect("write the program");
        let mut bbc = BbcMicro::new(&os, &basic, HOSTFS_ROM, &root).expect("ROM load");
        boot_and_type(&mut bbc, "*EXEC SPLIT");
        run_cycles(&mut bbc, 30_000_000);

        for _ in 0..5 {
            let start = bbc.frames();
            while bbc.frames() == start { bbc.step(); }
            let top = bbc.bus().display_geometry().scan_lines_to_picture_top;
            let bands = bands_from_changes(bbc.display_changes_last_frame(), top, true);
            let summary: Vec<_> = bands.iter().map(|b| (b.first_line, b.bpp, b.palette[0])).collect();

            let colors: std::collections::HashSet<_> = bands.iter().map(|b| b.palette[0]).collect();
            assert_eq!(colors.len(), 8, "the eight bars: {summary:?}");
            assert!(PHYSICAL_COLOURS.iter().all(|c| colors.contains(c)), "{summary:?}");
            assert_eq!(bands.first().map(|b| b.bpp), Some(2), "Mode 5 carried over the interrupt");
            let change = bands.iter().find(|b| b.bpp == 2 && b.first_line > 0)
                .expect("a Mode 5 band below the top");
            assert!((110..=145).contains(&change.first_line), "{summary:?}");
        }
    }
}
