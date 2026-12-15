// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! The host's keys, as egui reports them, mapped to the BBC's keyboard matrix.
//!
//! `bbc_position_for` and `bbc_control_position` map an `egui::Key` to the
//! BBC key in the same place, as a matrix `(row, col)`. Every position comes
//! from the matrix table in Build 6's background section, which follows the
//! internal key numbers in *The Advanced User Guide for the BBC
//! Microcomputer* (pages 142–143). End stands in for COPY and F10 for f0.
//! `HostKeyboard` binds each host key, when it is pressed, to the BBC key
//! for the character it typed, or to its position when it typed none, and
//! rebuilds the matrix from the keys held every frame. A character with no
//! key event becomes a short tap, losing focus lets go of every key, and a
//! held digit or symbol is dropped when the host's SHIFT changes. Arrow
//! Right also presses CTRL, and Alt holds CAPS LOCK, because egui does not
//! reliably report either key.
//!
//! Introduced in Build 6 — Keyboard Matrix and the BBC BASIC Milestone;
//! Build 20 adds the taps, the focus and SHIFT rules, and the remaps.

use chip6502_bbc::Keyboard;

/// Positional key → BBC matrix `(row, col)`. Used for CTRL-combos
/// and as a fallback; printable characters normally go via
/// `chip6502_bbc::bbc_key_for_char` (the symbolic, layout-independent
/// path in the library).
pub fn bbc_position_for(key: egui::Key, _modifiers: egui::Modifiers)
    -> Option<(usize, usize)>
{
    use egui::Key::*;
    Some(match key {
        // Letters — (row, col) from the internal key numbers (AUG pp. 142-143)
        Q => (1, 0),  W => (2, 1),  E => (2, 2),  R => (3, 3),  T => (2, 3),
        Y => (4, 4),  U => (3, 5),  I => (2, 5),  O => (3, 6),  P => (3, 7),
        A => (4, 1),  S => (5, 1),  D => (3, 2),  F => (4, 3),  G => (5, 3),
        H => (5, 4),  J => (4, 5),  K => (4, 6),  L => (5, 6),
        Z => (6, 1),  X => (4, 2),  C => (5, 2),  V => (6, 3),  B => (6, 4),
        N => (5, 5),  M => (6, 5),

        // Digits
        Num0 => (2, 7),  Num1 => (3, 0),  Num2 => (3, 1),  Num3 => (1, 1),
        Num4 => (1, 2),  Num5 => (1, 3),  Num6 => (3, 4),  Num7 => (2, 4),
        Num8 => (1, 5),  Num9 => (2, 6),

        // Editing + whitespace
        Space    => (6, 2),
        Enter    => (4, 9),     // RETURN
        Backspace=> (5, 9),     // BBC's DELETE
        Tab      => (6, 0),
        Escape   => (7, 0),

        // Punctuation
        Minus     => (1, 7),
        Equals    => (1, 8),
        Semicolon => (5, 7),
        Comma     => (6, 6),
        Period    => (6, 7),
        Slash     => (6, 8),
        OpenBracket  => (3, 8),
        CloseBracket => (5, 8),
        Backslash    => (7, 8),

        // Cursor arrows: column 9 of rows 1, 2, 3 and 7 (AUG pp. 142-143)
        ArrowLeft  => (1, 9),   // $8C = cursor left
        ArrowDown  => (2, 9),   // $8E = cursor down
        ArrowUp    => (3, 9),   // $8F = cursor up
        ArrowRight => (7, 9),   // $8D = cursor right

        // Function keys
        F1 => (7, 1),  F2 => (7, 2),  F3 => (7, 3),
        F4 => (1, 4),
        F5 => (7, 4),  F6 => (7, 5),
        F7 => (1, 6),
        F8 => (7, 6),  F9 => (7, 7),

        _ => return None,
    })
}

