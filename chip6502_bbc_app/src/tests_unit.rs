// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! Unit tests for the application, one module per component.
//!
//! The home-folder tests call `choose` with made-up paths and a `has_roms`
//! that answers from a list, so no test reads or writes the file system.
//! They cover the order the three places are tried in, and the rule that a
//! `CHIP6502_HOME` with no `roms` folder is an error.
//!
//! The rendering tests are the exception: they boot the real ROMs from
//! `chip6502_bbc/roms/`, and pass with a note when the files are missing.
//!
//! Introduced in Build 2 — The Machine, Its Memory Map and Timing.

mod home_tests {
    use std::path::{Path, PathBuf};
    use crate::home::{choose, HomeError};

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    /// A `has_roms` that returns `true` only for the listed homes.
    fn roms_in(homes: &'static [&'static str]) -> impl Fn(&Path) -> bool {
        move |home| homes.iter().any(|h| home == Path::new(h))
    }

    #[test]
    fn env_var_wins_when_it_has_roms() {
        let home = choose(Some(p("/env")), vec![p("/exe")], roms_in(&["/env", "/exe"]));
        assert_eq!(home.ok(), Some(p("/env")));
    }

    #[test]
    fn env_var_without_roms_is_an_error_not_a_fallthrough() {
        let result = choose(Some(p("/env")), vec![p("/exe")], roms_in(&["/exe"]));
        assert!(
            matches!(result, Err(HomeError::EnvHasNoRoms { ref path }) if *path == p("/env")),
            "{result:?}"
        );
    }

    #[test]
    fn exe_folder_beats_checkout() {
        let home = choose(None, vec![p("/exe"), p("/checkout")],
            roms_in(&["/exe", "/checkout"]));
        assert_eq!(home.ok(), Some(p("/exe")));
    }

    #[test]
    fn checkout_is_the_last_resort() {
        let home = choose(None, vec![p("/exe"), p("/checkout")], roms_in(&["/checkout"]));
        assert_eq!(home.ok(), Some(p("/checkout")));
    }

    #[test]
    fn nothing_found_lists_every_place_tried_in_order() {
        let result = choose(None, vec![p("/exe"), p("/checkout")], roms_in(&[]));
        assert!(
            matches!(result, Err(HomeError::NotFound { ref tried })
                     if *tried == [p("/exe"), p("/checkout")]),
            "{result:?}"
        );
    }
}

/// The focus rule `handle_keyboard_input` applies each frame: unless a
/// text field has the keyboard, no widget keeps the focus, so the keys a
/// game uses cannot work the toolbar. Each test runs egui frames with no
/// window, with `Context::run`.
mod focus_tests {
    use egui::{Context, Event, Key, Modifiers, RawInput, TextEdit, TopBottomPanel};
    use crate::keyboard_egui::{release_focus, text_field_has_focus};

    /// One frame, in `AppState::update`'s order: the keyboard is handled
    /// before the panels are drawn. Returns whether a text field had the
    /// keyboard, and whether the button was clicked.
    fn frame(ctx: &Context, events: Vec<Event>, focus_field: bool) -> (bool, bool) {
        let (mut typing, mut clicked) = (false, false);
        let input = RawInput { events, ..Default::default() };
        // The frame's output (shapes, cursor, clipboard) has no window to go to.
        let _ = ctx.run(input, |ctx| {
            typing = text_field_has_focus(ctx);
            if !typing { release_focus(ctx); }
            TopBottomPanel::top("controls").show(ctx, |ui| {
                clicked |= ui.button("Reset").clicked();
                let field = ui.add(TextEdit::singleline(&mut String::new()));
                if focus_field { field.request_focus(); }
            });
        });
        (typing, clicked)
    }

    fn press(key: Key) -> Vec<Event> {
        vec![Event::Key { key, physical_key: None, pressed: true, repeat: false,
                          modifiers: Modifiers::NONE }]
    }

    /// Proves TAB then SPACE, both keys games use, do not click a button,
    /// and do not take the keyboard from the BBC.
    #[test]
    fn tab_then_space_does_not_click_a_button() {
        let ctx = Context::default();
        frame(&ctx, vec![], false);
        frame(&ctx, press(Key::Tab), false);
        assert!(ctx.memory(|m| m.focused()).is_some(), "egui gave TAB's focus to a widget");
        assert_eq!(frame(&ctx, press(Key::Space), false), (false, false));
        assert!(ctx.memory(|m| m.focused()).is_none());
    }

