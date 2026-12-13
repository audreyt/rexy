use super::*;

#[test]
fn home_is_the_one_rex_follows() {
    let file = || Some(r#"{"endpoint": "ssh://studio", "host_id": "0e9d"}"#.to_owned());
    let named = || Some("attic".to_owned());
    // REX_HOME comes before the home that was chosen with `rex home set`.
    assert_eq!(home(named(), file()).as_deref(), Some("attic"));
    assert_eq!(home(None, file()).as_deref(), Some("ssh://studio"));
    assert_eq!(home(Some(String::new()), file()).as_deref(), Some("ssh://studio"));
    // With neither, and with a file that names none, home is this machine.
    assert_eq!(home(None, None), None);
    assert_eq!(home(None, Some("{}".into())), None);
    assert_eq!(home(None, Some("not JSON".into())), None);
}

fn argv(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

#[test]
fn serve_and_web_alias_parse_all_options_and_defaults() {
    match parse_args(argv(&["serve"])).unwrap() {
        Mode::Web { listen, token, endpoint, session, qr } => {
            assert_eq!(listen, DEFAULT_LISTEN);
            assert_eq!(token, None);
            assert_eq!(endpoint, None);
            assert_eq!(session, None);
            assert!(qr);
        }
        _ => panic!("expected web mode"),
    }
    match parse_args(argv(&[
        "-S",
        "first",
        "--listen",
        "[::1]:0",
        "--token",
        "-leading_ok.1~",
        "--web",
        "--server",
        "ssh://studio",
        "--session",
        "sess-1",
        "--session",
        "sess-2",
        "--no-qr",
    ]))
    .unwrap()
    {
        Mode::Web { listen, token, endpoint, session, qr } => {
            assert_eq!(listen, "[::1]:0".parse().unwrap());
            assert_eq!(token.as_deref(), Some("-leading_ok.1~"));
            assert_eq!(endpoint.as_deref(), Some("ssh://studio"));
            assert_eq!(session.as_deref(), Some("sess-2"));
            assert!(!qr);
        }
        _ => panic!("expected web mode"),
    }
}

#[test]
fn cli_rejects_bad_web_flags_without_echoing_secrets() {
    let secret = "bad secret with spaces!";
    let error = parse_args(argv(&["serve", "--token", secret])).err().unwrap();
    assert!(!error.contains(secret));
    for bad in [
        &["serve", "--web"][..],
        &["--web", "--web"][..],
        &["--web", "serve"][..],
        &["--listen", "127.0.0.1:7420"][..],
        &["--token", "abc"][..],
        &["--no-qr"][..],
        &["serve", "--probe"][..],
        &["--web", "--probe"][..],
        &["serve", "--listen", "127.0.0.1:1", "--listen", "127.0.0.1:2"][..],
        &["serve", "--token", "a", "--token", "b"][..],
        &["serve", "--no-qr", "--no-qr"][..],
        &["serve", "--listen", "[fe80::1%1]:7420"][..],
        &["serve", "--listen", "localhost:7420"][..],
        &["serve", "--listen"][..],
        &["serve", "--token"][..],
        &["serve", "--server", ""][..],
        &["serve", "--session", ""][..],
        &["serve", "--session", "--no-qr"][..],
        &["--probe", "--session", "abc"][..],
    ] {
        assert!(parse_args(argv(bad)).is_err(), "expected failure for {bad:?}");
    }
}

#[test]
fn option_values_are_never_scanned_as_flags_and_desktop_semantics_hold() {
    match parse_args(argv(&["-S", "serve", "--session", "s1"])).unwrap() {
        Mode::Desktop { endpoint, session } => {
            assert_eq!(endpoint.as_deref(), Some("serve"));
            assert_eq!(session.as_deref(), Some("s1"));
        }
        _ => panic!("expected desktop mode"),
    }
    match parse_args(argv(&["--server", "--web"])).unwrap() {
        Mode::Desktop { endpoint, session } => {
            assert_eq!(endpoint.as_deref(), Some("--web"));
            assert_eq!(session, None);
        }
        _ => panic!("expected desktop mode"),
    }
    match parse_args(argv(&["serve", "--token", "-h"])).unwrap() {
        Mode::Web { token, .. } => assert_eq!(token.as_deref(), Some("-h")),
        _ => panic!("expected web mode"),
    }
    assert!(matches!(parse_args(argv(&["serve", "--help"])).unwrap(), Mode::Help));
    assert!(matches!(parse_args(argv(&["--version"])).unwrap(), Mode::Version));
    assert!(
        HELP.contains("rexy serve")
            && HELP.contains("rexy --web")
            && HELP.contains("127.0.0.1:7420")
    );
}