/// Non-printable / special keys that don't arrive as text events:
/// cursor keys, RETURN, DELETE, TAB, ESCAPE, COPY, and the function
/// keys. Where a key has no natural BBC equivalent:
///   End -> BBC COPY
///   F10 -> BBC f0
///
/// CAPS LOCK is intentionally absent: egui does not deliver it as
/// a key event (the host OS owns the toggle).
pub fn bbc_control_position(key: egui::Key) -> Option<(usize, usize)> {
    use egui::Key::*;
    Some(match key {
        Enter     => (4, 9),   // RETURN
        Backspace => (5, 9),   // BBC DELETE
        Tab       => (6, 0),
        Escape    => (7, 0),

        ArrowRight => (7, 9),
        ArrowLeft  => (1, 9),
        ArrowDown  => (2, 9),
        ArrowUp    => (3, 9),

        F1 => (7, 1), F2 => (7, 2), F3 => (7, 3),
        F4 => (1, 4),
        F5 => (7, 4), F6 => (7, 5),
        F7 => (1, 6),
        F8 => (7, 6), F9 => (7, 7),

        // Judgement calls for keys with no direct BBC counterpart:
        End => (6, 9),    // -> BBC COPY
        F10 => (2, 0),    // -> BBC f0

        _ => return None,
    })
}

/// Whether one of the app's text fields has the keyboard. Not
/// `ctx.wants_keyboard_input()`, which is also true for a focused button.
pub fn text_field_has_focus(ctx: &egui::Context) -> bool {
    // egui keeps a TextEditState for every text field, and for nothing else.
    ctx.memory(|m| m.focused())
        .is_some_and(|id| egui::text_edit::TextEditState::load(ctx, id).is_some())
}

/// Take the focus from whatever widget has it. TAB gives it to a button,
/// and the next SPACE or RETURN would click that button.
pub fn release_focus(ctx: &egui::Context) {
    let focused = ctx.memory(|m| m.focused());
    if let Some(id) = focused {
        ctx.memory_mut(|m| m.surrender_focus(id));
    }
}

/// How many frames a character with no key event holds its BBC key:
/// long enough for the OS's keyboard scan to see it, too short for the
/// OS to auto-repeat it.
const TAP_FRAMES: u32 = 4;

/// The host keys that are down, and what each one holds down on the BBC.
#[derive(Default)]
pub struct HostKeyboard {
    held: Vec<HeldKey>,   // in the order pressed
    taps: Vec<Tap>,
}

/// A host key that is down.
struct HeldKey {
    /// The physical key, so the release finds it whatever SHIFT does
    /// meanwhile: egui reports SHIFT+; as Colon but ; alone as Semicolon.
    key:     egui::Key,
    binding: Binding,
    /// The host's SHIFT when the key typed a digit or symbol. Under the
    /// other SHIFT the key means a character only the host layout defines:
    /// SHIFT+2 is "@" on a US host, but """ on the BBC.
    typed_under_shift: Option<bool>,
}

/// A character that arrived with no key event, as the keypad's symbols
/// do, held for `TAP_FRAMES`.
struct Tap {
    binding:     Binding,
    frames_left: u32,
}

/// What one host key holds down on the BBC.
struct Binding {
    cells: Vec<(usize, usize)>,
    /// The BBC's SHIFT, where this key's character needs it set
    /// differently from the host's: SHIFT+; types ":" on a US host, and
    /// the BBC types ":" unshifted. `None` leaves the host's SHIFT alone.
    shift: Option<bool>,
}

impl Binding {
    /// A key by its position: its BBC key, and for Arrow Right a second
    /// one. Arrow Right also presses CTRL, which egui does not reliably
    /// report and some games (Arcadians) use for right. Arrow Left gets
    /// no CAPS LOCK beside it: pressed together, the OS loses the cursor
    /// left, and line editing needs it.
    fn by_position(key: egui::Key, mods: egui::Modifiers) -> Self {
        let mut cells: Vec<(usize, usize)> = bbc_control_position(key)
            .or_else(|| bbc_position_for(key, mods))
            .into_iter()
            .collect();
        if key == egui::Key::ArrowRight {
            cells.push((0, 1));   // BBC CTRL
        }
        Self { cells, shift: None }
    }

    /// A key by the character it typed, or `None` if the BBC has no key
    /// for that character.
    fn by_character(ch: char, host_shift: bool) -> Option<Self> {
        let (row, col, needs_shift) = chip6502_bbc::bbc_key_for_char(ch)?;
        Some(Self {
            cells: vec![(row, col)],
            shift: (needs_shift != host_shift).then_some(needs_shift),
        })
    }
}

