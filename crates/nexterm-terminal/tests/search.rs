use nexterm_terminal::{Codec, Encoding, Hit, Pattern, Size, Snapshot, Terminal, ViewAction};

fn single(text: &str, pattern: &str, cols: u16) -> (String, (u16, u16)) {
    let mut t = Terminal::new(Size::new(cols, 4));
    t.feed(text.as_bytes());
    let query = Pattern::new(pattern, true, false).unwrap();
    let mut found = None;
    for snapshot in [t.snapshot(|| false).unwrap(), Snapshot::visible(&t.frame())] {
        let results = snapshot.find(&query, || false).unwrap();
        assert_eq!(results.matches.len(), 1);
        let m = &results.matches[0];
        let answer = (
            snapshot.matched_text(m).unwrap().to_owned(),
            (m.first.column, m.last.column),
        );
        if let Some(expected) = &found {
            assert_eq!(expected, &answer);
        }
        found = Some(answer);
    }
    found.unwrap()
}

#[test]
fn full_cells_and_soft_wraps_have_the_same_coordinates_in_history_and_view() {
    assert_eq!(
        single("abcde中文e\u{301}z", "中文", 8),
        ("中文".into(), (5, 1))
    );
    assert_eq!(single("汉字e\u{301}n", "e", 8), ("e\u{301}".into(), (4, 4)));
    assert_eq!(single("中文abc", "bc", 9), ("bc".into(), (5, 6)));
    assert_eq!(single("中文a\r\n bcd", "bcd", 9), ("bcd".into(), (1, 3)));
}

#[test]
fn soft_wrap_keeps_spaces_without_joining_a_link_to_the_next_word() {
    let url = "https://example.org/a";
    let mut term = Terminal::new(Size::new(url.len() as u16 + 2, 4));
    term.feed(format!("{url}  next").as_bytes());
    let pattern = Pattern::new(r"https?://\S+", true, true).unwrap();
    let spanning = Pattern::new("a  n", true, false).unwrap();
    for snapshot in [
        term.snapshot(|| false).unwrap(),
        Snapshot::visible(&term.frame()),
    ] {
        let hits = snapshot.find(&pattern, || false).unwrap();
        assert_eq!(hits.matches.len(), 1);
        assert_eq!(snapshot.matched_text(&hits.matches[0]), Some(url));
        let hits = snapshot.find(&spanning, || false).unwrap();
        assert_eq!(hits.matches.len(), 1);
        let hit = &hits.matches[0];
        assert_eq!((hit.first.line, hit.last.line, hit.last.column), (0, 1, 0));
    }
    // The final blank before a wide glyph is layout padding. Only the
    // preceding two spaces belong to the text.
    assert_eq!(single("abcde  中文", "e  中", 8), ("e  中".into(), (4, 1)));
    assert_eq!(single("abcde中 w", "中 w", 8), ("中 w".into(), (5, 0)));
    assert_eq!(single("abcdef中w", "中w", 8), ("中w".into(), (6, 0)));
}

#[test]
fn history_navigation_case_regex_cancellation_and_closed_review() {
    let mut t = Terminal::with_history(Size::new(9, 2), 32);
    t.feed("Error 中文文本\r\nERROR 42\r\nerror 17\r\n\x1b[8merror\x1b[28mzz".as_bytes());
    let doc = t.snapshot(|| false).unwrap();
    let insensitive = Pattern::new("error", false, false).unwrap();
    let hits = doc.find(&insensitive, || false).unwrap();
    assert_eq!(hits.matches.len(), 3);
    assert_eq!(hits.advance(2, false), Some(0));
    assert_eq!(hits.advance(0, true), Some(2));
    assert_eq!(
        doc.find(&Pattern::new("ERROR", true, false).unwrap(), || false)
            .unwrap()
            .matches
            .len(),
        1
    );
    assert_eq!(
        doc.find(&Pattern::new(r"error \d+", false, true).unwrap(), || false)
            .unwrap()
            .matches
            .len(),
        2
    );
    assert!(Pattern::new("[", true, true).is_err());
    assert!(
        doc.find(&Pattern::new("42error", false, false).unwrap(), || false)
            .unwrap()
            .matches
            .is_empty()
    );
    assert!(doc.find(&insensitive, || true).is_none());
    assert!(t.snapshot(|| true).is_err());
    let reveal = ViewAction::Reveal {
        revision: doc.revision,
        line: hits.matches[0].first.line,
    };
    assert!(t.view(reveal));
    assert!(t.frame().line(0).starts_with("Error"));
    let mut history = t.into_scrollback();
    let doc = history.snapshot(|| false).unwrap();
    assert_eq!(doc.find(&insensitive, || false).unwrap().matches.len(), 3);
    history.view(ViewAction::SelectAll);
    history.view(ViewAction::History(0));
    assert_eq!(history.frame().offset, 0);
    assert!(history.selected_text().is_none());
    assert!(!history.view(reveal));
    let doc = history.snapshot(|| false).unwrap();
    assert_eq!(doc.find(&insensitive, || false).unwrap().matches.len(), 1);
}

