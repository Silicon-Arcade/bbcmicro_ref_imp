// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! The machine: Book 1's processor joined to the BBC's bus and a file system.
//!
//! `BbcMicro` owns a `Chip6502` and a `BbcBus` side by side and lends the bus
//! to the processor for each instruction. `new` checks the two ROM images'
//! sizes, loads them, and only then resets, because reset reads the vector at
//! `$FFFC` through the bus. `step` copies each character sent to OSWRCH at
//! `$FFEE` for the console panel and lets the OS's routine run, then ticks
//! the System VIA at 1 MHz, pulses its CA1 input at the end of each frame,
//! and copies its interrupt output onto the processor's IRQ line. With
//! their log targets on, `step` also records each OSBYTE call
//! (`bbc::os::osbyte`) and samples the instructions run (`bbc::cpu::pc`).
//!
//! For tests, a paste queue types characters through the keyboard matrix
//! as the machine runs.
//!
//! Introduced in Build 2 — The Machine, Its Memory Map and Timing; the VIA,
//! the IRQ line and the OSWRCH trap in Build 3; the end-of-frame pulse in
//! Build 5; BREAK in Build 6; the paste queue in Build 7; the record of
//! mode and palette changes in Build 21.

use chip6502_core::{Bus, Chip6502, Registers};
use crate::bbc_bus::BbcBus;
use crate::hostfs::HostFs;
use crate::hostfs::DispatchResult;
use crate::video_mode_change_log::{DisplayChange, DisplayChangeLog};
use std::collections::VecDeque;
use std::path::Path;

pub use crate::sheila::SheilaEntry;

const OSWRCH_VECTOR: u16 = 0xFFEE;
const OSFILE_VECTOR: u16 = 0xFFDD;      // OSFILE's entry in the $FFxx jump table
const OSFIND_VECTOR: u16 = 0xFFCE;
const OSBGET_VECTOR: u16 = 0xFFD7;
const OSBPUT_VECTOR: u16 = 0xFFD4;
const OSARGS_VECTOR: u16 = 0xFFDA;
const OSGBPB_VECTOR: u16 = 0xFFD1;
const OSCLI_VECTOR:  u16 = 0xFFF7;
const OSBYTE_VECTOR: u16 = 0xFFF4;      // traced only; the OS's routine runs
const CYCLES_PER_VSYNC: u64 = 40_000;   // 1/50 s at 2 MHz
const CYCLES_PER_LINE: u64 = 128;       // 64 µs at 2 MHz

// The PC sampler's burst: with `bbc::cpu::pc` on, the first 30
// instructions of every 65,536 are disassembled into the log. Thirty
// consecutive instructions show a tight loop's shape, its branches and
// the calls it makes, where one sample would only locate it.
const PC_SAMPLE_BURST: u64 = 30;

// 2-7 cycles a step: 60k-210k cycles, 3-10 key scans each way. The
// release gap is as long as the press, so the OS reads every key going up
// before the same key goes down again (a gap of a tenth of the press,
// 3,000 steps, dropped one O of LOOP; pasted_doubled_keys_are_both_typed
// checks it)
const PASTE_KEY_DOWN_STEPS: u32 = 30_000;
const PASTE_KEY_UP_STEPS:   u32 = 30_000;   // release gap between keys
const PASTE_STEPS_PER_KEY:  u32 = PASTE_KEY_DOWN_STEPS + PASTE_KEY_UP_STEPS;

/// The emulated BBC Micro Model B: the processor and its bus.
pub struct BbcMicro {
    cpu: Chip6502,
    bus: BbcBus,
    fs:  HostFs,       // the filing system, one owned value
    via_cycle_carry: u32,   // a processor cycle left over from the last step, 0 or 1
    cycles_since_vsync: u64,
    // End-of-frame pulses since power-on: the clock for flash and cursor blink
    frames: u64,
    // Characters queued by paste_char for step_with_paste to type,
    // so tests can type without a window.
    paste_queue: VecDeque<char>,
    // 0 = idle; 1..=PASTE_KEY_DOWN_STEPS = key held; above that = release gap
    paste_step: u32,
    // The mode and palette changes in this frame and the last (Build 21)
    display_changes: DisplayChangeLog,
}

