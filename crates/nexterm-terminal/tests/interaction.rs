use nexterm_terminal::{
    Button, CursorShape, Hit, Key, Mode, Mouse, MouseAction, MouseEncoding, Size, Terminal,
    Tracking, ViewAction, clean_paste,
};

fn hit(col: usize, row: usize, right: bool) -> Hit {
    Hit { col, row, right }
}

fn select(term: &mut Terminal, a: Hit, b: Hit) -> String {
    term.view(ViewAction::Start(a, 1));
    term.view(ViewAction::Extend(b));
    term.selected_text().unwrap_or_default()
}

#[test]
fn selection_joins_soft_wraps_preserves_hard_lines_and_snaps_to_cjk() {
    let mut t = Terminal::new(Size::new(8, 5));
    t.feed("abcde中文e\u{301}\r\n第二行\r\n\r\nend".as_bytes());
    let first = hit(0, 0, false);
    let last = hit(2, 4, true);
    let expected = "abcde中文e\u{301}\n第二行\n\nend";
    assert_eq!(select(&mut t, first, last), expected);
    assert_eq!(select(&mut t, last, first), expected);
    assert_eq!(select(&mut t, hit(6, 0, false), hit(6, 0, true)), "中");
    assert_eq!(t.frame().highlights[0], Some(5..7));
    assert_eq!(
        select(&mut t, hit(1, 1, false), hit(2, 1, true)),
        "文e\u{301}"
    );
    assert!(t.view(ViewAction::Clear));
    assert_eq!(t.selected_text(), None);
}

#[test]
fn double_and_triple_click_respect_words_logical_lines_and_hidden_text() {
    let mut t = Terminal::new(Size::new(10, 5));
    t.feed("go 中文 demo123\r\n\x1b[8msecret\x1b[28m OK".as_bytes());
    t.view(ViewAction::Start(hit(2, 1, false), 2));
    assert_eq!(t.selected_text().as_deref(), Some("demo123"));
    t.view(ViewAction::Start(hit(2, 1, false), 3));
    assert_eq!(t.selected_text().as_deref(), Some("go 中文 demo123"));
    t.view(ViewAction::Start(hit(1, 2, false), 3));
    assert_eq!(t.selected_text().as_deref(), Some("       OK"));
    assert!(!t.frame().text().contains("secret"));
    t.resize(Size::new(17, 4));
    assert!(t.selected_text().is_none());
}

#[test]
fn double_click_separates_keys_and_chinese_punctuation() {
    let mut t = Terminal::new(Size::new(40, 3));
    t.feed("reply=中文输入测试，下一项。".as_bytes());
    for (col, text) in [(1, "reply"), (8, "中文输入测试"), (21, "下一项")] {
        t.view(ViewAction::Start(hit(col, 0, false), 2));
        assert_eq!(t.selected_text().as_deref(), Some(text));
    }
}

#[test]
fn review_tracks_output_crosses_viewports_and_survives_close() {
    let mut t = Terminal::new(Size::new(22, 3));
    t.feed(b"one\r\ntwo\r\nthree\r\nfour\r\nfive");
    assert_eq!(t.frame().history, 2);
    t.view(ViewAction::Top);
    t.view(ViewAction::Start(hit(0, 1, false), 1));
    t.view(ViewAction::Bottom);
    t.view(ViewAction::Extend(hit(3, 1, true)));
    assert_eq!(t.selected_text().unwrap(), "two\nthree\nfour");
    t.view(ViewAction::Offset(1));
    let before = t.frame();
    t.feed(b"\r\nsix");
    assert_eq!(t.frame().offset, 2);
    assert_eq!(t.frame().text(), before.text());
    assert_eq!(t.selected_text().unwrap(), "two\nthree\nfour");
    let mut review = t.into_scrollback();
    assert!(review.view(ViewAction::PageDown));
    assert_eq!(review.frame().line(2), "six");
    assert!(review.view(ViewAction::PageUp));
    assert_eq!(review.frame().line(0), "one");
    assert_eq!(review.selected_text().unwrap(), "two\nthree\nfour");
    review.resize(Size::new(12, 4));
    assert_eq!(review.frame().size, Size::new(12, 4));
}

#[test]
fn select_all_includes_history_without_inactive_screen_or_unused_rows() {
    let mut t = Terminal::new(Size::new(12, 3));
    assert!(!t.view(ViewAction::SelectAll));
    t.feed("first\r\n第二行\r\nthird\r\nfourth\r\n".as_bytes());
    t.view(ViewAction::Top);
    assert!(t.view(ViewAction::SelectAll));
    assert_eq!(
        t.selected_text().as_deref(),
        Some("first\n第二行\nthird\nfourth")
    );
    t.feed(b"\x1b[?1049h\x1b[Hvim");
    assert!(t.view(ViewAction::SelectAll));
    assert_eq!(t.selected_text().as_deref(), Some("vim"));
    t.feed(b"\x1b[?1049l");
    let mut offline = t.into_scrollback();
    assert!(offline.view(ViewAction::SelectAll));
    assert_eq!(
        offline.selected_text().as_deref(),
        Some("first\n第二行\nthird\nfourth")
    );
}

