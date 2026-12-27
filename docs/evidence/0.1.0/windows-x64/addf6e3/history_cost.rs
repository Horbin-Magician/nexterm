use nexterm_terminal::{Size, Terminal, ViewAction};
use std::{
    io::{self, BufRead, Write},
    time::Instant,
};

fn main() {
    let mut panes: Vec<_> = (0..12).map(|_| Terminal::new(Size::new(95, 26))).collect();
    let mut next = 0;
    let mut elapsed = 0;
    for l in io::stdin().lock().lines() {
        let count: usize = l.unwrap().parse().unwrap();
        let t = Instant::now();
        for n in next..count + 25 {
            let row = format!("row-{n:06} \x1b[31m工作区-e\u{301} {n:040}\x1b[0m\r\n");
            for pane in &mut panes {
                assert!(pane.feed(row.as_bytes()).is_empty());
            }
        }
        elapsed += t.elapsed().as_micros();
        next = count + 25;
        for pane in &mut panes {
            let frame = pane.frame();
            assert_eq!(frame.history, count.min(5000));
            assert!(frame.line(24).starts_with(&format!("row-{:06}", next - 1)));
            pane.view(ViewAction::Top);
            assert!(
                pane.frame()
                    .line(0)
                    .starts_with(&format!("row-{:06}", count.saturating_sub(5000)))
            );
            pane.bottom();
        }
        println!("{count} {elapsed}");
        io::stdout().flush().unwrap();
    }
}