    /// Proves a text field that asked for the focus still has it two
    /// frames later.
    #[test]
    fn a_text_field_keeps_the_keyboard() {
        let ctx = Context::default();
        frame(&ctx, vec![], true);
        frame(&ctx, vec![], false);
        assert!(frame(&ctx, vec![], false).0);
    }
}

/// The host keyboard handler, driven through egui's own input path.
/// Each test plays a US-layout host's key presses as the events
/// egui-winit sends for them, one egui frame at a time, and checks which
/// cells of the BBC's matrix are down. The tests describe what the BBC
/// must see, not how the handler works it out.
mod host_keyboard_tests {
    use egui::{Event, Key, Modifiers};
    use chip6502_bbc::Keyboard;
    use crate::keyboard_egui::HostKeyboard;

    // BBC matrix cells, (row, col), from Build 6's matrix table.
    const SHIFT:        (usize, usize) = (0, 0);
    const CTRL:         (usize, usize) = (0, 1);
    const KEY_8:        (usize, usize) = (1, 5);
    const MINUS_EQUALS: (usize, usize) = (1, 7);
    const CURSOR_LEFT:  (usize, usize) = (1, 9);
    const KEY_2:        (usize, usize) = (3, 1);
    const CURSOR_UP:    (usize, usize) = (3, 9);
    const CAPS_LOCK:    (usize, usize) = (4, 0);
    const KEY_A:        (usize, usize) = (4, 1);
    const KEY_X:        (usize, usize) = (4, 2);
    const AT:           (usize, usize) = (4, 7);
    const COLON_STAR:   (usize, usize) = (4, 8);
    const RETURN:       (usize, usize) = (4, 9);
    const KEY_Z:        (usize, usize) = (6, 1);
    const SPACE:        (usize, usize) = (6, 2);
    const COPY:         (usize, usize) = (6, 9);
    const CURSOR_RIGHT: (usize, usize) = (7, 9);

    /// A host keyboard and the BBC matrix it drives. The action methods
    /// queue events; `frame` runs them through egui and the handler.
    struct Host {
        ctx:     egui::Context,
        handler: HostKeyboard,
        matrix:  Keyboard,
        mods:    Modifiers,
        focused: bool,
        events:  Vec<Event>,
    }

    impl Host {
        fn new() -> Self {
            Self {
                ctx:     egui::Context::default(),
                handler: HostKeyboard::default(),
                matrix:  Keyboard::new(),
                mods:    Modifiers::NONE,
                focused: true,
                events:  Vec::new(),
            }
        }

        /// SHIFT and CTRL reach egui as modifier state, not as key events.
        fn shift(&mut self, down: bool) -> &mut Self {
            self.mods.shift = down;
            self
        }

        fn ctrl(&mut self, down: bool) -> &mut Self {
            self.mods.ctrl = down;
            self.mods.command = down;   // egui-winit sets both off a Mac
            self
        }

        fn alt(&mut self, down: bool) -> &mut Self {
            self.mods.alt = down;
            self
        }

        /// A key going down, as egui-winit reports it: `key` is what the
        /// key means in the host layout, or the physical key when egui has
        /// no `Key` for that meaning (SHIFT+8, "*"); then the character it
        /// typed, which egui-winit leaves out while CTRL is held. A press of
        /// a key already down is the host's auto-repeat.
        fn press(&mut self, key: Key, physical: Key, text: Option<&str>) -> &mut Self {
            self.events.push(Event::Key {
                key,
                physical_key: Some(physical),
                pressed: true,
                repeat: false,          // egui works this out itself
                modifiers: self.mods,
            });
            if let Some(text) = text {
                if !self.mods.ctrl {
                    self.events.push(Event::Text(text.to_string()));
                }
            }
            self
        }

        fn release(&mut self, key: Key, physical: Key) -> &mut Self {
            self.events.push(Event::Key {
                key,
                physical_key: Some(physical),
                pressed: false,
                repeat: false,
                modifiers: self.mods,
            });
            self
        }

        /// A character that arrives with no key event, as the keypad's
        /// symbols do: egui has no `Key` for them.
        fn text_only(&mut self, text: &str) -> &mut Self {
            self.events.push(Event::Text(text.to_string()));
            self
        }

        /// The window losing focus on a host that sends no releases for
        /// the keys held: the event, and every later input unfocused.
        fn lose_focus(&mut self) -> &mut Self {
            self.focused = false;
            self.events.push(Event::WindowFocused(false));
            self
        }