#[test]
fn rectangle_keeps_spaces_wide_and_combining_cells_even_on_a_soft_wrap() {
    let mut t = Terminal::new(Size::new(6, 4));
    t.feed("0中文5abE\u{301}123\r\nxA".as_bytes());
    let start = Hit {
        row: 0,
        col: 2,
        right: false,
    };
    let end = Hit {
        row: 2,
        col: 4,
        right: true,
    };
    for (a, b) in [(start, end), (end, start)] {
        t.view(ViewAction::Block(a));
        t.view(ViewAction::Extend(b));
        assert_eq!(t.selected_text().as_deref(), Some("中文\nE\u{301}12\n   "));
    }
}

#[test]
fn fragmented_encodings_preserve_escape_sequences_and_reject_lossy_input() {
    for encoding in [Encoding::Utf8, Encoding::Gbk, Encoding::Gb18030] {
        let mut codec = Codec::new(encoding);
        let mut t = Terminal::new(Size::default());
        let data = encoding.encode("\x1b[31m中文\x1b[0m\x1b[6n").unwrap();
        let mut replies = vec![];
        for b in data {
            replies.extend(t.feed(&codec.decode(&[b], false)));
        }
        t.feed(&codec.decode(&[], true));
        assert_eq!(t.frame().line(0), "中文");
        assert_eq!(replies, b"\x1b[1;5R");
    }
    assert!(Encoding::Gbk.encode("echo 🙂").is_none());
    let encoded = Encoding::Gb18030.encode("🙂").unwrap();
    assert_eq!(encoded.len(), 4);
    let mut d = Codec::new(Encoding::Gb18030);
    assert!(d.decode(&encoded[..3], false).is_empty());
    assert_eq!(&*d.decode(&encoded[3..], true), "🙂".as_bytes());
}

#[test]
#[ignore = "M5 load test, allocates a 100k-line grid"]
fn six_figure_history() {
    let mut t = Terminal::with_history(Size::new(80, 24), 100_000);
    let now = std::time::Instant::now();
    for n in 0..120_000 {
        t.feed(format!("row-{n:06} {:068}\r\n", n).as_bytes());
    }
    let parse = now.elapsed();
    let doc = t.snapshot(|| false).unwrap();
    let snapshot = now.elapsed() - parse;
    let pattern = Pattern::new(r"^row-\d{6}", true, true).unwrap();
    let hits = doc.find(&pattern, || false).unwrap();
    let search = now.elapsed() - snapshot - parse;
    assert_eq!(hits.matches.len(), 100_023);
    assert_eq!(t.frame().history, 100_000);
    for (n, hit) in hits.matches.iter().enumerate() {
        assert_eq!(
            doc.matched_text(hit).unwrap(),
            format!("row-{:06}", 19_977 + n)
        );
    }
    assert!(hits.visible(-100_000, 24).count() == 24);
    println!("120000 rows: parse {parse:?}, snapshot {snapshot:?}, search {search:?}");
}

#[test]
fn frozen_result_excerpt_is_bounded_utf8_and_stops_at_hard_lines() {
    let mut t = Terminal::with_history(Size::new(32, 6), 400);
    t.feed(
        format!(
            "before\r\n{}匹配{}\r\nafter",
            "甲".repeat(70),
            "乙".repeat(90)
        )
        .as_bytes(),
    );
    let doc = t.snapshot(|| false).unwrap();
    let result = doc
        .find(&Pattern::new("匹配", true, false).unwrap(), || false)
        .unwrap();
    t.feed(b"new input\r\n");
    let hit = &result.matches[0];
    assert_eq!(
        doc.excerpt(hit).unwrap(),
        format!("{}匹配{}", "甲".repeat(24), "乙".repeat(78))
    );
    assert!(!t.view(ViewAction::Reveal {
        revision: doc.revision,
        line: hit.first.line
    }));
    let hit = &doc
        .find(&Pattern::new("after", true, false).unwrap(), || false)
        .unwrap()
        .matches[0];
    assert_eq!(doc.excerpt(hit).unwrap(), "after");
}

#[test]
fn palette_and_cursor_reports_survive_every_split_in_all_codecs() {
    for encoding in [Encoding::Utf8, Encoding::Gbk, Encoding::Gb18030] {
        let bytes = encoding
            .encode(
                "\x1b[31m红\x1b[94mB\x1b[38;5;202;48;5;238mC\x1b[38;2;12;34;56mD\x1b[0mE\x1b[6n",
            )
            .unwrap();
        for cut in 0..=bytes.len() {
            let mut codec = Codec::new(encoding);
            let mut terminal = Terminal::new(Size::default());
            let mut reply = terminal.feed(&codec.decode(&bytes[..cut], false));
            reply.extend(terminal.feed(&codec.decode(&bytes[cut..], true)));
            let f = terminal.frame();
            assert_eq!(reply, b"\x1b[1;7R");
            assert_eq!(f.line(0), "红BCDE");
            assert_eq!(f.cursor, Some((6, 0)));
            let row = &f.rows[0];
            assert_eq!(row[0].style.foreground, 0xf57c85);
            assert_eq!(row[1].style.foreground, 0xa4c6ff);
            assert_eq!(row[2].style.foreground, 0xff5f00);
            assert_eq!(row[2].style.background, 0x444444);
            assert_eq!(row[3].style.foreground, 0x0c2238);
            assert!(row[4].style.default_foreground && row[4].style.default_background);
        }
    }
}