impl BbcMicro {
    /// Build the machine from 16 KB OS, BASIC and HostFS images, and reset
    /// it. BASIC goes in sideways slot 0 and the HostFS banner ROM in slot
    /// 1; HostFS serves the files in `host_root`.
    ///
    /// # Errors
    ///
    /// Returns a message if any of the three images is not 16,384 bytes long.
    pub fn new(os_rom: &[u8], basic_rom: &[u8], hostfs_rom: &[u8], host_root: &Path)
        -> Result<Self, String> {
        if os_rom.len() != 0x4000 {
            return Err(format!("OS ROM must be 16KB, got {}", os_rom.len()));
        }
        if basic_rom.len() != 0x4000 {
            return Err(format!("BASIC ROM must be 16KB, got {}", basic_rom.len()));
        }
        if hostfs_rom.len() != 0x4000 {
            return Err(format!("HostFS ROM must be 16KB, got {}", hostfs_rom.len()));
        }
        let mut bus = BbcBus::new();
        bus.load_os_rom(os_rom);
        tracing::info!(target: "bbc::cpu::rom", "loaded the OS ROM at $C000");
        bus.load_sideways_rom(0, basic_rom);
        tracing::info!(target: "bbc::cpu::rom", "loaded BASIC into sideways ROM slot 0");
        bus.load_sideways_rom(1, hostfs_rom);   // BASIC is slot 0; HostFS in slot 1
        tracing::info!(target: "bbc::cpu::rom", "loaded the HostFS ROM into sideways ROM slot 1");

        let mut cpu = Chip6502::new();
        cpu.reset(&mut bus);

        Ok(Self {
            cpu, bus,
            fs: HostFs::new(host_root.to_path_buf()),
            via_cycle_carry: 0, cycles_since_vsync: 0, frames: 0,
            paste_queue: VecDeque::new(), paste_step: 0,
            display_changes: DisplayChangeLog::new(),
        })
    }

    /// Build the machine as `new` does, for a test that names its own
    /// HostFS folder in `host_root`.
    ///
    /// # Panics
    ///
    /// Panics if either image is not 16,384 bytes long, so that a test
    /// with a bad ROM stops at once.
    pub fn new_for_tests(os_rom: &[u8], basic_rom: &[u8], host_root: &Path) -> Self {
        assert_eq!(os_rom.len(),    0x4000, "OS ROM must be 16KB");
        assert_eq!(basic_rom.len(), 0x4000, "BASIC ROM must be 16KB");
        let mut bus = BbcBus::new();
        bus.load_os_rom(os_rom);
        bus.load_sideways_rom(0, basic_rom);

        let mut cpu = Chip6502::new();
        cpu.reset(&mut bus);
        Self {
            cpu, bus, fs: HostFs::new(host_root.to_path_buf()),
            via_cycle_carry: 0,
            cycles_since_vsync: 0,
            frames: 0,
            paste_queue: VecDeque::new(),
            paste_step: 0,
            display_changes: DisplayChangeLog::new(),
        }
    }