        fn frame(&mut self) -> &mut Self {
            let raw = egui::RawInput {
                events:    std::mem::take(&mut self.events),
                modifiers: self.mods,
                focused:   self.focused,
                ..Default::default()
            };
            let (handler, matrix) = (&mut self.handler, &mut self.matrix);
            // The UI output is not needed: there is no UI.
            let _ = self.ctx.run(raw,
                |ctx| ctx.input(|input| handler.update(input, matrix)));
            self
        }

        fn frames(&mut self, n: usize) -> &mut Self {
            for _ in 0..n { self.frame(); }
            self
        }

        /// Every matrix cell that is down, in (row, col) order.
        fn down(&self) -> Vec<(usize, usize)> {
            let mut cells = Vec::new();
            for row in 0..8 {
                for col in 0..10 {
                    if self.matrix.is_down(row, col) { cells.push((row, col)); }
                }
            }
            cells
        }
    }

    #[test]
    fn shift_semicolon_is_the_bbc_colon_without_shift() {
        // egui reports this key as Colon, its meaning, not Semicolon.
        let mut host = Host::new();
        host.shift(true).frame();
        host.press(Key::Colon, Key::Semicolon, Some(":")).frame();
        assert_eq!(host.down(), [COLON_STAR]);
    }

    #[test]
    fn a_letter_is_down_while_held_and_up_once_released() {
        let mut host = Host::new();
        host.press(Key::A, Key::A, Some("a")).frame();
        assert_eq!(host.down(), [KEY_A]);
        host.frames(10);
        assert_eq!(host.down(), [KEY_A]);
        host.release(Key::A, Key::A).frame();
        assert_eq!(host.down(), []);
    }

    #[test]
    fn two_letters_held_together_are_both_down() {
        let mut host = Host::new();
        host.press(Key::Z, Key::Z, Some("z")).frame();
        host.press(Key::X, Key::X, Some("x")).frame();
        assert_eq!(host.down(), [KEY_X, KEY_Z]);
    }

    #[test]
    fn shift_alone_is_the_bbc_shift() {
        let mut host = Host::new();
        host.shift(true).frame();
        assert_eq!(host.down(), [SHIFT]);
    }

    #[test]
    fn an_uppercase_letter_is_shift_and_the_letter() {
        let mut host = Host::new();
        host.shift(true).frame();
        host.press(Key::A, Key::A, Some("A")).frame();
        assert_eq!(host.down(), [SHIFT, KEY_A]);
    }

    #[test]
    fn ctrl_and_a_letter_are_both_down() {
        let mut host = Host::new();
        host.ctrl(true).frame();
        host.press(Key::A, Key::A, Some("a")).frame();
        assert_eq!(host.down(), [CTRL, KEY_A]);
    }

    #[test]
    fn a_digit_is_its_own_key() {
        let mut host = Host::new();
        host.press(Key::Num8, Key::Num8, Some("8")).frame();
        assert_eq!(host.down(), [KEY_8]);
    }

    #[test]
    fn shift_8_is_the_bbc_star_not_an_open_bracket() {
        let mut host = Host::new();
        host.shift(true).frame();
        host.press(Key::Num8, Key::Num8, Some("*")).frame();
        assert_eq!(host.down(), [SHIFT, COLON_STAR]);
    }

    #[test]
    fn shift_2_is_the_bbc_at_key_without_shift() {
        let mut host = Host::new();
        host.shift(true).frame();
        host.press(Key::Num2, Key::Num2, Some("@")).frame();
        assert_eq!(host.down(), [AT]);
    }

    #[test]
    fn shift_quote_is_shift_2_on_the_bbc() {
        let mut host = Host::new();
        host.shift(true).frame();
        host.press(Key::Quote, Key::Quote, Some("\"")).frame();
        assert_eq!(host.down(), [SHIFT, KEY_2]);
    }

    #[test]
    fn equals_is_shift_minus_on_the_bbc() {
        let mut host = Host::new();
        host.press(Key::Equals, Key::Equals, Some("=")).frame();
        assert_eq!(host.down(), [SHIFT, MINUS_EQUALS]);
    }

    #[test]
    fn shift_pressed_while_a_letter_is_held_reaches_the_bbc() {
        let mut host = Host::new();
        host.press(Key::Z, Key::Z, Some("z")).frame();
        host.shift(true).frame();
        assert_eq!(host.down(), [SHIFT, KEY_Z]);
    }

    #[test]
    fn shift_pressed_while_space_is_held_reaches_the_bbc() {
        let mut host = Host::new();
        host.press(Key::Space, Key::Space, Some(" ")).frame();
        host.shift(true).frame();
        assert_eq!(host.down(), [SHIFT, SPACE]);
    }

