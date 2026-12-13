use super::{
    Options, auth, decode, events, hosts,
    hub::{self, Command, Hub},
    publish::{self, Mirror, Publisher},
};
use crate::model::{Host, Question, View};
use serde_json::Value;
use std::sync::{Arc, atomic::Ordering};
use tokio::sync::watch;

fn options() -> Options {
    Options {
        listen: "127.0.0.1:0".parse().unwrap(),
        token: None,
        endpoint: "unix:/nonexistent/rexy-web-hub.sock".into(),
        session: Some("s9".into()),
        qr: false,
    }
}

fn runner() -> (hub::Runner, Arc<super::Shared>) {
    hub::start(&options(), auth::Secret::new("t".into()).unwrap(), watch::channel(None).1)
}

fn state(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn host(label: &str, endpoints: &[&str]) -> Host {
    let endpoints = endpoints.iter().map(|e| e.to_string()).collect();
    Host { id: label.to_uppercase(), label: label.into(), endpoints, source: String::new() }
}

#[test]
fn each_old_connection_is_kept_once_and_only_by_an_exact_match() {
    let old = vec![
        ("a".to_string(), vec!["ssh://a".to_string()]),
        ("b".to_string(), vec!["x".into(), "y".into()]),
    ];
    let listed = [
        host("b", &["x", "y"]),
        host("a", &["ssh://a"]),
        host("a", &["ssh://a"]),
        host("b", &["y", "x"]),
    ];
    assert_eq!(hosts::reuse(&old, &listed), [Some(1), Some(0), None, None]);
    assert_eq!(hosts::home_label("unix:/run/rex.sock"), "This Computer");
    assert_eq!(hosts::home_label("wss://box.example:7297"), "box.example");
    assert_eq!(hosts::home_label("box<b>:7297"), "boxb");
}

#[tokio::test]
async fn the_first_state_is_published_before_any_browser_asks() {
    let (runner, shared) = runner();
    let bundle = shared.latest.borrow().clone();
    let state = state(&bundle.state);
    assert_eq!((state["type"].as_str(), state["rev"].as_u64()), (Some("state"), Some(1)));
    assert_eq!(state["hosts"][0]["label"], "This Computer");
    assert_eq!(state["hosts"][0]["connected"], false);
    assert_eq!(
        state["active"],
        serde_json::json!({"host": "home", "session": null, "tab": null, "pane": null})
    );
    assert_eq!(
        state["keymap"]["commands"]
            .as_array()
            .map(|c| c.iter().any(|c| c["name"] == "client.tab.next")),
        Some(true)
    );
    assert!(state["keymap"]["bindings"].as_array().is_some_and(|b| !b.is_empty()));
    assert_eq!(runner.hub.requested.as_deref(), Some("s9"));
}

#[tokio::test]
async fn size_ownership_goes_to_the_oldest_browser_left() {
    let (runner, shared) = runner();
    tokio::spawn(runner.run());
    let mut peers = Vec::new();
    for _ in 0..3 {
        peers.push(hub::ask(&shared.hub, Command::Join).await.unwrap());
    }
    assert_eq!(peers.iter().map(|p| p.peer).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(state(&peers[2].bundle.state)["sizeOwner"], 1);
    hub::ask(&shared.hub, |reply| Command::TakeSize(3, reply)).await.unwrap();
    assert_eq!(state(&shared.latest.borrow().state)["sizeOwner"], 3);
    shared.hub.send(Command::Leave(3)).await.unwrap();
    hub::ask(&shared.hub, |reply| Command::TakeSize(99, reply)).await.unwrap();
    assert_eq!(state(&shared.latest.borrow().state)["sizeOwner"], 1);
}

fn asked(call: &str) -> Arc<Question> {
    Arc::new(Question {
        call: call.into(),
        title: format!("Question {call}"),
        ..Question::default()
    })
}

fn absorb(hub: &mut Hub, questions: &[&str], settled: &[&str], connected: bool) -> Vec<String> {
    let view = View {
        connected,
        questions: questions.iter().map(|call| asked(call)).collect(),
        settled: settled.iter().map(|call| call.to_string()).collect(),
        ..View::default()
    };
    events::absorb(hub, 0, view);
    hub.questions.iter().map(|pending| pending.question.call.clone()).collect()
}

#[tokio::test]
async fn questions_wait_in_order_until_answered_settled_or_disconnected() {
    let (mut runner, _) = runner();
    let hub = &mut runner.hub;
    assert_eq!(absorb(hub, &["q1", "q2"], &[], true), ["q1", "q2"]);
    assert_eq!(absorb(hub, &["q1"], &[], true), ["q1", "q2"]);
    assert_eq!(absorb(hub, &["q3"], &["q3", "q1"], true), ["q2"]);
    let answer = crate::model::Answer::Refused;
    let failure = super::commands::answer(hub, 0, "q9", answer).err().map(|f| f.code);
    assert_eq!(failure, Some(decode::Code::NotFound));
    let refused = super::commands::answer(hub, 0, "q2", crate::model::Answer::Refused).err();
    assert_eq!(
        refused.map(|f| f.code),
        Some(decode::Code::Disconnected),
        "nothing reaches a dead host"
    );
    assert_eq!(absorb(hub, &[], &[], true), ["q2"]);
    let question = events::question(&hub.questions[0]);
    assert_eq!((question["host"].as_str(), question["choices"].is_null()), (Some("home"), true));
    assert_eq!(absorb(hub, &[], &[], false), Vec::<String>::new());
}

#[tokio::test]
async fn a_wake_marks_its_server_for_the_next_pass() {
    let (runner, _) = runner();
    let home = &runner.hub.servers[0];
    home.dirty.store(false, Ordering::Release);
    runner.hub.wake(0);
    assert!(home.dirty.load(Ordering::Acquire));
}

#[tokio::test]
async fn only_a_new_state_or_a_new_screen_is_published() {
    let (mut runner, shared) = runner();
    let mut events = runner.hub.publisher.subscribe();
    let before = shared.latest.borrow().rev;
    runner.hub.publish();
    assert_eq!(shared.latest.borrow().rev, before);
    assert!(events.try_recv().is_err(), "nothing changed, so nobody is woken");
    runner.hub.size_owner = Some(7);
    runner.hub.publish();
    assert_eq!(shared.latest.borrow().rev, before + 1);
    assert!(matches!(events.try_recv(), Ok(publish::Event::Wake)));
}

#[tokio::test]
async fn a_browser_is_brought_up_with_state_before_screens_and_then_only_changes() {
    let (runner, shared) = runner();
    drop(runner);
    let bundle = shared.latest.borrow().clone();
    let mut mirror = Mirror::new();
    let first = mirror.update(&bundle, true).await.unwrap();
    assert_eq!(first.len(), 2);
    assert_eq!(state(&first[0])["type"], "state");
    let vacant = state(&first[1]);
    assert_eq!(
        vacant,
        serde_json::json!({"type": "frame", "rev": bundle.rev, "host": "home", "pane": null, "seq": 0, "screen": null})
    );
    assert!(mirror.update(&bundle, false).await.unwrap().is_empty());
    assert_eq!(
        mirror.update(&bundle, true).await.unwrap().len(),
        2,
        "a refresh after lag sends it all again"
    );
    assert!(mirror.targets(&bundle).is_empty());
}

#[tokio::test]
async fn notices_reach_every_browser_once_and_a_slow_one_learns_it_lagged() {
    let (publisher, _) = Publisher::new();
    let mut slow = publisher.subscribe();
    for at in 0..70 {
        publisher.notice(events::toast(None, None, "info", &format!("{at}")));
    }
    assert!(matches!(slow.recv().await, Err(tokio::sync::broadcast::error::RecvError::Lagged(6))));
}
