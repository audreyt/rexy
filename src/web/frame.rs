//! A terminal's screen as one self-contained JSON value: its rows as runs of
//! cells that look alike, its cursor, selection, links and pictures. Colours
//! are the effective ones the terminal drew with; pixels stay out of it.
use std::fmt::Debug;

use serde_json::{Value, json};

use crate::terminal::{CursorShape, Frame, Look, Placed, Row};

const ATOMIC: u32 = 1024;
/// The bits of what is drawn across a cell even where it holds nothing:
/// strike, overline and underline.
const DECORATED: u32 = 8 | 16 | 7 << 7;
const SCHEMES: [&str; 4] = ["http:", "https:", "ftp:", "mailto:"];

pub(super) fn screen(frame: &Frame) -> Value {
    let cursor = frame.cursor.map(|(x, y)| {
        let shape = match frame.cursor_shape {
            CursorShape::Block => "block",
            CursorShape::Bar => "bar",
            CursorShape::Underline => "underline",
            CursorShape::Hollow => "hollow",
        };
        json!({"x": x, "y": y, "color": frame.cursor_color, "shape": shape, "blink": frame.cursor_blink})
    });
    let selected: Vec<Value> =
        frame.selected.iter().map(|row| json!(row.map(|(a, b)| [a, b]))).collect();
    let blank = json!([false, [], []]);
    let lines = (0..usize::from(frame.rows))
        .map(|y| frame.lines.get(y).map_or(blank.clone(), |row| line(row, frame)));
    let pictures: Vec<Value> = frame.pictures.iter().filter_map(placement).collect();
    json!({
        "cols": frame.cols,
        "rows": frame.rows,
        "fg": frame.fg,
        "bg": frame.bg,
        "ansi": frame.ansi,
        "cursor": cursor,
        "caret": frame.caret,
        "mouseTracking": frame.mouse_tracking,
        "alternateScreen": frame.alternate_screen,
        "alternateScroll": frame.alternate_scroll,
        "scrollOffset": frame.scroll_offset,
        "history": frame.history,
        "selected": selected,
        "found": frame.found.map(|(at, total)| [at, total]),
        "lines": lines.collect::<Vec<_>>(),
        "pictures": pictures,
    })
}

/// The flags of a look: bold 1, italic 2, faint 4, strike 8, overline 16,
/// invisible 32, blink 64, and the kind of underline from bit 7.
pub(super) fn flags(look: &Look) -> u32 {
    let style = &look.style;
    let bits = [
        (style.bold, 1),
        (style.italic, 2),
        (style.faint, 4),
        (style.strikethrough, 8),
        (style.overline, 16),
        (style.invisible, 32),
        (style.blink, 64),
    ];
    let set = bits.iter().filter(|(on, _)| *on).map(|(_, bit)| bit).sum::<u32>();
    set | underline(&style.underline) << 7
}

/// An underline by the name its kind goes by.
pub(super) fn underline(kind: &impl Debug) -> u32 {
    match format!("{kind:?}").as_str() {
        "Single" => 1,
        "Double" => 2,
        "Curly" => 3,
        "Dotted" => 4,
        "Dashed" => 5,
        _ => 0,
    }
}

/// A run of cells: where it starts, how many, its colours and flags, and its text.
struct Span {
    start: usize,
    cells: usize,
    fg: u32,
    bg: u32,
    flags: u32,
    under: Option<u32>,
    text: String,
}

fn line(row: &Row, frame: &Frame) -> Value {
    let cols = usize::from(frame.cols).min(row.cells.len());
    let mut looks: Vec<Option<u32>> = Vec::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut x = 0;
    while x < cols {
        let cell = &row.cells[x];
        let look = row.look(cell);
        let at = usize::from(cell.look);
        if looks.len() <= at {
            looks.resize(at + 1, None);
        }
        let flags = *looks[at].get_or_insert_with(|| flags(look));
        let wide = x + 1 < cols && row.cells[x + 1].spacer_tail;
        let width = if wide { 2 } else { 1 };
        let shown = if cell.spacer_tail || cell.spacer_head { "" } else { row.text(x, x + 1) };
        let blank = shown.is_empty() || shown == " ";
        if blank && !wide && look.bg == frame.bg && flags & DECORATED == 0 {
            x += 1;
            continue;
        }
        let atomic = !blank && (wide || !shown.is_ascii() || shown.len() > 1);
        let text = match (look.style.invisible, blank) {
            (true, _) => String::new(),
            (false, true) => " ".repeat(width),
            (false, false) => shown.to_owned(),
        };
        let flags = if atomic { flags | ATOMIC } else { flags };
        let span = Span {
            start: x,
            cells: width,
            fg: look.fg,
            bg: look.bg,
            flags,
            under: look.underline_color,
            text,
        };
        match spans.last_mut() {
            Some(last) if !atomic && joins(last, &span) => {
                last.cells += span.cells;
                last.text.push_str(&span.text);
            }
            _ => spans.push(span),
        }
        x += width;
    }
    let spans: Vec<Value> = spans
        .into_iter()
        .map(|s| json!([s.start, s.cells, s.fg, s.bg, s.flags, s.under, s.text]))
        .collect();
    json!([row.wrapped, spans, links(row, cols)])
}

/// Whether a run carries straight on from the last, looking the same.
fn joins(last: &Span, next: &Span) -> bool {
    let same =
        (last.fg, last.bg, last.flags, last.under) == (next.fg, next.bg, next.flags, next.under);
    same && last.flags & ATOMIC == 0 && last.start + last.cells == next.start
}

/// The row's links that lead somewhere a browser may follow, within the screen.
fn links(row: &Row, cols: usize) -> Vec<Value> {
    let followable = |target: &str| {
        let lower = target.to_ascii_lowercase();
        SCHEMES.iter().any(|scheme| lower.starts_with(scheme))
    };
    let within = row.links.iter().map(|(start, end, target)| (*start, (*end).min(cols), target));
    let kept = within.filter(|(start, end, target)| start < end && followable(target));
    kept.map(|(start, end, target)| json!([start, end, target.as_ref()])).collect()
}

/// Where a picture is drawn, by its ID: its pixels are fetched apart.
fn placement(placed: &Placed) -> Option<Value> {
    let finite = placed.at.iter().chain(&placed.part).all(|n| n.is_finite());
    let [width, height] = placed.picture.size;
    finite.then(|| {
        json!({
            "id": placed.picture.id.to_string(),
            "size": [width, height],
            "under": placed.under,
            "at": placed.at,
            "part": placed.part,
        })
    })
}