    #[test]
    fn releasing_shift_before_8_never_shows_a_bare_8() {
        let mut host = Host::new();
        host.shift(true).frame();
        host.press(Key::Num8, Key::Num8, Some("*")).frame();
        host.shift(false).frame();
        assert!(!host.down().contains(&KEY_8));
        for _ in 0..2 {
            host.frame();
            assert!(!host.down().contains(&KEY_8));
        }
        host.frame();
        host.release(Key::Num8, Key::Num8).frame();
        assert_eq!(host.down(), []);
    }

    #[test]
    fn colon_released_after_shift_leaves_nothing_down() {
        let mut host = Host::new();
        host.shift(true).frame();
        host.press(Key::Colon, Key::Semicolon, Some(":")).frame();
        host.shift(false).frame();
        host.release(Key::Semicolon, Key::Semicolon).frame();
        assert_eq!(host.down(), []);
        host.frames(5);
        assert_eq!(host.down(), []);
    }

    #[test]
    fn a_key_the_host_auto_repeats_is_up_once_released() {
        let mut host = Host::new();
        host.press(Key::A, Key::A, Some("a")).frame();
        for _ in 0..30 {
            host.press(Key::A, Key::A, Some("a")).frame();
            host.frame();
        }
        assert_eq!(host.down(), [KEY_A]);
        host.release(Key::A, Key::A).frame();
        assert_eq!(host.down(), []);
    }

    #[test]
    fn return_cursor_and_copy_keys_use_their_own_cells() {
        let mut host = Host::new();
        host.press(Key::Enter, Key::Enter, None).frame();
        assert_eq!(host.down(), [RETURN]);
        host.release(Key::Enter, Key::Enter).frame();
        host.press(Key::ArrowUp, Key::ArrowUp, None).frame();
        assert_eq!(host.down(), [CURSOR_UP]);
        host.release(Key::ArrowUp, Key::ArrowUp).frame();
        host.press(Key::End, Key::End, None).frame();
        assert_eq!(host.down(), [COPY]);
    }

    // ----- Build 20, Stage 2: what the key events leave out -----

    #[test]
    fn a_character_with_no_key_event_taps_its_key() {
        // The keypad's "*".
        let mut host = Host::new();
        host.text_only("*").frame();
        assert_eq!(host.down(), [SHIFT, COLON_STAR]);
        host.frames(60);
        assert_eq!(host.down(), []);
    }

    #[test]
    fn shift_pressed_while_2_is_held_types_no_quote() {
        let mut host = Host::new();
        host.press(Key::Num2, Key::Num2, Some("2")).frame();
        host.shift(true).frame();
        assert_eq!(host.down(), [SHIFT]);
        host.shift(false).frame();
        assert_eq!(host.down(), []);
    }

    #[test]
    fn losing_focus_releases_every_key() {
        let mut host = Host::new();
        host.press(Key::A, Key::A, Some("a")).frame();
        host.lose_focus().frame();
        assert_eq!(host.down(), []);
    }

    #[test]
    fn a_host_repeat_after_shift_types_the_shifted_character() {
        let mut host = Host::new();
        host.press(Key::Num2, Key::Num2, Some("2")).frame();
        host.shift(true).frame();
        host.press(Key::Num2, Key::Num2, Some("@")).frame();
        assert_eq!(host.down(), [AT]);
        host.release(Key::Num2, Key::Num2).frame();
        assert_eq!(host.down(), [SHIFT]);
    }

    #[test]
    fn releasing_shift_while_8_is_held_types_no_colon() {
        let mut host = Host::new();
        host.shift(true).frame();
        host.press(Key::Num8, Key::Num8, Some("*")).frame();
        host.shift(false).frame();
        assert_eq!(host.down(), []);
    }

    // ----- Build 20, Stage 3: host keys for CTRL and CAPS LOCK -----

    #[test]
    fn arrow_right_also_presses_ctrl() {
        let mut host = Host::new();
        host.press(Key::ArrowRight, Key::ArrowRight, None).frame();
        assert_eq!(host.down(), [CTRL, CURSOR_RIGHT]);
    }

    #[test]
    fn arrow_left_presses_cursor_left_alone() {
        let mut host = Host::new();
        host.press(Key::ArrowLeft, Key::ArrowLeft, None).frame();
        assert_eq!(host.down(), [CURSOR_LEFT]);
    }

    #[test]
    fn alt_presses_caps_lock() {
        let mut host = Host::new();
        host.alt(true).frame();
        assert_eq!(host.down(), [CAPS_LOCK]);
        host.alt(false).frame();
        assert_eq!(host.down(), []);
    }
}