#[test]
fn closing_rotated_history_preserves_visible_cells_and_keeps_the_new_limit() {
    let mut term = Terminal::with_history(Size::new(12, 4), 1200);
    for i in 0..2345 {
        term.feed(format!("行{i:04}\r\n").as_bytes());
    }
    term.view(ViewAction::Top);
    term.view(ViewAction::History(7));
    term.feed("末行".as_bytes());
    term.view(ViewAction::Top);
    term.view(ViewAction::SelectAll);
    let selection = term.selected_text().unwrap();
    assert_eq!(selection.lines().count(), 11);
    assert!(selection.starts_with("行2335\n"));
    assert!(selection.ends_with("行2344\n末行"));
    let original = term.frame();
    let mut closed = term.into_scrollback();
    assert_eq!(closed.frame(), original);
    assert_eq!(closed.selected_text().as_ref(), Some(&selection));
    closed.view(ViewAction::Bottom);
    assert_eq!(closed.frame().line(3), "末行");
    closed.resize(Size::new(13, 5));
    closed.view(ViewAction::SelectAll);
    assert_eq!(closed.selected_text().as_ref(), Some(&selection));
}

#[test]
fn history_limit_can_be_reached_and_cleared_without_overflow() {
    let mut t = Terminal::new(Size::new(15, 3));
    for i in 0..5_120 {
        t.feed(format!("log-{i}\r\n").as_bytes());
    }
    t.view(ViewAction::Offset(usize::MAX));
    t.scroll(i32::MAX);
    assert_eq!(t.frame().offset, 5000);
    assert_eq!(t.frame().history, 5000);
    t.scroll(i32::MIN);
    assert_eq!(t.frame().offset, 0);
    t.feed(b"\x1b[3J");
    assert_eq!(t.frame().history, 0);
}

#[test]
fn a_hidden_cursor_still_anchors_input_without_painting_a_caret() {
    let mut t = Terminal::new(Size::new(20, 4));
    t.feed(b"\x1b[?25l\x1b[2;10H");
    assert_eq!(t.frame().cursor, None);
    assert_eq!(t.frame().input_position, (9, 1));
    t.feed("中".as_bytes());
    assert_eq!(t.frame().input_position, (11, 1));
    t.feed(b"\x1b[?25h");
    assert_eq!(t.frame().cursor, Some((11, 1)));
}

#[test]
fn alternate_screen_releases_mouse_and_restores_the_prompt_across_fragments() {
    let mut t = Terminal::new(Size::new(60, 8));
    t.feed("终端 $ ".as_bytes());
    let prompt = t.frame().text();
    for b in b"\x1b[?1049h\x1b[?1h\x1b[?1002h\x1b[?1006h\x1b[?1004h\x1b[?2004h\x1b[5 q\x1b[1;1H" {
        t.feed(&[*b]);
    }
    let f = t.frame();
    assert!(f.mode.alternate && f.mode.application_cursor && f.mode.bracketed_paste);
    assert!(f.mode.focus_reporting);
    assert_eq!(f.mode.mouse, Tracking::Drag);
    assert_eq!(f.mode.mouse_encoding, MouseEncoding::Sgr);
    assert_eq!(f.cursor_shape, CursorShape::Beam);
    assert_eq!(t.feed(b"\x1b[6n"), b"\x1b[1;1R");
    t.feed("\x1b[3;9m中\x1b[m\x1b[H\x1b[2 q".as_bytes());
    let f = t.frame();
    assert_eq!(f.cursor_width, 2);
    assert_eq!(f.cursor_shape, CursorShape::Block);
    assert!(f.rows[0][0].style.italic && f.rows[0][0].style.strike);
    t.feed(b"\x1b[?2004l\x1b[?1004l\x1b[?1006l\x1b[?1002l\x1b[?1l\x1b[?1049l");
    assert_eq!(t.frame().text(), prompt);
    assert!(!t.mode().alternate && !t.mode().focus_reporting && !t.mode().bracketed_paste);
    assert_eq!(t.mode().mouse, Tracking::Off);
}

fn mouse(action: MouseAction) -> Mouse {
    Mouse {
        action,
        col: 10,
        row: 4,
        ctrl: false,
        alt: false,
    }
}