impl HostKeyboard {
    /// Rebuild the BBC's keyboard matrix from this frame's egui input.
    pub fn update(&mut self, input: &egui::InputState, kb: &mut Keyboard) {
        // Characters are matched against the SHIFT the BBC's matrix holds this frame.
        let shift = input.modifiers.shift;
        // The key pressed by the event before, waiting for the character
        // it typed.
        let mut waiting: Option<egui::Key> = None;
        // The event before was the host's auto-repeat of a held key. The
        // OS repeats keys itself, so the repeat's character is ignored too.
        let mut after_repeat = false;

        for event in &input.events {
            match event {
                egui::Event::Key {
                    key, physical_key, pressed: true, modifiers, ..
                } => {
                    let key = physical_key.unwrap_or(*key);
                    // A press of a key already down is the host's auto-repeat.
                    after_repeat = self.held.iter().any(|h| h.key == key);
                    waiting = None;
                    if !after_repeat {
                        self.held.push(HeldKey {
                            key,
                            binding: Binding::by_position(key, *modifiers),
                            typed_under_shift: None,
                        });
                        waiting = Some(key);
                    }
                }
                egui::Event::Key { key, physical_key, pressed: false, .. } => {
                    let key = physical_key.unwrap_or(*key);
                    self.held.retain(|h| h.key != key);
                    waiting = None;
                    after_repeat = false;
                }
                egui::Event::Text(text) => {
                    for ch in text.chars() {
                        if let Some(key) = waiting {
                            if let Some(binding) = Binding::by_character(ch, shift) {
                                if let Some(held) =
                                    self.held.iter_mut().find(|h| h.key == key)
                                {
                                    held.binding = binding;
                                    held.typed_under_shift = (ch.is_ascii_digit()
                                        || ch.is_ascii_punctuation()).then_some(shift);
                                }
                            }
                            waiting = None;
                        } else if !after_repeat {
                            if let Some(binding) = Binding::by_character(ch, shift) {
                                self.taps.push(Tap {
                                    binding, frames_left: TAP_FRAMES
                                });
                            }
                        }
                    }
                }
                // Off Windows and X11, a key released in another window
                // sends no release here.
                egui::Event::WindowFocused(false) => {
                    self.held.clear();
                    self.taps.clear();
                }
                _ => {}
            }
        }

        // A digit or symbol is forgotten once the host's SHIFT changes, so
        // the BBC never types a character the host key does not mean. If the
        // host repeats the key, the repeat arrives as a new press with the
        // new character. Letters and SPACE are kept: SHIFT means the same to
        // both machines there, and games hold them while pressing SHIFT.
        self.held.retain(|h| h.typed_under_shift != Some(!shift));

        self.apply(input.modifiers, kb);
        self.taps.retain_mut(|tap| {
            tap.frames_left -= 1;
            tap.frames_left > 0
        });
    }

    /// Set the matrix to the keys held and tapped. The most recent key
    /// whose character needs its own SHIFT determines the BBC's SHIFT;
    /// otherwise the host's passes through. The host's CTRL always does,
    /// and the host's Alt holds the BBC's CAPS LOCK.
    fn apply(&self, mods: egui::Modifiers, kb: &mut Keyboard) {
        let bindings = || self.held.iter()
            .map(|h| &h.binding)
            .chain(self.taps.iter().map(|t| &t.binding));

        kb.clear_all();
        // Matrix cell (0, 0) is SHIFT and (0, 1) is CTRL.
        if bindings()
            .rev()
            .find_map(|b| b.shift)
            .unwrap_or(mods.shift)
        {
            kb.set(0, 0, true);
        }
        if mods.ctrl { kb.set(0, 1, true); }
        // egui 0.28 never reports the host's Caps Lock key, so Alt stands
        // in for the BBC's CAPS LOCK, which Zalaga and Arcadians use for left.
        if mods.alt { kb.set(4, 0, true); }
        for binding in bindings() {
            for &(row, col) in &binding.cells {
                kb.set(row, col, true);
            }
        }
    }
}