/// The app's own `render_framebuffer`, with no window: each test boots the
/// real ROMs, types a program the books print, and reads the framebuffer
/// it leaves. A test that cannot find the ROMs prints a note and passes.
mod render_dispatch_tests {
    use std::path::Path;
    use crate::{AppState, boot, keyboard_egui, FB_SIZE, FB_WIDTH};
    use chip6502_bbc::render_mode7_frame;

    /// An `AppState` on the checkout's ROMs, booted to the `>` prompt, or
    /// `None` when the ROMs are not there.
    fn booted_app() -> Option<AppState> {
        let home = Path::new(env!("CARGO_MANIFEST_DIR")).join("../chip6502_bbc");
        if !home.join("roms/OS120.ROM").exists() {
            return None;
        }
        let mut app = AppState {
            bbc:               boot(&home).ok()?,
            sheila_log_lines:  Vec::new(),
            show_sheila_log:   false,
            cpu_is_running:    false,
            host_keyboard:     keyboard_egui::HostKeyboard::default(),
            last_step_instant: None,
            console_lines:     Vec::new(),
            current_line:      String::new(),
            texture:           None,
            framebuffer:       vec![0u8; FB_SIZE],
            reveal:            false,
            audio:             None,
            stop_reason:       None,
        };
        let mut cycles = 0u64;
        while cycles < 4_000_000 { cycles += u64::from(app.bbc.step()); }
        Some(app)
    }

    /// Type `text` and RETURN through the paste queue, then let it run.
    fn type_line(app: &mut AppState, text: &str) {
        for ch in text.chars() { app.bbc.paste_char(ch); }
        app.bbc.paste_char('\r');
        let typing = (text.chars().count() as u64 + 1) * 60_000;
        for _ in 0..typing + 300_000 { app.bbc.step_with_paste(); }
    }

    /// Run `cycles` of the machine without the paste queue.
    fn run_cycles(app: &mut AppState, cycles: u64) {
        let mut done = 0u64;
        while done < cycles { done += u64::from(app.bbc.step()); }
    }

    fn lit(app: &AppState, x: usize, y: usize) -> bool {
        app.framebuffer[(y * FB_WIDTH + x) * 4] != 0
    }

    /// Whether any pixel in the rectangle is lit.
    fn ink(app: &AppState, xs: std::ops::Range<usize>, ys: std::ops::Range<usize>) -> bool {
        ys.flat_map(|y| xs.clone().map(move |x| (x, y))).any(|(x, y)| lit(app, x, y))
    }

    /// Mode 7 drawn into the 640-wide framebuffer is the 480-wide picture
    /// in its left 480 pixels, with nothing to the right.
    #[test]
    fn mode7_in_the_wide_framebuffer_matches_the_480_wide_picture() {
        let Some(mut app) = booted_app() else { eprintln!("skipped: no ROMs"); return };
        app.render_framebuffer();
        let mut narrow = vec![0u8; 480 * 500 * 4];
        let bus = app.bbc.bus();
        let frames = app.bbc.frames();
        let cursor = bus.mode7_cursor_cell().filter(|_| bus.cursor_lit(frames));
        render_mode7_frame(bus.screen_ram_mode7(), &mut narrow, bus.screen_start(),
                           frames, false, cursor, 480);
        assert!(narrow.chunks_exact(4).any(|p| p[0] != 0), "nothing drawn");
        for y in 0..500 {
            let wide = &app.framebuffer[y * FB_WIDTH * 4..][..480 * 4];
            assert_eq!(wide, &narrow[y * 480 * 4..][..480 * 4], "row {y} differs");
            assert!(!ink(&app, 480..FB_WIDTH, y..y + 1), "ink right of Mode 7 on row {y}");
        }
    }

    /// Build 16's `PLOT` program in Mode 4: four graphics units to a pixel
    /// each way, y up from the bottom, and nothing right of 320 pixels.
    #[test]
    fn mode4_plot_draws_a_climbing_line() {
        let Some(mut app) = booted_app() else { eprintln!("skipped: no ROMs"); return };
        for line in ["10 MODE 4", "20 FOR I=0 TO 255", "30   PLOT 69, I*2, I", "40 NEXT", "RUN"] {
            type_line(&mut app, line);
        }
        for _ in 0..3_000_000 { app.bbc.step_with_paste(); }
        app.render_framebuffer();
        for i in [0usize, 64, 128, 200, 255] {
            assert!(lit(&app, i * 2 / 4, 255 - i / 4), "point {i}");
        }
        assert!(!ink(&app, 320..FB_WIDTH, 0..256), "ink right of Mode 4's 320 pixels");
        assert!(ink(&app, 0..8, 0..16), "no prompt at the top");
    }

