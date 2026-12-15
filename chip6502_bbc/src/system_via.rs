// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! The System VIA: the 6522 that keeps the OS's time and reads its keyboard.
//!
//! The model holds every register, reproduces the side effects the OS relies
//! on (the flag clears on port, timer and IFR accesses, and the IER's set or
//! clear bit), counts both timers at the VIA's own 1 MHz, and reports its IRQ
//! output through `irq_pending`. IC32, the addressable latch on port B, is
//! stored for later builds to read. The shift register is stored but does not
//! shift, and the keyboard read is a stub that reports no key pressed.
//!
//! Introduced in Build 3 — The System VIA, First Interrupt, and Visible Boot Text.

/// The 6522 VIA at `$FE40`–`$FE5F`.
pub struct SystemVia {
    // Port registers
    pub(crate) ora:  u8,   // Output Register A
    pub(crate) orb:  u8,   // Output Register B
    pub(crate) ddra: u8,   // Data Direction Register A - 1 = output, 0 = input
    pub(crate) ddrb: u8,   // Data Direction Register B - 1 = output, 0 = input

    // Timer 1
    pub(crate) t1_counter: u16,
    pub(crate) t1_latch:   u16,
    pub(crate) t1_continuous: bool,   // ACR bit 6
    // One-shot mode: set by writing T1C-H, cleared when the interrupt happens.
    pub(crate) t1_pending: bool,

    // Timer 2 — one-shot only (no continuous mode on the 6522).
    // `t2_pending` is the chip's internal "fire on next underflow"
    // state: set by writing T2C-H, cleared when the underflow sets
    // IFR bit 5. The counter free-runs after underflow; without this
    // flag it would spuriously re-fire every 65536 ticks.
    pub(crate) t2_counter: u16,
    pub(crate) t2_latch_low: u8,
    pub(crate) t2_pending: bool,

    // Control
    pub(crate) acr: u8,    // Auxiliary Control Register
    pub(crate) pcr: u8,    // Peripheral Control Register
    pub(crate) sr:  u8,    // Shift Register (unimplemented; stored only)

    // Interrupts — only bits 0–6 are stored; bit 7 is computed
    pub(crate) ifr: u8,    // Interrupt Flag Register (bits 0–6 stored)
    pub(crate) ier: u8,    // Interrupt Enable Register (bits 0–6 stored)

    // Addressable latch IC32: 8 bits, set one at a time by writes to ORB.
    // Only stored for now: later builds read its bits.
    pub(crate) ic32: u8,
}

impl SystemVia {
    /// A VIA with every register zero, as the OS finds it before set-up.
    pub fn new() -> Self {
        SystemVia {
            ora: 0,
            orb: 0,
            ddra: 0,
            ddrb: 0,
            t1_counter: 0,
            t1_latch: 0,
            t1_continuous: false,
            t1_pending: false,
            t2_counter: 0,
            t2_latch_low: 0,
            t2_pending: false,
            acr: 0,
            pcr: 0,
            sr: 0,
            ifr: 0,
            ier: 0,
            ic32: 0,
        }
    }

    /// Read one register. `reg` is 0..=15. `port_a_input` is the value on
    /// the port A pins, whose bit 7 a read of port A returns.
    pub fn read(&mut self, reg: u8, port_a_input: u8) -> u8 {
        match reg {
            0x0 => {
                // Port B: output bits from ORB, input bits from pin state.
                // No joystick or speech chip modeled → default input pins to
                // 1 (inactive: fire buttons up, peripherals not asserting).
                let output_bits = self.orb & self.ddrb;
                let input_bits  = 0xFF & !self.ddrb;
                self.ifr &= !0x18;   // reading IRB clears CB1 (bit 4) and CB2 (bit 3)
                output_bits | input_bits
            }
            0x1 => {
                let val = self.read_ora(port_a_input);
                self.ifr &= !0x03;   // reading IRA clears CA1/CA2 IFR bits
                val
            }
            // $F is ORA/IRA without the handshake: no flags cleared.
            0xF => {
                self.read_ora(port_a_input)
            }
            0x2 => self.ddrb,
            0x3 => self.ddra,
            0x4 => {
                // Read T1C-L clears T1 IFR
                self.ifr &= !0x40;
                (self.t1_counter & 0xFF) as u8
            }
            0x5 => (self.t1_counter >> 8) as u8,    // reading T1C-H clears nothing
            0x6 => (self.t1_latch & 0xFF) as u8,
            0x7 => (self.t1_latch >> 8) as u8,
            // Reading T2C-L clears T2 IFR
            0x8 => { self.ifr &= !0x20; (self.t2_counter & 0xFF) as u8 }
            0x9 => (self.t2_counter >> 8) as u8,
            0xA => self.sr,
            0xB => self.acr,
            0xC => self.pcr,
            0xD => self.ifr_with_top_bit(),
            0xE => self.ier | 0x80,    // bit 7 always reads as 1
            _ => unreachable!()
        }
    }