    /// Run one instruction and return how many cycles it took.
    pub fn step(&mut self) -> u32 {
        self.bus.current_step = self.bus.current_step.wrapping_add(1);

        // The PC sampler. The `enabled!` check skips the disassembly, a
        // String per instruction, unless the target is on.
        if self.bus.current_step & 0xFFFF < PC_SAMPLE_BURST
            && tracing::enabled!(target: "bbc::cpu::pc", tracing::Level::TRACE)
        {
            let asm = chip6502_core::disassemble_at(self.cpu.registers().pc, &mut self.bus);
            tracing::trace!(
                target: "bbc::cpu::pc",
                step = self.bus.current_step,
                asm = %asm,
                "pc sample"
            );
        }

        match self.cpu.registers().pc {
            OSWRCH_VECTOR => {
                let byte = self.cpu.registers().a;
                self.bus.push_console_byte(byte);
                tracing::trace!(
                    target: "bbc::os::oswrch",
                    a = format_args!("{:02X}", byte),
                    "OSWRCH"
                );
            }
            OSFILE_VECTOR => {
                let (a, cb) = (self.cpu.registers().a,
                    u16::from_le_bytes([self.cpu.registers().x,
                                        self.cpu.registers().y]));
                let r = self.fs.handle_osfile(&mut self.bus, &mut self.cpu);
                self.trace_fs_trap("OSFILE", r, a, cb);
            }
            OSFIND_VECTOR => {
                let (a, cb) = (self.cpu.registers().a,
                    u16::from_le_bytes([self.cpu.registers().x,
                                        self.cpu.registers().y]));
                let r = self.fs.handle_osfind(&mut self.bus, &mut self.cpu);
                self.trace_fs_trap("OSFIND", r, a, cb);
            }
            OSBGET_VECTOR => {
                let (a, cb) = (self.cpu.registers().a,
                    u16::from_le_bytes([self.cpu.registers().x,
                                        self.cpu.registers().y]));
                let r = self.fs.handle_osbget(&mut self.bus, &mut self.cpu);
                self.trace_fs_trap("OSBGET", r, a, cb);
            }
            OSBPUT_VECTOR => {
                let (a, cb) = (self.cpu.registers().a,
                    u16::from_le_bytes([self.cpu.registers().x,
                                        self.cpu.registers().y]));
                let r = self.fs.handle_osbput(&mut self.bus, &mut self.cpu);
                self.trace_fs_trap("OSBPUT", r, a, cb);
            }
            OSARGS_VECTOR => {
                let (a, cb) = (self.cpu.registers().a,
                    u16::from_le_bytes([self.cpu.registers().x,
                                        self.cpu.registers().y]));
                let r = self.fs.handle_osargs(&mut self.bus, &mut self.cpu);
                self.trace_fs_trap("OSARGS", r, a, cb);
            }
            OSGBPB_VECTOR => {
                let (a, cb) = (self.cpu.registers().a,
                    u16::from_le_bytes([self.cpu.registers().x,
                                        self.cpu.registers().y]));
                let r = self.fs.handle_osgbpb(&mut self.bus, &mut self.cpu);
                self.trace_fs_trap("OSGBPB", r, a, cb);
            }
            OSCLI_VECTOR => {
                let (a, cb) = (self.cpu.registers().a,
                    u16::from_le_bytes([self.cpu.registers().x,
                                        self.cpu.registers().y]));
                let r = self.fs.handle_oscli(&mut self.bus, &mut self.cpu);
                self.trace_fs_trap("OSCLI", r, a, cb);
            }
            OSBYTE_VECTOR => {
                let (a, x, y) = (self.cpu.registers().a,
                                 self.cpu.registers().x,
                                 self.cpu.registers().y);
                // The caller's JSR pushed its own address + 2.
                let sp = self.cpu.registers().sp;
                let low  = self.bus.peek_ram(0x0100 | u16::from(sp.wrapping_add(1)));
                let high = self.bus.peek_ram(0x0100 | u16::from(sp.wrapping_add(2)));
                let caller = u16::from_le_bytes([low, high]).wrapping_sub(2);
                tracing::trace!(
                    target: "bbc::os::osbyte",
                    a = format_args!("{a:02X}"),
                    x = format_args!("{x:02X}"),
                    y = format_args!("{y:02X}"),
                    caller = format_args!("${caller:04X}"),
                    "OSBYTE"
                );
            }
            // FSCV, the filing system control vector at $021E, is a vector,
            // not a fixed entry point, so the trap matches wherever it points
            // now. The OS enters it with A = 1 to check whether a channel is at
            // the end of its file (OSBYTE &7F, BASIC's EOF#). A is checked
            // first, so the vector is read only when A = 1.
            pc if self.cpu.registers().a == 1 && pc == self.fscv_target() => {
                let x = self.cpu.registers().x;
                let r = self.fs.handle_fscv_eof(&mut self.cpu);
                self.trace_fs_trap("FSCV", r, 1, u16::from(x));
            }
            // With A = 3, a * command nothing else handled: HostFS runs
            // a program of that name from the current or library directory.
            pc if self.cpu.registers().a == 3 && pc == self.fscv_target() => {
                let cmd = u16::from_le_bytes([self.cpu.registers().x,
                                              self.cpu.registers().y]);
                let r = self.fs.handle_fscv_command(&mut self.bus, &mut self.cpu);
                self.trace_fs_trap("FSCV", r, 3, cmd);
            }
            _ => {}
        }
        let cycles = u32::from(self.cpu.step(&mut self.bus));

        // The VIA runs at 1 MHz, half the processor's rate: one tick per two cycles
        self.via_cycle_carry += cycles;
        self.bus.via_system.tick(self.via_cycle_carry / 2);
        self.via_cycle_carry %= 2;

        // End of frame: the CRTC's vertical sync, every 40,000 cycles
        self.cycles_since_vsync += u64::from(cycles);
        // Before the frame ends, so that the instruction that crosses the
        // end is recorded in the frame it ends. A change past the middle of
        // a line's displayed part belongs to the next line (Build 21,
        // Stage 3).
        let line_cycles = self.cycles_since_vsync + CYCLES_PER_LINE - self.half_displayed_cycles();
        self.display_changes.observe(line_cycles,
                                     self.bus.video_ula.mode_bits(),
                                     self.bus.video_ula.palette_slots());
        if self.cycles_since_vsync >= CYCLES_PER_VSYNC {
            self.cycles_since_vsync -= CYCLES_PER_VSYNC;
            self.end_display_frame();
            self.frames += 1;
            self.bus.via_system.pulse_ca1();
        }

        // The IRQ line is a level: mirror the VIA's output on every step
        if self.bus.via_system.irq_pending() {
            self.cpu.request_irq();
        } else {
            self.cpu.clear_irq();
        }
        cycles
    }