    /// Mode 0 shows 80 columns of text (Build 16).
    #[test]
    fn mode0_shows_80_columns() {
        let Some(mut app) = booted_app() else { eprintln!("skipped: no ROMs"); return };
        type_line(&mut app, "10 MODE 0");
        type_line(&mut app, "20 PRINT STRING$(8, \"1234567890\")");
        type_line(&mut app, "RUN");
        app.render_framebuffer();
        for cell in [0, 40, 79] {
            assert!(ink(&app, cell * 8..cell * 8 + 8, 0..8), "no digit in cell {cell}");
        }
        assert!(!ink(&app, 0..FB_WIDTH, 8..16), "the line after the digits is not blank");
        assert!(ink(&app, 0..8, 16..24), "no prompt two rows down");
    }

    /// Each text row has ink in its first 8 lines and none in its two-line
    /// gap, except under the cursor, which reaches into the gap in Mode 6.
    fn assert_rows_with_gaps(app: &AppState, rows: std::ops::Range<usize>) {
        let cursor = app.bbc.bus().bitmap_cursor().map(|c| (c.col * 8, c.row));
        for row in rows {
            let top = row * 10;
            assert!(ink(app, 0..320, top..top + 8), "row {row} is blank");
            let gap_ink = (0..FB_WIDTH)
                .filter(|&x| cursor.is_none_or(|(cx, cr)| cr != row || !(cx..cx + 8).contains(&x)))
                .any(|x| lit(app, x, top + 8) || lit(app, x, top + 9));
            assert!(!gap_ink, "gap below row {row} has ink");
        }
    }

    /// Mode 6's rows are ten lines apart, with a gap below each, before
    /// and after the screen scrolls (Build 16).
    #[test]
    fn mode6_rows_have_gaps_and_scroll() {
        let Some(mut app) = booted_app() else { eprintln!("skipped: no ROMs"); return };
        for line in ["10 MODE 6", "20 FOR I=1 TO 20", "30   PRINT \"Row \"; I", "40 NEXT", "RUN"] {
            type_line(&mut app, line);
        }
        app.render_framebuffer();
        assert_rows_with_gaps(&app, 0..21);          // 20 rows and the prompt

        type_line(&mut app, "20 FOR I=1 TO 25");
        type_line(&mut app, "RUN");
        app.render_framebuffer();
        assert_rows_with_gaps(&app, 0..25);          // scrolled once: 2 to 25, then >
    }

    /// Mode 0 scrolled past the end of its screen memory has text on every
    /// row, with no blank band where the read wraps (Build 16).
    #[test]
    fn mode0_scrolls_without_a_blank_band() {
        let Some(mut app) = booted_app() else { eprintln!("skipped: no ROMs"); return };
        type_line(&mut app, "MODE 0");
        type_line(&mut app, "FOR A = 0 TO 255 : PRINT A : NEXT");
        for _ in 0..2_000_000 { app.bbc.step_with_paste(); }
        app.render_framebuffer();
        assert_ne!(app.bbc.bus().screen_start(), 0x3000, "the screen never scrolled");
        for row in 0..32 {
            assert!(ink(&app, 0..640, row * 8..row * 8 + 8), "row {row} is blank");
        }
    }

    const BLACK: (u8, u8, u8) = (0, 0, 0);
    const RED:   (u8, u8, u8) = (255, 0, 0);
    const BLUE:  (u8, u8, u8) = (0, 0, 255);
    const CYAN:  (u8, u8, u8) = (0, 255, 255);
    /// The eight actual colors, in the order of their numbers, 0 to 7.
    const EIGHT: [(u8, u8, u8); 8] = [BLACK, RED, (0, 255, 0), (255, 255, 0),
                                      BLUE, (255, 0, 255), CYAN, (255, 255, 255)];

    fn rgb(app: &AppState, x: usize, y: usize) -> (u8, u8, u8) {
        let i = (y * FB_WIDTH + x) * 4;
        (app.framebuffer[i], app.framebuffer[i + 1], app.framebuffer[i + 2])
    }

