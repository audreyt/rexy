use super::{
    actions::Op,
    commands, decode,
    decode::{Body, Code, Inbound},
    events, input, socket,
};
use crate::model::{Answer, Choice, Question};
use serde_json::{Value, json};

const CLIENT: [&str; 6] = [
    r#"{"type":"subscribe","id":1,"scope":"tab","takeSize":false}"#,
    r#"{"type":"input","id":2,"host":"home","pane":"p1","input":{"kind":"text","text":"台灣 Pixel 11 Pro Fold"}}"#,
    r#"{"type":"resize","id":3,"host":"home","pane":"p1","cols":80,"rows":24,"cellWidth":18,"cellHeight":40}"#,
    r#"{"type":"action","id":4,"host":"home","action":{"op":"answer","call":"q1","answer":{"kind":"chosen","ids":["a"]}}}"#,
    r#"{"type":"terminal_request","id":5,"host":"home","pane":"p1","request":{"op":"step","older":true}}"#,
    r#"{"type":"ping","id":6}"#,
];

fn keys(text: &str) -> Vec<String> {
    let value: Value = serde_json::from_str(text).unwrap();
    let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    keys
}

fn refused(text: &str) -> (Option<u64>, Code) {
    match decode::inbound(text) {
        Err((id, failure)) => (id, failure.code),
        Ok(_) => panic!("accepted {text}"),
    }
}

#[test]
fn the_six_client_messages_read_as_they_are_written() {
    let read: Vec<Inbound> =
        CLIENT.iter().map(|text| decode::inbound(text).ok().unwrap()).collect();
    assert!(matches!(
        read[0],
        Inbound::Subscribe { id: 1, scope: decode::Scope::Tab, take: false }
    ));
    let Inbound::Command(input) = &read[1] else { panic!("input") };
    assert!(
        matches!(&input.body, Body::Input { pane, stroke: input::Stroke::Text(text) } if pane == "p1" && text == "台灣 Pixel 11 Pro Fold")
    );
    let Inbound::Command(resize) = &read[2] else { panic!("resize") };
    assert!(
        matches!(&resize.body, Body::Resize { size, .. } if (size.cols, size.rows, size.cell_width, size.cell_height) == (80, 24, 18, 40))
    );
    let Inbound::Command(action) = &read[3] else { panic!("action") };
    assert!(
        matches!(&action.body, Body::Action(Op::Answer { call, answer: Answer::Chosen(ids) }) if call == "q1" && ids == &["a"])
    );
    let Inbound::Command(request) = &read[4] else { panic!("request") };
    assert!(matches!(
        &request.body,
        Body::Request { request: crate::terminal::Request::Step { older: true }, .. }
    ));
    assert!(matches!(read[5], Inbound::Ping { id: 6 }));
    assert!(decode::action(CLIENT[3].as_bytes()).is_ok());
    assert!(decode::action(CLIENT[5].as_bytes()).is_err(), "HTTP takes actions alone");
}