#[test]
fn mouse_reporting_tracks_dec_modes_and_ignores_stale_events() {
    use MouseAction::*;
    let mut t = Terminal::new(Size::default());
    let left = mouse(Press(Button::Left));
    assert!(t.mode().mouse_bytes(left).is_empty());
    t.feed(b"\x1b[?1000h");
    assert_eq!(t.mode().mouse_bytes(left), b"\x1b[M +%");
    assert!(
        t.mode()
            .mouse_bytes(mouse(Move(Some(Button::Left))))
            .is_empty()
    );
    assert!(t.mode().mouse_bytes(Mouse { col: 223, ..left }).is_empty());
    t.feed(b"\x1b[?1005h");
    assert_eq!(
        t.mode().mouse_bytes(Mouse { col: 223, ..left }),
        "\x1b[M \u{100}%".as_bytes()
    );
    t.feed(b"\x1b[?1002h\x1b[?1006h");
    assert_eq!(t.mode().mouse_bytes(left), b"\x1b[<0;11;5M");
    assert_eq!(
        t.mode().mouse_bytes(mouse(Release(Button::Right))),
        b"\x1b[<2;11;5m"
    );
    assert_eq!(
        t.mode().mouse_bytes(mouse(Move(Some(Button::Left)))),
        b"\x1b[<32;11;5M"
    );
    assert!(t.mode().mouse_bytes(mouse(Move(None))).is_empty());
    t.feed(b"\x1b[?1003h");
    assert_eq!(t.mode().mouse_bytes(mouse(Move(None))), b"\x1b[<35;11;5M");
    assert_eq!(
        t.mode().mouse_bytes(mouse(Wheel(-2))),
        b"\x1b[<65;11;5M\x1b[<65;11;5M"
    );
    assert_eq!(
        t.mode().mouse_bytes(Mouse {
            ctrl: true,
            alt: true,
            ..left
        }),
        b"\x1b[<24;11;5M"
    );
    t.feed(b"\x1b[?1003l");
    assert!(
        t.mode()
            .mouse_bytes(mouse(Release(Button::Left)))
            .is_empty()
    );
}

#[test]
fn wheel_in_fullscreen_uses_cursor_mode_and_honors_alternate_scroll() {
    let mut t = Terminal::new(Size::default());
    let wheel = mouse(MouseAction::Wheel(2));
    assert!(t.mode().mouse_bytes(wheel).is_empty());
    t.feed(b"\x1b[?1049h");
    assert_eq!(t.mode().mouse_bytes(wheel), b"\x1b[A\x1b[A");
    t.feed(b"\x1b[?1h");
    assert_eq!(t.mode().mouse_bytes(wheel), b"\x1bOA\x1bOA");
    t.feed(b"\x1b[?1007l");
    assert!(t.mode().mouse_bytes(wheel).is_empty());
    t.feed(b"\x1b[?1049l");
    assert!(t.mode().mouse_bytes(wheel).is_empty());
}

#[test]
fn paste_cannot_synthesize_commands_or_terminate_brackets_early() {
    let raw = "中\r\n文\rx\u{3}\tend\u{9b}\x1b[201~\0\u{7f}";
    assert_eq!(clean_paste(raw), "中\n文\nx\tend[201~");
    let mut t = Terminal::new(Size::default());
    assert_eq!(t.mode().paste(raw), "中\r文\rx\tend[201~".as_bytes());
    t.feed(b"\x1b[?2004h");
    assert_eq!(
        t.mode().paste(raw),
        "\x1b[200~中\n文\nx\tend[201~\x1b[201~".as_bytes()
    );
}

#[test]
fn xterm_key_sequences_keep_editor_shortcuts_and_modifiers() {
    let mode = Mode::default();
    let code = |name, ctrl, alt, shift| {
        mode.encode(Key {
            name,
            ctrl,
            alt,
            shift,
        })
        .unwrap()
    };
    assert_eq!(code("pageup", false, false, false), b"\x1b[5~");
    assert_eq!(code("pagedown", false, false, false), b"\x1b[6~");
    assert_eq!(code("f12", true, false, false), b"\x1b[24;5~");
    assert_eq!(code("f1", false, false, false), b"\x1bOP");
    assert_eq!(code("left", true, true, true), b"\x1b[1;8D");
    assert_eq!(code("tab", false, false, true), b"\x1b[Z");
    assert_eq!(code("r", true, false, false), [18]);
    assert_eq!(code("v", true, false, false), [22]);
    assert_eq!(code("[", true, false, false), [27]);
    assert_eq!(code("6", true, false, false), [30]);
    assert_eq!(code("b", false, true, false), b"\x1bb");
}