    /// Build 17's mode-check program.
    const MODE_CHECK: [&str; 15] = [
        "10 M = ?&355",
        "20 IF M = 7 THEN PRINT \"MODE 7 - use Mode 7 test instead\" : END",
        "30 N = 2",
        "40 IF M = 1 OR M = 5 THEN N = 4",
        "50 IF M = 2 THEN N = 16",
        "60 CLS",
        "70 PRINT \"MODE \";M;\" - \";N;\" COLOURS\"",
        "80 PRINT \"01234567890123456789012345678901234567890123456789012345678901234567890123456789\"",
        "90 IF M = 3 OR M = 6 THEN PRINT \"TEXT-ONLY MODE - graphics test skipped\" : END",
        "100 W = 1280 / N",
        "110 FOR C = 0 TO N-1",
        "120   GCOL 0, C",
        "130   MOVE C*W, 300 : MOVE (C+1)*W, 300",
        "140   PLOT 85, C*W, 900 : PLOT 85, (C+1)*W, 900",
        "150 NEXT",
    ];

    fn run_mode_check(app: &mut AppState, mode: u8) {
        type_line(app, &format!("MODE {mode}"));
        type_line(app, "RUN");
        for _ in 0..3_000_000 { app.bbc.step_with_paste(); }
        app.render_framebuffer();
    }

    /// The scan line the bars are sampled on: graphics y 543, inside 300 to 900.
    const BAR_Y: usize = 120;

    /// The mode-check program in Modes 1, 5 and 2 draws its bars in the
    /// default palette's colors, across the width the mode fills, and its
    /// ruler wraps at 40, 20 and 20 columns (Build 17).
    #[test]
    fn mode_check_program_in_the_color_modes() {
        let Some(mut app) = booted_app() else { eprintln!("skipped: no ROMs"); return };
        for line in MODE_CHECK { type_line(&mut app, line); }

        run_mode_check(&mut app, 1);
        for (c, color) in [BLACK, RED, EIGHT[3], EIGHT[7]].into_iter().enumerate() {
            assert_eq!(rgb(&app, 80 + 160 * c, BAR_Y), color, "Mode 1 bar {c}");
        }
        assert!(ink(&app, 600..640, 16..24), "Mode 1: the ruler's second line is not full width");
        // The row below holds only the prompt and the cursor, two characters;
        // the bars' tops, graphics y 900, reach its last line, 31.
        assert!(!ink(&app, 32..640, 24..30), "Mode 1: the ruler took more than two lines");

        run_mode_check(&mut app, 5);
        for (c, color) in [BLACK, RED, EIGHT[3], EIGHT[7]].into_iter().enumerate() {
            assert_eq!(rgb(&app, 40 + 80 * c, BAR_Y), color, "Mode 5 bar {c}");
        }
        assert!(!ink(&app, 320..640, 0..256), "Mode 5: ink right of its 320 pixels");
        assert!(ink(&app, 300..320, 24..32), "Mode 5: the ruler's third line is not full width");

        run_mode_check(&mut app, 2);
        for c in 0..16 {
            let got = rgb(&app, 20 + 40 * c, BAR_Y);
            if c < 8 {
                assert_eq!(got, EIGHT[c], "Mode 2 bar {c}");
            } else {
                // A flashing color: either of its two, by the flash phase.
                let (base, inverse) = (EIGHT[c - 8], EIGHT[15 - c]);
                assert!(got == base || got == inverse, "Mode 2 bar {c}: {got:?}");
            }
        }
    }

    /// `VDU 19` recolors at once, a flashing color alternates with the
    /// Video ULA's flash bit, and `*FX9,0` then `*FX10,0` hold it in its
    /// second color (Build 17).
    #[test]
    fn vdu19_recolors_and_flashes_in_mode_1() {
        let Some(mut app) = booted_app() else { eprintln!("skipped: no ROMs"); return };
        for line in MODE_CHECK { type_line(&mut app, line); }
        run_mode_check(&mut app, 1);
        type_line(&mut app, "VDU 19, 0, 4, 0, 0, 0");
        app.render_framebuffer();
        assert_eq!(rgb(&app, 80, BAR_Y), BLUE, "logical 0 is not blue");

        type_line(&mut app, "VDU 19, 1, 9, 0, 0, 0");
        let mut seen = Vec::new();
        for _ in 0..40 {
            run_cycles(&mut app, 100_000);
            app.render_framebuffer();
            seen.push(rgb(&app, 240, BAR_Y));
        }
        assert!(seen.contains(&RED) && seen.contains(&CYAN), "no flash: {seen:?}");

        type_line(&mut app, "*FX9,0");
        for _ in 0..2_000_000 { app.bbc.step_with_paste(); }
        type_line(&mut app, "*FX10,0");
        for _ in 0..2_000_000 { app.bbc.step_with_paste(); }
        for _ in 0..10 {
            run_cycles(&mut app, 100_000);
            app.render_framebuffer();
            assert_eq!(rgb(&app, 240, BAR_Y), CYAN, "the flash did not hold cyan");
        }
    }