    /// Return from the trapped routine as its own RTS would have.
    fn synthesize_rts(&mut self) {
        let regs = self.cpu.registers();
        let low  = self.bus.memory_read(0x0100 | u16::from(regs.sp.wrapping_add(1)));
        let high = self.bus.memory_read(0x0100 | u16::from(regs.sp.wrapping_add(2)));
        let return_addr = (u16::from(high) << 8 | u16::from(low)).wrapping_add(1);
        self.cpu.set_sp(regs.sp.wrapping_add(2));
        self.cpu.set_pc(return_addr);
    }

    /// Where the filing system control vector, FSCV at $021E, points now.
    fn fscv_target(&self) -> u16 {
        u16::from_le_bytes([self.bus.peek_ram(0x021E), self.bus.peek_ram(0x021F)])
    }

    // Helper for logging OS-trap calls. If the trap was handled in
    // Rust, we synthesize an RTS to return to the caller. Otherwise
    // the CPU steps from wherever PC now is: code the handler wrote
    // (Redirected), or the OS's own routine (PassThrough).
    // Logs the call, A register, and control block address.
    fn trace_fs_trap(&mut self, call: &'static str, result: DispatchResult, a: u8,
        cb: u16) {
        match result {
            // Handled: work done purely in Rust — fake the RTS to unwind
            // to whoever called the vector.
            DispatchResult::Handled => self.synthesize_rts(),
            // Redirected: the handler moved PC (to the error block at
            // $0100, or the trampoline at $0A00); the CPU steps from there.
            // PassThrough: PC untouched at the vector; stepping runs MOS.
            // Both are "leave PC alone" — the next step acts.
            DispatchResult::Redirected | DispatchResult::PassThrough => {}
        }
        tracing::debug!(
            target: "bbc::os::fs",
            call,
            a = format_args!("{a:02X}"),
            cb = format_args!("${cb:04X}"),
            verdict = ?result,
            "fs trap"
        );
    }

    /// Queue one character for `step_with_paste` to type, as a key press
    /// and release through the keyboard matrix. `'\r'` or `'\n'` presses
    /// RETURN; a character the BBC's keyboard cannot type presses nothing.
    pub fn paste_char(&mut self, c: char) {
        self.paste_queue.push_back(c);
    }

    /// Move the paste queue on by one step, then run one instruction.
    /// With nothing queued it is `step` without the cycle count.
    pub fn step_with_paste(&mut self) {
        self.tick_paste();
        self.step();
    }

