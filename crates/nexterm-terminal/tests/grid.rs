use nexterm_terminal::{Key, Size, Terminal};

#[test]
fn arbitrary_ssh_fragmentation_preserves_modes_colors_and_cells() {
    let input = "\u{1b}[38;2;12;34;56m中A\u{301}好\u{1b}[0m!\r\n\u{1b}[?1h\u{1b}[6n";
    let mut whole = Terminal::new(Size::default());
    let replies = whole.feed(input.as_bytes());
    let expected = whole.frame();
    assert_eq!(replies, b"\x1b[2;1R");
    assert_eq!(expected.line(0), "中A\u{301}好!");
    assert_eq!(expected.rows[0][0].style.foreground, 0x0c2238);
    assert_eq!(expected.rows[0][1].column, 2);
    assert_eq!(expected.rows[0][2].column, 3);
    assert_eq!(expected.rows[0][3].column, 5);
    for n in 1..=input.len() {
        let mut t = Terminal::new(Size::default());
        let responses: Vec<u8> = input.as_bytes().chunks(n).flat_map(|b| t.feed(b)).collect();
        assert_eq!(t.frame(), expected, "chunk length {n}");
        assert_eq!(responses, replies);
        assert!(t.mode().application_cursor);
    }
}

#[test]
fn resize_and_alternate_screen_restore_contents() {
    let mut t = Terminal::new(Size::new(30, 6));
    t.feed(b"shell\x1b[?1049h\x1b[2J\x1b[Hvim\x1b[?25l");
    assert_eq!(t.frame().line(0), "vim");
    assert!(t.frame().cursor.is_none());
    t.resize(Size::new(90, 24));
    assert_eq!(t.feed(b"\x1b[18t"), b"\x1b[8;24;90t");
    t.feed(b"\x1b[?1049l\x1b[?25h");
    assert_eq!(t.frame().line(0), "shell");
    assert!(t.frame().cursor.is_some());
    t.resize(Size::new(0, 0));
    assert_eq!(t.frame().size, Size::new(2, 1));
}

#[test]
fn keyboard_respects_modes_and_clipboard_is_never_queried() {
    let mut t = Terminal::new(Size::default());
    let up = || Key {
        name: "up",
        ..Key::default()
    };
    assert_eq!(t.mode().encode(up()).unwrap(), b"\x1b[A");
    assert!(t.feed(b"\x1b]52;c;?\x07\x1b[?1h\x1b[?2004h").is_empty());
    assert_eq!(t.mode().encode(up()).unwrap(), b"\x1bOA");
    assert_eq!(
        t.mode()
            .encode(Key {
                name: "c",
                ctrl: true,
                ..Key::default()
            })
            .unwrap(),
        [3]
    );
    assert_eq!(
        t.mode().paste("a\r\nb\x1b[201~"),
        b"\x1b[200~a\nb[201~\x1b[201~"
    );
}

#[test]
fn scrollback_tracks_visible_origin() {
    let mut t = Terminal::new(Size::new(20, 2));
    t.feed(b"first\r\nsecond\r\nthird");
    t.scroll(1);
    assert_eq!(t.frame().line(0), "first");
    assert!(t.bottom());
    assert!(!t.bottom());
    assert_eq!(t.frame().line(1), "third");
    assert_eq!(t.frame().offset, 0);
}

#[test]
fn selection_uses_cell_offsets_not_utf8_bytes() {
    let mut term = Terminal::new(Size::new(40, 6));
    term.feed("ab  中e\u{301} XYZ".as_bytes());
    let frame = term.frame();
    assert_eq!(frame.line_part(0, 1..7), "b  中e\u{301}");
    assert_eq!(frame.line_part(0, 5..6), "中");
    assert_eq!(frame.line_part(0, 8..10), "XY");
}

#[test]
fn spare_rows_preserve_the_same_grid_and_history_as_an_unreserved_terminal() {
    use nexterm_terminal::ViewAction;
    for (width, height, limit) in [
        (3, 1, 1),
        (12, 4, 25),
        (30, 8, 128),
        (80, 24, 5000),
        (1024, 3, 140),
    ] {
        let size = Size::new(width, height);
        // Increasing a zero-sized history leaves the default allocation intact.
        let mut normal = Terminal::with_history(size, 0);
        let mut reserved = Terminal::with_history(size, limit);
        normal.set_history(limit);
        reserved.set_history(limit);
        assert_eq!(normal.frame(), reserved.frame());
        for n in 0..284 {
            let bytes = format!("\u{1b}[35m{n:03}中e\u{301}\u{1b}[0m\r\n\u{1b}[6n");
            assert_eq!(
                normal.feed(bytes.as_bytes()),
                reserved.feed(bytes.as_bytes())
            );
            if matches!(n, 1 | 25 | 128 | 240) {
                for step in [b"\x1b[?1049h\x1b[Halt".as_slice(), b"\x1b[?1049l"] {
                    normal.feed(step);
                    reserved.feed(step);
                    assert_eq!(normal.frame(), reserved.frame());
                }
            }
            if matches!(n, 1 | 25 | 128 | 151 | 156 | 260) {
                normal.view(ViewAction::SelectAll);
                reserved.view(ViewAction::SelectAll);
                assert_eq!(normal.selected_text(), reserved.selected_text());
                assert_eq!(normal.frame(), reserved.frame());
                normal.view(ViewAction::Clear);
                reserved.view(ViewAction::Clear);
            }
            if n == 155 {
                let next = Size::new(width / 2 + 1, height + 1);
                normal.resize(next);
                reserved.resize(next);
            }
            if n % 11 == 0 {
                normal.scroll(7);
                reserved.scroll(7);
                assert_eq!(normal.frame(), reserved.frame());
                normal.bottom();
                reserved.bottom();
            }
        }
        normal.scroll(i32::MAX);
        reserved.scroll(i32::MAX);
        assert_eq!(normal.frame(), reserved.frame());
    }
}
