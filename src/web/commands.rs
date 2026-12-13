//! What runs a server's own actions and answers its questions, and what this
//! window does when it is asked: showing a session for another client, and
//! the follow-ups of the user's own actions, such as the next tab.
use serde_json::Value;

use super::{
    actions::current,
    catalog,
    decode::{Failure, Result, id, literal, object, optional, tag, text},
    events::toast,
    hosts,
    hub::Hub,
};
use crate::{
    model::{Action, Answer, Asked, Question, View},
    ui::commands::{self as own, BARRED},
};

pub(super) struct Perform {
    name: String,
    args: Value,
    origin: &'static str,
    pane: Option<String>,
}

pub(super) fn perform_op(value: &Value) -> Result<Perform> {
    let fields = object(value, &["op", "name", "args", "origin", "pane"])?;
    let args = fields["args"].clone();
    if !(args.is_null() || args.is_object()) {
        return Err(Failure::bad("Arguments are an object or null"));
    }
    let origin = literal(&fields["origin"], &["key", "palette"])?;
    Ok(Perform { name: id(&fields["name"])?, args, origin, pane: optional(&fields["pane"], id)? })
}

/// Do one of the server's actions home offers. One with a dotted name is the
/// terminal's, done on the host on show; another is home's own, told which
/// servers the window has and, where another is on show, its session.
pub(super) fn perform(hub: &Hub, index: usize, perform: Perform) -> Result<()> {
    let Perform { name, args, origin, pane } = perform;
    if !catalog::served(hub.servers[0].view.keymap.as_deref()).any(|served| served == name) {
        return Err(Failure::missing("action"));
    }
    if let Some(pane) = &pane {
        hub.servers[index].view.find(pane).ok_or_else(|| Failure::missing("pane"))?;
    }
    if name.contains('.') {
        current(hub, index)?;
        let (servers, far) = (Vec::new(), None);
        return hub.send(index, Action::Perform { name, args, origin, pane, servers, far });
    }
    let servers = hub.servers[1..].iter().map(|server| server.host.label.clone()).collect();
    let shown = &hub.servers[hub.current];
    let far = shown.view.selected_session.clone().filter(|_| hub.current != 0);
    let far = far.map(|session| (shown.host.label.clone(), session));
    hub.send(0, Action::Perform { name, args, origin, pane, servers, far })
}

pub(super) fn answer_op(value: &Value) -> Result<Answer> {
    match tag(value, "kind")? {
        "text" => Ok(Answer::Text(text(&object(value, &["kind", "text"])?["text"])?)),
        "chosen" => {
            let ids = object(value, &["kind", "ids"])?["ids"].as_array();
            let ids = ids.ok_or_else(|| Failure::bad("Expected the IDs chosen"))?;
            Ok(Answer::Chosen(ids.iter().map(id).collect::<Result<_>>()?))
        }
        "refused" => object(value, &["kind"]).map(|_| Answer::Refused),
        _ => Err(Failure::bad("Unknown answer")),
    }
}

/// An answer as the question allows it: text where it asks for text or takes
/// other, and of what it offers one or several, in the order it offers them.
pub(super) fn checked(question: &Question, answer: Answer) -> Result<Answer> {
    let refused = || Failure::bad("That does not answer the question");
    match (answer, &question.choices) {
        (Answer::Text(text), None) => Ok(Answer::Text(text)),
        (Answer::Text(text), Some(_)) if question.other && !text.is_empty() => {
            Ok(Answer::Text(text))
        }
        (Answer::Chosen(ids), Some(choices)) => {
            let unique = ids.iter().enumerate().all(|(at, id)| !ids[..at].contains(id));
            let offered = ids.iter().all(|id| choices.iter().any(|choice| choice.id == *id));
            if !unique || !offered || (!question.several && ids.len() != 1) {
                return Err(refused());
            }
            let ordered = choices.iter().filter(|choice| ids.contains(&choice.id));
            Ok(Answer::Chosen(ordered.map(|choice| choice.id.clone()).collect()))
        }
        (Answer::Refused, _) => Ok(Answer::Refused),
        _ => Err(refused()),
    }
}