    /// The paste counter: press the next queued key, hold it for
    /// `PASTE_KEY_DOWN_STEPS`, release it, and wait `PASTE_KEY_UP_STEPS`.
    fn tick_paste(&mut self) {
        if self.paste_step == 0 {
            // Idle — grab next character if any
            if let Some(c) = self.paste_queue.pop_front() {
                self.set_key_for_char(c);
                self.paste_step = 1;
            }
        } else if self.paste_step < PASTE_KEY_DOWN_STEPS {
            self.paste_step += 1;
        } else if self.paste_step == PASTE_KEY_DOWN_STEPS {
            self.bus.keyboard_mut().clear_all();   // release the key
            self.paste_step += 1;
        } else if self.paste_step < PASTE_STEPS_PER_KEY {
            self.paste_step += 1;
        } else {
            self.paste_step = 0;
        }
    }

    /// Press the key, and SHIFT if needed, that types `c`, with every
    /// other key released.
    fn set_key_for_char(&mut self, c: char) {
        let kb = self.bus.keyboard_mut();
        kb.clear_all();
        match c {
            '\r' | '\n' => { kb.set(4, 9, true); }   // RETURN
            _ => {
                if let Some((row, col, shift)) = crate::keyboard::bbc_key_for_char(c) {
                    kb.set(row, col, true);
                    if shift { kb.set(0, 0, true); }   // BBC SHIFT
                }
            }
        }
    }

    /// BREAK: reset the processor and restart the frame count, keeping RAM
    /// and every device as they are.
    pub fn break_reset(&mut self) {
        self.cpu.reset(&mut self.bus);
        self.cycles_since_vsync = 0;
        self.end_display_frame();
        // Note: deliberately don't touch bus.ram — matches BBC
        // BREAK (soft reset) behavior, where RAM contents are
        // preserved across the reset.
    }

    /// End the change record's frame with the Video ULA's settings, which
    /// carry over into the next.
    fn end_display_frame(&mut self) {
        self.display_changes.end_frame(self.bus.video_ula.mode_bits(),
                                       self.bus.video_ula.palette_slots());
    }

    /// Half the cycles of a line that show screen memory: R1 cells, at two
    /// cycles a cell when Video ULA control bit 4, the top mode bit, selects
    /// the 1 MHz character clock and one at 2 MHz, held to the line's 128
    /// (Build 21, Stage 3).
    pub fn half_displayed_cycles(&self) -> u64 {
        let fast_clock = self.bus.video_ula.mode_bits() & 0b100 != 0;
        let cycles_per_cell = if fast_clock { 1 } else { 2 };
        let displayed = u64::from(self.bus.crtc.horizontal_displayed()) * cycles_per_cell;
        displayed.min(CYCLES_PER_LINE) / 2
    }

    /// The mode and palette changes of the last frame that finished, in
    /// line order: empty until the first frame has ended (Build 21).
    pub fn display_changes_last_frame(&self) -> &[DisplayChange] {
        self.display_changes.last_frame()
    }

    /// The number of 50 Hz frames the machine has run since power-on.
    /// The SAA5050's flash and the CRTC's cursor blink both count
    /// frames, so the renderers take their timing from this. BREAK does
    /// not reset it: `break_reset` restarts the cycles toward the next
    /// pulse, but the count carries on.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// The program counter.
    pub fn pc(&self) -> u16 {
        self.cpu.registers().pc
    }
    /// The opcode the core last met and does not model, with its address,
    /// or `None` since power-on or the last BREAK (Build 19).
    pub fn last_unimplemented_opcode(&self) -> Option<(u8, u16)> {
        self.cpu.last_unimplemented_opcode()
    }
    /// Test accessor: move the program counter.
    #[cfg(test)]
    pub(crate) fn set_pc(&mut self, addr: u16) {
        self.cpu.set_pc(addr);
    }
    /// A copy of the processor's registers, for the register panel.
    pub fn registers(&self) -> Registers {
        self.cpu.registers()
    }
    /// Returns a reference to the BBC's bus.
    pub fn bus(&self) -> &BbcBus {
        &self.bus
    }
    /// Returns a mutable reference to the BBC's bus.
    pub fn bus_mut(&mut self) -> &mut BbcBus {
        &mut self.bus
    }
}

/// The checkout's HostFS folder, for tests that boot a whole machine
/// with `BbcMicro::new`. Test-only: the shipped app finds its folder
/// at run time (see `chip6502_bbc_app/src/home.rs`).
#[cfg(test)]
pub(crate) fn dev_host_root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("hostfs")
}