#[test]
fn malformed_messages_are_bad_requests_naming_their_id() {
    assert_eq!(refused("{"), (None, Code::BadRequest));
    assert_eq!(refused(r#"{"type":"ping","id":6,"extra":1}"#), (Some(6), Code::BadRequest));
    assert_eq!(refused(r#"{"type":"ping","id":0}"#), (None, Code::BadRequest));
    assert_eq!(refused(r#"{"type":"ping","id":9007199254740992}"#), (None, Code::BadRequest));
    assert_eq!(refused(r#"{"type":"shout","id":7}"#), (Some(7), Code::BadRequest));
    let input = |stroke: &str| {
        format!(r#"{{"type":"input","id":8,"host":"home","pane":"p1","input":{stroke}}}"#)
    };
    for stroke in [
        r#"{"kind":"text","text":""}"#,
        r#"{"kind":"key","key":"a","code":"key_a","modifiers":16,"pressed":true,"repeat":false,"served":null}"#,
        r#"{"kind":"key","key":"a","code":"key_a","modifiers":0,"pressed":false,"repeat":true,"served":null}"#,
        r#"{"kind":"key","key":"a","code":"KeyA","modifiers":0,"pressed":true,"repeat":false,"served":null}"#,
        r#"{"kind":"mouse","event":"press","x":1,"y":1,"button":null,"modifiers":0}"#,
        r#"{"kind":"wheel","x":1,"y":1,"lines":0}"#,
        r#"{"kind":"focus","gained":1}"#,
    ] {
        assert_eq!(refused(&input(stroke)), (Some(8), Code::BadRequest), "{stroke}");
    }
    let bad_host = r#"{"type":"resize","id":9,"host":"h01","pane":"p","cols":80,"rows":24,"cellWidth":1,"cellHeight":1}"#;
    assert_eq!(refused(bad_host), (Some(9), Code::BadRequest));
    let narrow = r#"{"type":"resize","id":9,"host":"h1","pane":"p","cols":1,"rows":24,"cellWidth":1,"cellHeight":1}"#;
    assert_eq!(refused(narrow), (Some(9), Code::BadRequest));
}

#[test]
fn physical_key_codes_are_only_those_rex_knows() {
    for good in
        ["key_c", "digit_1", "arrow_left", "meta_left", "f1", "f25", "intl_backslash", "page_up"]
    {
        assert!(input::key_code(good), "{good}");
    }
    for bad in ["KeyC", "f0", "f26", "f01", "f+1", "key_ab", "digit_10", "meta", "hyper_left", ""] {
        assert!(!input::key_code(bad), "{bad}");
    }
}

#[test]
fn actions_are_checked_before_they_reach_a_host() {
    let op = |action: Value| super::actions::op(&action);
    for good in [
        json!({"op": "divide", "session": "s", "tab": "t", "border": 0, "ratio": 0.5}),
        json!({"op": "place", "session": "s", "tab": "t", "layer": "f", "bounds": [0.1, 0.1, 0.5, 0.5]}),
        json!({"op": "split", "pane": "p", "direction": "left"}),
        json!({"op": "edit", "session": "s", "tab": null, "edit": {"kind": "move_before", "before": null}}),
        json!({"op": "perform", "name": "x", "args": null, "origin": "key", "pane": null}),
        json!({"op": "put_host", "target": null, "label": "box", "endpoints": ["ssh://box"]}),
        json!({"op": "reconnect"}),
    ] {
        assert!(op(good.clone()).is_ok(), "{good}");
    }
    for bad in [
        json!({"op": "divide", "session": "s", "tab": "t", "border": 0, "ratio": 0.99}),
        json!({"op": "place", "session": "s", "tab": "t", "layer": "f", "bounds": [0.6, 0.0, 0.5, 0.5]}),
        json!({"op": "place", "session": "s", "tab": "t", "layer": "f", "bounds": [0.0, 0.0, 0.01, 0.5]}),
        json!({"op": "split", "pane": "p", "direction": "sideways"}),
        json!({"op": "edit", "session": "s", "tab": null, "edit": {"kind": "rename", "name": "x".repeat(257)}}),
        json!({"op": "perform", "name": "x", "args": [1], "origin": "key", "pane": null}),
        json!({"op": "perform", "name": "x", "args": null, "origin": "mouse", "pane": null}),
        json!({"op": "put_host", "target": null, "label": "box", "endpoints": []}),
        json!({"op": "remove_host", "target": "elsewhere"}),
        json!({"op": "reconnect", "now": true}),
        json!({"op": "teleport"}),
    ] {
        assert_eq!(op(bad.clone()).err().map(|f| f.code), Some(Code::BadRequest), "{bad}");
    }
}

fn question(several: bool, other: bool) -> Question {
    let choice = |id: &str| Choice { id: id.into(), ..Choice::default() };
    let choices = Some(vec![choice("a"), choice("b"), choice("c")]);
    Question { call: "q1".into(), choices, several, other, ..Question::default() }
}

#[test]
fn answers_keep_to_what_a_question_offers() {
    let chosen = |ids: &[&str]| Answer::Chosen(ids.iter().map(|id| id.to_string()).collect());
    assert_eq!(
        commands::checked(&question(false, false), chosen(&["b"])).ok(),
        Some(chosen(&["b"]))
    );
    assert!(commands::checked(&question(false, false), chosen(&["a", "b"])).is_err());
    assert_eq!(
        commands::checked(&question(true, false), chosen(&["c", "a"])).ok(),
        Some(chosen(&["a", "c"]))
    );
    assert!(commands::checked(&question(true, false), chosen(&["a", "a"])).is_err());
    assert!(commands::checked(&question(true, false), chosen(&["z"])).is_err());
    assert!(commands::checked(&question(false, false), Answer::Text("x".into())).is_err());
    assert!(commands::checked(&question(false, true), Answer::Text("x".into())).is_ok());
    assert!(commands::checked(&question(false, true), Answer::Text(String::new())).is_err());
    let free = Question { choices: None, ..question(false, false) };
    assert!(commands::checked(&free, Answer::Text(String::new())).is_ok());
    assert!(commands::checked(&free, chosen(&["a"])).is_err());
    assert_eq!(commands::checked(&free, Answer::Refused).ok(), Some(Answer::Refused));
}

#[test]
fn tabs_and_sessions_come_round_from_either_end() {
    assert_eq!(commands::rotate(3, Some(2), 1), Some(0));
    assert_eq!(commands::rotate(3, Some(0), -1), Some(2));
    assert_eq!(commands::rotate(3, Some(1), 1), Some(2));
    assert_eq!((commands::rotate(3, None, 1), commands::rotate(3, None, -1)), (Some(0), Some(2)));
    assert_eq!((commands::rotate(1, Some(0), 1), commands::rotate(0, None, 1)), (Some(0), None));
    assert_eq!(
        (commands::goto(3, 1), commands::goto(3, 3), commands::goto(3, 4)),
        (Some(0), Some(2), None)
    );
    assert_eq!(
        (commands::goto(3, -1), commands::goto(3, -3), commands::goto(3, -4)),
        (Some(2), Some(0), None)
    );
    assert_eq!(commands::goto(3, 0), None);
}

#[test]
fn server_messages_have_exactly_their_fields() {
    let hello = socket::hello(3, Some(6));
    assert_eq!(
        keys(&hello),
        ["maxMessageBytes", "maxUploadBytes", "peer", "pong", "type", "version"]
    );
    assert!(hello.contains(r#""maxUploadBytes":16777216"#) && hello.contains(r#""pong":6"#));
    assert!(socket::hello(3, None).contains(r#""pong":null"#));
    let error = socket::error(None, &decode::Failure::new(Code::Busy, "Later"));
    assert_eq!(keys(&error), ["code", "id", "message", "type"]);
    assert!(error.contains(r#""code":"busy""#) && error.contains(r#""id":null"#));
    let toast = events::toast(Some("h2"), None, "warning", "Bell");
    assert_eq!(keys(&toast), ["host", "level", "message", "pane", "type"]);
    let copied = events::copied("home", "p1", "selection", "text");
    assert_eq!(keys(&copied), ["host", "pane", "source", "text", "type"]);
}
