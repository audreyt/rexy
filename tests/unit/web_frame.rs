use super::frame;
use crate::terminal::{CursorShape, Frame, Row, TerminalHandle};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

/// What a terminal worker draws of a screen that has had these bytes written.
fn drawn(bytes: &[u8]) -> Arc<Frame> {
    let mut terminal = libghostty_vt::Terminal::new(12, 3).unwrap();
    terminal.vt_write(bytes);
    let mut snapshot = Vec::new();
    terminal.encode_snapshot(&mut snapshot).unwrap();
    let (wake, woken) = flume::unbounded();
    let notify = move || {
        wake.send(()).ok();
    };
    let handle = TerminalHandle::new(5, Arc::new(notify), true).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    runtime.block_on(handle.feed(snapshot)).unwrap();
    loop {
        if let Some(frame) = handle.latest() {
            return frame;
        }
        woken.recv_timeout(Duration::from_secs(3)).unwrap();
    }
}

fn line(screen: &Value, y: usize) -> &Value {
    &screen["lines"][y]
}

#[test]
fn a_wide_glyph_is_one_atomic_span_of_two_cells() {
    let frame = drawn("A台\x1b[1mB".as_bytes());
    let screen = frame::screen(&frame);
    let (fg, bg) = (frame.fg, frame.bg);
    let expected = json!([
        false,
        [
            [0, 1, fg, bg, 0, null, "A"],
            [1, 2, fg, bg, 1024, null, "台"],
            [3, 1, fg, bg, 1, null, "B"]
        ],
        []
    ]);
    assert_eq!(line(&screen, 0), &expected);
    assert_eq!((screen["cols"].as_u64(), screen["rows"].as_u64()), (Some(12), Some(3)));
    assert_eq!(screen["lines"].as_array().map(Vec::len), Some(3));
    assert_eq!(line(&screen, 1), &json!([false, [], []]));
}

#[test]
fn like_cells_run_together_and_blank_grounds_are_kept() {
    let frame = drawn(b"ab\x1b[41m  \x1b[0mc\x1b[8mhid\x1b[0m");
    let screen = frame::screen(&frame);
    let spans = line(&screen, 0)[1].as_array().unwrap().clone();
    assert_eq!(spans[0], json!([0, 2, frame.fg, frame.bg, 0, null, "ab"]));
    assert_eq!((&spans[1][0], &spans[1][1], &spans[1][6]), (&json!(2), &json!(2), &json!("  ")));
    assert_ne!(spans[1][3], json!(frame.bg), "a red ground on blanks stays");
    assert_eq!(spans[2][6], "c");
    assert_eq!(spans.len(), 3, "invisible text on the default ground is a gap: {spans:?}");
}

#[test]
fn underline_kinds_and_decorations_are_flagged() {
    let frame = drawn(b"\x1b[4:3;9;3mX\x1b[0m\x1b[21;2mY");
    let spans = frame::screen(&frame)["lines"][0][1].clone();
    assert_eq!(spans[0][4], 3 << 7 | 8 | 2);
    assert_eq!(spans[1][4], 2 << 7 | 4);
    #[derive(Debug)]
    enum Underline {
        None,
        Single,
        Double,
        Curly,
        Dotted,
        Dashed,
    }
    let kinds = [
        Underline::None,
        Underline::Single,
        Underline::Double,
        Underline::Curly,
        Underline::Dotted,
        Underline::Dashed,
    ];
    assert_eq!(kinds.iter().map(frame::underline).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5]);
}

#[test]
fn only_followable_links_are_sent() {
    let frame = drawn(b"\x1b]8;;https://rex.test/a\x1b\\web\x1b]8;;\x1b\\ \x1b]8;;file:///etc/passwd\x1b\\no\x1b]8;;\x1b\\");
    let links = frame::screen(&frame)["lines"][0][2].clone();
    assert_eq!(links, json!([[0, 3, "https://rex.test/a"]]));
}

fn bare(rows: u16) -> Frame {
    Frame {
        cols: 4,
        rows,
        lines: (0..rows).map(|_| Arc::new(Row::default())).collect(),
        fg: 0xffffff,
        bg: 0,
        cursor: Some((1, 0)),
        cursor_color: 0x00ff00,
        ansi: [1, 2, 3, 4],
        cursor_shape: CursorShape::Hollow,
        cursor_blink: false,
        mouse_tracking: true,
        alternate_screen: false,
        alternate_scroll: true,
        scroll_offset: 2,
        history: 9,
        selected: vec![None, Some((1, 3))],
        found: Some((0, 0)),
        caret: true,
        pictures: Arc::new([]),
        beyond: [None, None],
    }
}

#[test]
fn a_screen_says_its_cursor_selection_and_search_as_given() {
    let screen = frame::screen(&bare(2));
    assert_eq!(
        screen["cursor"],
        json!({"x": 1, "y": 0, "color": 0x00ff00, "shape": "hollow", "blink": false})
    );
    assert_eq!(screen["selected"], json!([null, [1, 3]]));
    assert_eq!((&screen["found"], &screen["ansi"]), (&json!([0, 0]), &json!([1, 2, 3, 4])));
    assert_eq!(
        (&screen["scrollOffset"], &screen["history"], &screen["caret"]),
        (&json!(2), &json!(9), &json!(true))
    );
    assert_eq!(
        (&screen["mouseTracking"], &screen["alternateScroll"]),
        (&json!(true), &json!(true))
    );
    let keys: Vec<&String> = screen.as_object().unwrap().keys().collect();
    assert_eq!(keys.len(), 16);
    let quiet = Frame { cursor: None, selected: Vec::new(), found: None, ..bare(1) };
    let screen = frame::screen(&quiet);
    assert_eq!(
        (&screen["cursor"], &screen["selected"], &screen["found"]),
        (&Value::Null, &json!([]), &Value::Null)
    );
}