/// Answer a waiting question, the first answer from any browser winning.
pub(super) fn answer(hub: &mut Hub, index: usize, call: &str, answer: Answer) -> Result<()> {
    let key = &hub.servers[index].key;
    let waiting = hub.questions.iter().position(|p| p.host == *key && p.question.call == call);
    let at = waiting.ok_or_else(|| Failure::missing("question"))?;
    let answer = checked(&hub.questions[at].question, answer)?;
    hub.send(index, Action::Answer { call: call.to_owned(), answer })?;
    hub.questions.remove(at);
    Ok(())
}

/// Do what this window is asked to do: for another client only show a
/// session, as remote control is off; for one of the user's own actions, its
/// follow-up, on the session on show.
pub(super) fn asked(hub: &mut Hub, index: usize, view: &View, asked: Asked) {
    let Some(call) = asked.call.clone() else {
        return follow(hub, index, view, &asked);
    };
    let error = if !own::allowed(&asked.name, false) {
        Some(BARRED)
    } else if asked.name == "session.select" && select(hub, index, view, &asked.args).is_ok() {
        None
    } else {
        Some("refused")
    };
    if let Err(failure) = hub.send(index, Action::Reply { call, error }) {
        hub.notice(toast(Some(&hub.servers[index].key), None, "error", &failure.message));
    }
}

fn select(hub: &mut Hub, index: usize, view: &View, args: &Value) -> Result<()> {
    let id = args["session_id"].as_str().filter(|id| view.sessions.iter().any(|s| s.id == *id));
    let id = id.ok_or_else(|| Failure::missing("session"))?;
    hosts::switch(hub, index, Action::SelectSession(id.to_owned()))
}

fn follow(hub: &mut Hub, index: usize, view: &View, asked: &Asked) {
    let elsewhere =
        asked.session.as_ref().is_some_and(|s| view.selected_session.as_ref() != Some(s));
    let done = match asked.name.as_str() {
        _ if index != hub.current || elsewhere => Err(Failure::conflict("Not on show")),
        "session.select" => select(hub, index, view, &asked.args),
        name @ ("session.next" | "session.previous") => {
            let ids: Vec<&String> = view.sessions.iter().map(|session| &session.id).collect();
            let at = ids.iter().position(|id| view.selected_session.as_ref() == Some(*id));
            let to = rotate(ids.len(), at, if name == "session.next" { 1 } else { -1 });
            let to = to.ok_or_else(|| Failure::missing("session"));
            to.and_then(|to| hosts::switch(hub, index, Action::SelectSession(ids[to].clone())))
        }
        name @ ("client.tab.next" | "client.tab.previous" | "client.tab.goto") => {
            let tabs = view.tabs();
            let at = tabs.iter().position(|tab| view.selected_tab.as_ref() == Some(&tab.id));
            let to = match name {
                "client.tab.next" => rotate(tabs.len(), at, 1),
                "client.tab.previous" => rotate(tabs.len(), at, -1),
                _ => asked.args["index"].as_i64().and_then(|n| goto(tabs.len(), n)),
            };
            let session = view.selected_session.clone();
            match (to, session) {
                (Some(to), Some(session)) => {
                    hub.send(index, Action::SelectTab { session, tab: tabs[to].id.clone() })
                }
                _ => Err(Failure::missing("tab")),
            }
        }
        _ => Err(Failure::bad("Not done in a browser")),
    };
    if done.is_err() {
        let title =
            Some(own::title(&asked.name)).filter(|title| !title.is_empty()).unwrap_or(&asked.name);
        hub.notice(toast(
            Some(&hub.servers[index].key),
            None,
            "warning",
            &format!("{title} cannot be done here"),
        ));
    }
}

/// The place `step` along from `at` among `len`, coming round from either
/// end. From nowhere, forward begins at the first and back at the last.
pub(super) fn rotate(len: usize, at: Option<usize>, step: isize) -> Option<usize> {
    let len = isize::try_from(len).ok().filter(|len| *len > 0)?;
    let from = at.map_or(if step > 0 { -1 } else { len }, |at| at as isize);
    usize::try_from((from + step).rem_euclid(len)).ok()
}

/// A place counted from one at the start, or back from minus one at the end.
pub(super) fn goto(len: usize, index: i64) -> Option<usize> {
    let at = match index {
        1.. => usize::try_from(index - 1).ok()?,
        ..0 => len.checked_sub(usize::try_from(index.unsigned_abs()).ok()?)?,
        0 => return None,
    };
    (at < len).then_some(at)
}
