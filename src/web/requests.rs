//! What a browser asks of a pane's own terminal, which no server is told of:
//! selecting, finding, copying, and moving through its history. Each word
//! names one of the terminal's requests.
use serde_json::Value;

use super::{
    decode::{Code, Failure, Result, flag, numbers, object, safe, tag, text, whole},
    hosts::Server,
};
use crate::terminal::{Mark, Motion, Request, Scroll, Shape};

/// How far past the grid a drag may be held, in cells.
const REACH: f64 = 65_535.0;
const FIND_BYTES: usize = 4096;

pub(super) fn request(value: &Value) -> Result<Request> {
    let fields = |keys: &[&str]| object(value, keys);
    Ok(match tag(value, "op")? {
        "press" => {
            let fields = fields(&["op", "at", "extend"])?;
            Request::Press { at: point(&fields["at"])?, extend: flag(&fields["extend"])? }
        }
        "drag" => {
            let fields = fields(&["op", "at", "block"])?;
            Request::Drag { at: point(&fields["at"])?, block: flag(&fields["block"])? }
        }
        op @ ("release" | "select_all" | "deselect" | "copy") => {
            fields(&["op"])?;
            match op {
                "release" => Request::Release,
                "select_all" => Request::SelectAll,
                "deselect" => Request::Deselect,
                _ => Request::Copy,
            }
        }
        "find" => {
            let text = text(&fields(&["op", "text"])?["text"])?;
            if text.len() > FIND_BYTES {
                return Err(Failure::bad("That is too much to look for"));
            }
            Request::Find(text)
        }
        "step" => Request::Step { older: flag(&fields(&["op", "older"])?["older"])? },
        "scroll" => Request::Scroll(scroll(&fields(&["op", "to"])?["to"])?),
        "mark" => Request::Mark(mark(&fields(&["op", "mark"])?["mark"])?),
        _ => return Err(Failure::bad("Unknown terminal request")),
    })
}

/// A place in cells, which may lie a long way off the grid.
fn point(value: &Value) -> Result<[f32; 2]> {
    let [x, y] = numbers::<2>(value)?;
    match x.abs() <= REACH && y.abs() <= REACH {
        true => Ok([x as f32, y as f32]),
        false => Err(Failure::bad("That point is too far off the grid")),
    }
}

fn scroll(value: &Value) -> Result<Scroll> {
    let count = |kind: fn(i32) -> Scroll| -> Result<Scroll> {
        let count = &object(value, &["kind", "count"])?["count"];
        Ok(kind(whole(count, i64::from(i32::MIN), i64::from(i32::MAX))? as i32))
    };
    match tag(value, "kind")? {
        "lines" => count(Scroll::Lines),
        "pages" => count(Scroll::Pages),
        "prompts" => count(Scroll::Prompts),
        "row" => {
            let row = safe(&object(value, &["kind", "row"])?["row"])?;
            Ok(Scroll::Row(usize::try_from(row).unwrap_or(usize::MAX)))
        }
        "bottom" => object(value, &["kind"]).map(|_| Scroll::Bottom),
        _ => Err(Failure::bad("Unknown scroll")),
    }
}

fn mark(value: &Value) -> Result<Mark> {
    let bare = |mark| object(value, &["kind"]).map(|_| mark);
    match tag(value, "kind")? {
        "begin" => bare(Mark::Begin),
        "swap" => bare(Mark::Swap),
        "yank" => bare(Mark::Yank),
        "end" => bare(Mark::End),
        "stretch" => {
            let shape = &object(value, &["kind", "shape"])?["shape"];
            Ok(Mark::Stretch(match shape.as_str() {
                Some("chars") => Shape::Chars,
                Some("lines") => Shape::Lines,
                Some("block") => Shape::Block,
                _ => return Err(Failure::bad("Unknown shape")),
            }))
        }
        "move" => Ok(Mark::Move(motion(&object(value, &["kind", "motion"])?["motion"])?)),
        _ => Err(Failure::bad("Unknown mark")),
    }
}

fn motion(value: &Value) -> Result<Motion> {
    let bare = |motion| object(value, &["kind"]).map(|_| motion);
    let long = || flag(&object(value, &["kind", "long"])?["long"]);
    match tag(value, "kind")? {
        "left" => bare(Motion::Left),
        "right" => bare(Motion::Right),
        "up" => bare(Motion::Up),
        "down" => bare(Motion::Down),
        "line_start" => bare(Motion::LineStart),
        "line_text" => bare(Motion::LineText),
        "line_end" => bare(Motion::LineEnd),
        "top" => bare(Motion::Top),
        "bottom" => bare(Motion::Bottom),
        "view_top" => bare(Motion::ViewTop),
        "view_middle" => bare(Motion::ViewMiddle),
        "view_bottom" => bare(Motion::ViewBottom),
        "word_next" => Ok(Motion::WordNext { long: long()? }),
        "word_back" => Ok(Motion::WordBack { long: long()? }),
        "word_end" => Ok(Motion::WordEnd { long: long()? }),
        "halves" => {
            let count = whole(&object(value, &["kind", "count"])?["count"], -2, 2)?;
            match count {
                0 => Err(Failure::bad("Halves move at least one half")),
                count => Ok(Motion::Halves(count as i32)),
            }
        }
        _ => Err(Failure::bad("Unknown motion")),
    }
}

/// Ask a pane's terminal, fed or kept for its last screen, wherever it is.
pub(super) fn ask(server: &Server, pane: &str, request: Request) -> Result<()> {
    server.view.find(pane).ok_or_else(|| Failure::missing("pane"))?;
    let terminal =
        server.client.terminal(pane).map_err(|error| Failure::new(Code::NotReady, error))?;
    terminal.ask(request);
    Ok(())
}