    /// Write one register.
    pub fn write(&mut self, reg: u8, value: u8) {
        match reg {
            0x0 => {
                self.orb = value;
                // IC32 addressable latch — bits 0–2 select, bit 3 = data
                let bit = (value >> 3) & 0x01;
                let idx = value & 0x07;
                if bit != 0 {
                    self.ic32 |= 1 << idx;
                } else {
                    self.ic32 &= !(1 << idx);
                }
                self.ifr &= !0x18;   // writing ORB clears CB1 (bit 4) and CB2 (bit 3)
            }
            0x1 => {
                self.ora = value;
                self.ifr &= !0x03;   // writing ORA clears CA1/CA2 IFR bits
            },
            // $F is ORA/IRA without the handshake: no flags cleared.
            0xF => { self.ora = value; },
            0x2 => self.ddrb = value,
            0x3 => self.ddra = value,
            // Writing T1C-L only loads the low latch, as writing T1L-L (0x6) does.
            0x4 => self.t1_latch = (self.t1_latch & 0xFF00) | (value as u16),
            0x5 => {
                // Writing T1C-H: latch high, copy latch→counter, clear T1 IFR
                self.t1_latch = (self.t1_latch & 0x00FF) | ((value as u16) << 8);
                self.t1_counter = self.t1_latch;
                self.ifr &= !0x40;
                self.t1_pending = true;
            }
            0x6 => self.t1_latch = (self.t1_latch & 0xFF00) | (value as u16),
            0x7 => {
                // Writing T1L-H: latch high only, no copy to the counter; clears T1 IFR
                self.t1_latch = (self.t1_latch & 0x00FF) | ((value as u16) << 8);
                self.ifr &= !0x40;
            }
            0x8 => self.t2_latch_low = value,
            0x9 => {
                // Writing T2C-H: copy latch-low + value into the counter,
                // clear T2 IFR, and make one interrupt pending.
                self.t2_counter = ((value as u16) << 8) | (self.t2_latch_low as u16);
                self.ifr &= !0x20;
                self.t2_pending = true;
            }
            0xA => self.sr = value,
            0xB => {
                self.acr = value;
                self.t1_continuous = (value & 0x40) != 0;
            }
            0xC => self.pcr = value,
            0xD => { self.ifr &= !(value & 0x7F); }   // write-1-to-clear bits 0–6
            0xE => {
                // Bit 7 = direction: 1 = set the bits given, 0 = clear them.
                if value & 0x80 != 0 {
                    self.ier |= value & 0x7F;
                } else {
                    self.ier &= !(value & 0x7F);
                }
            }
            _ => unreachable!(),
        }
    }

    /// True if the VIA's IRQ line is asserted.
    pub fn irq_pending(&self) -> bool {
        (self.ifr & self.ier & 0x7F) != 0
    }

    /// End of frame: the CRTC's vertical sync output is wired to CA1.
    pub fn pulse_ca1(&mut self) {
        self.ifr |= 0x02;
    }

    /// A key down in the selected column: the keyboard drives CA2.
    pub fn pulse_ca2(&mut self) {
        self.ifr |= 0x01;   // IFR bit 0 is CA2
    }

    /// Port A as read: bits 0–6 as last written, bit 7 from the pins.
    fn read_ora(&self, port_a_input: u8) -> u8 {

        // PA7 always reflects external input — the chip doesn't gate
        // based on IC32 bit 3. The IC32 bit only controls whether
        // the column counter auto-runs (high) or is held (low);
        // that distinction lives in port_a_input().
        (self.ora & 0x7F) | (port_a_input & 0x80)
    }

    /// The IFR as read: bit 7 set when any enabled flag is set.
    fn ifr_with_top_bit(&self) -> u8 {
        let any = (self.ifr & self.ier & 0x7F) != 0;
        if any { self.ifr | 0x80 } else { self.ifr & 0x7F }
    }

    /// Advance the VIA by `ticks` of its own 1 MHz clock.
    pub fn tick(&mut self, ticks: u32) {
        for _ in 0..ticks {
            if self.t1_counter == 0 {
                // Underflow this tick. Continuous mode interrupts every time;
                // one-shot mode only on the first underflow after a T1C-H write.
                if self.t1_continuous || self.t1_pending {
                    self.ifr |= 0x40;
                    self.t1_pending = false;
                }
                if self.t1_continuous {
                    self.t1_counter = self.t1_latch;
                } else {
                    // One-shot: wraps to 0xFFFF and keeps counting
                    self.t1_counter = self.t1_counter.wrapping_sub(1);
                }
            } else {
                self.t1_counter -= 1;
            }

            // Timer 2 — timed-interrupt mode only (ACR bit 5 = 0), counting
            // the same clock as T1. In pulse-counting mode (bit 5 = 1) the
            // counter decrements on PB6 edges, which we don't model — leave
            // it frozen so the IER-vs-IFR "enabled but silent" diagnostic
            // flags the gap instead of running at silently wrong speed.
            if self.acr & 0x20 == 0 {
                if self.t2_counter == 0 {
                    // One-shot: only the first underflow after a T2C-H
                    // write sets IFR bit 5; the counter then free-runs
                    // (wraps to 0xFFFF) without re-firing.
                    if self.t2_pending {
                        self.ifr |= 0x20;
                        self.t2_pending = false;
                    }
                    self.t2_counter = self.t2_counter.wrapping_sub(1);
                } else {
                    self.t2_counter -= 1;
                }
            }
        }
    }
}