    /// The instant reveal (Build 17): a square drawn in a logical color set
    /// to black appears, in one palette write, once a key is pressed.
    #[test]
    fn instant_reveal_in_mode_1() {
        let Some(mut app) = booted_app() else { eprintln!("skipped: no ROMs"); return };
        for line in ["10 MODE 1", "20 VDU 19, 2, 0, 0, 0, 0", "30 GCOL 0, 2",
                     "40 MOVE 400, 300 : MOVE 880, 300",
                     "50 PLOT 85, 400, 700 : PLOT 85, 880, 700",
                     "60 PRINT \"Press a key\"", "70 A = GET", "80 VDU 19, 2, 3, 0, 0, 0", "RUN"] {
            type_line(&mut app, line);
        }
        for _ in 0..2_000_000 { app.bbc.step_with_paste(); }
        app.render_framebuffer();
        // The square's middle: graphics (640, 500), framebuffer (320, 130).
        assert_eq!(rgb(&app, 320, 130), BLACK, "the square shows before the key");
        type_line(&mut app, "X");
        app.render_framebuffer();
        assert_eq!(rgb(&app, 320, 130), EIGHT[3], "the square did not appear in yellow");
    }

    /// A palette change partway down the frame is drawn in bands, from the
    /// last frame's record, whenever the repaint comes (Build 21). Logical
    /// 0 is red from the top of each frame, then black after a delay.
    #[test]
    fn render_framebuffer_draws_a_mid_frame_palette_change_in_bands() {
        let Some(mut app) = booted_app() else { eprintln!("skipped: no ROMs"); return };
        type_line(&mut app,
            "MODE 4:REPEAT:A%=19:CALL &FFF4:?&FE21=6:FOR D%=1 TO 60:NEXT:?&FE21=7:UNTIL FALSE");
        for repaint in 0..8 {
            run_cycles(&mut app, 13_331);
            app.render_framebuffer();
            assert_eq!(rgb(&app, 300, 4), RED, "top, repaint {repaint}");
            assert_eq!(rgb(&app, 300, 250), BLACK, "bottom, repaint {repaint}");
        }
    }

    /// When the machine stops on an opcode the core does not model,
    /// `step_cpu` pauses it and names the opcode and address (Build 19).
    #[test]
    fn step_cpu_names_an_unemulated_opcode() {
        let Some(mut app) = booted_app() else { eprintln!("skipped: no ROMs"); return };
        type_line(&mut app, "?&2000=2:CALL &2000");
        app.cpu_is_running = true;
        app.step_cpu();
        assert!(!app.cpu_is_running, "the machine did not pause");
        assert_eq!(app.stop_reason.as_deref(),
                   Some("Stopped: opcode $02 at $2000 is not emulated"));
    }

    /// Render once the CRTC's blink has the cursor lit.
    fn render_with_cursor_lit(app: &mut AppState) {
        for _ in 0..64 {
            if app.bbc.bus().cursor_lit(app.bbc.frames()) { break; }
            run_cycles(app, 20_000);
        }
        app.render_framebuffer();
    }

    /// At the prompt the bitmap cursor is an underline one character wide,
    /// one cell in Mode 4, two in Mode 1, four in Mode 2, and three lines
    /// deep in Mode 6 (Build 17).
    #[test]
    fn bitmap_cursor_is_one_character_wide() {
        let Some(mut app) = booted_app() else { eprintln!("skipped: no ROMs"); return };
        for (mode, cells, lines) in [(4, 1, 7..8), (1, 2, 7..8), (2, 4, 7..8), (6, 1, 7..10)] {
            type_line(&mut app, &format!("MODE {mode}"));
            render_with_cursor_lit(&mut app);
            let c = app.bbc.bus().bitmap_cursor().expect("the cursor is on");
            assert_eq!(c.width, cells, "Mode {mode}: width");
            let pitch = app.bbc.bus().display_geometry().row_pitch;
            let x0 = c.col * 8;
            for y in lines.clone() {
                let y = c.row * pitch + y;
                assert!((x0..x0 + cells * 8).all(|x| lit(&app, x, y)),
                        "Mode {mode}: line {y} not inverted");
                assert!(!lit(&app, x0 + cells * 8, y), "Mode {mode}: cursor too wide");
            }
            assert!(!ink(&app, x0..x0 + cells * 8, c.row * pitch..c.row * pitch + 7),
                    "Mode {mode}: cursor drawn above its lines");
        }
    }
}
