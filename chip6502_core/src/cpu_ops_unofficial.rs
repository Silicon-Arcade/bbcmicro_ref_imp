// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! Undocumented NMOS opcodes: the families the book's games use.
//!
//! The 27 undocumented NOPs read the operand their addressing mode names,
//! and the memory it addresses, then discard the value; the read matters,
//! because some SHEILA reads clear flags. `*SAX` stores A AND X, `*ASR` is
//! `AND #` then `LSR A`, and `*SLO` is `ASL` on memory then `ORA` of the
//! result into A. Every other undocumented opcode still goes to
//! `not_implemented`. A `*` before a mnemonic marks an undocumented opcode.
//!
//! Introduced in Book 2, Build 19 — Undocumented Opcodes.

use crate::cpu::Chip6502;
use crate::addressing::{AddressingMode};
use crate::Bus;
use crate::flags::StatusFlag;

impl Chip6502 {
    /// `*NOP` in any of six addressing modes: read the operand's address, if
    /// the mode names one, discard the value, and move PC past the
    /// instruction. No register or flag changes.
    pub(crate) fn nop_unofficial<B: Bus>(&mut self, mode: AddressingMode, bus: &mut B) {
        if !matches!(mode, AddressingMode::Implied) {
            let addr = self.resolve_addr(mode, bus);
            let _ = bus.memory_read(addr);
        }
        // Explicit PC advance — same pattern as LDA/STA/etc. Uses
        // AddressingMode::instruction_len(), which returns the FULL
        // instruction length in bytes (opcode + operand).
        self.pc = self.pc.wrapping_add(u16::from(mode.instruction_len()));
    }

    /// `*SLO`: `ASL` the byte in memory, write it back, then `ORA` the
    /// shifted byte into A. C is the bit shifted out; N and Z follow the new A.
    pub(crate) fn slo_unofficial<B: Bus>(&mut self, mode: AddressingMode, bus: &mut B) {
        let addr = self.resolve_addr(mode, bus);
        let value = bus.memory_read(addr);

        // ASL step
        let shifted = value.wrapping_shl(1);
        let carry_out = (value & 0x80) != 0;
        bus.memory_write(addr, shifted);
        self.set_flag(StatusFlag::Carry, carry_out);

        // ORA step
        self.a |= shifted;
        self.set_flag(StatusFlag::Zero, self.a == 0);
        self.set_flag(StatusFlag::Negative, (self.a & 0x80) != 0);
        self.pc = self.pc.wrapping_add(u16::from(mode.instruction_len()));
    }

    /// `*SAX`: store A AND X. No register or flag changes.
    pub(crate) fn sax_unofficial<B: Bus>(&mut self, mode: AddressingMode, bus: &mut B) {
        let addr = self.resolve_addr(mode, bus);
        let value = self.a & self.x;
        bus.memory_write(addr, value);
        self.pc = self.pc.wrapping_add(u16::from(mode.instruction_len()));
    }

    /// `*ASR #imm`: `AND #imm`, then `LSR A`. C is bit 0 of the AND's
    /// result; Z follows the new A, and N is always clear.
    pub(crate) fn asr_unofficial<B: Bus>(
        &mut self, _mode: AddressingMode, bus: &mut B
    ) {
        let imm = bus.memory_read(self.pc.wrapping_add(1));
        let anded = self.a & imm;
        self.set_flag(StatusFlag::Carry, (anded & 0x01) != 0);
        self.a = anded >> 1;
        self.set_flag(StatusFlag::Zero, self.a == 0);
        self.set_flag(StatusFlag::Negative, false);
        self.pc = self.pc.wrapping_add(2);
    }
}
