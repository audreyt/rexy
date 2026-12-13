use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use eframe::egui;

const DEFAULT_LISTEN: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7420);

const HELP: &str = "\
rexy — a minimal Rex client

Usage:
  rexy [--server ENDPOINT] [--session ID] [--probe]
  rexy serve [--listen ADDR] [--token SECRET] [--server ENDPOINT] [--session ID] [--no-qr]
  rexy --web [--listen ADDR] [--token SECRET] [--server ENDPOINT] [--session ID] [--no-qr]

  -S, --server  Unix socket, host name, ssh://, ws:// or wss:// Rex endpoint
      --session Open at an existing session by its full ID
      --probe   Verify attachment and Ghostty decoding without opening a window
      --web     Serve the browser client instead of opening a desktop window
      --listen  IPv4:port or [IPv6]:port for web mode (default 127.0.0.1:7420)
      --token   Pairing secret: 1-64 chars from A-Z a-z 0-9 . _ ~ - (default: random)
      --no-qr   Omit the terminal QR code when starting web mode
  -h, --help    Show this help
      --version Show version

Defaults to your Rex home, as REX_HOME or `rex home set` chose it, then the
local Rex socket. Closing the client or stopping `rexy serve` leaves your
sessions running.

Web mode binds 127.0.0.1:7420 by default, which is reachable only on this
machine. To reach it from a phone, bind an explicit address on a trusted
network or forward the port to phone localhost; prefer HTTPS via a trusted
proxy or tunnel for non-loopback links.";

/// Rex's home, where one has been chosen: the server this machine follows for its
/// hosts. `named` is what REX_HOME holds, which comes first, and `file` what `rex
/// home set` wrote to home.json. REX_SERVER is not asked: in a Rex terminal it
/// names that terminal's server, and Rex does not take it for home either.
fn home(named: Option<String>, file: Option<String>) -> Option<String> {
    let chosen = || {
        let home: serde_json::Value = serde_json::from_str(&file?).ok()?;
        Some(home["endpoint"].as_str()?.to_owned())
    };
    let set = |home: &String| !home.is_empty();
    named.filter(set).or_else(chosen).filter(set)
}

fn default_endpoint() -> String {
    let file = rexy::ui::state_home().map(|state| state.join("rex/home.json"));
    let file = file.and_then(|file| std::fs::read_to_string(file).ok());
    let chosen = file.is_some();
    if let Some(home) = home(std::env::var("REX_HOME").ok(), file) {
        return home;
    }
    if chosen {
        eprintln!("Rex's home.json names no home rexy can read; opening the local server.");
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| {
        // SAFETY: geteuid has no arguments and cannot fail.
        PathBuf::from(format!("/run/user/{}", unsafe { libc::geteuid() }))
    });
    format!("unix:{}", runtime.join("rex/server.sock").display())
}

enum Mode {
    Help,
    Version,
    Probe {
        endpoint: Option<String>,
    },
    Web {
        listen: SocketAddr,
        token: Option<String>,
        endpoint: Option<String>,
        session: Option<String>,
        qr: bool,
    },
    Desktop {
        endpoint: Option<String>,
        session: Option<String>,
    },
}

fn valid_token(token: &str) -> bool {
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"._~-".contains(&byte);
    (1..=64).contains(&token.len()) && token.bytes().all(allowed)
}

fn parse_listen(value: &str) -> Result<SocketAddr, String> {
    if value.contains('%') {
        return Err(format!("Invalid --listen address: {value}. Scope IDs are not supported."));
    }
    value.parse::<SocketAddr>().map_err(|_| {
        format!("Invalid --listen address: {value}. Expected IPv4:port or [IPv6]:port.")
    })
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Mode, String> {
    let mut args = args.into_iter();
    let mut first = true;
    let mut web = false;
    let mut probe = false;
    let mut endpoint = None;
    let mut session = None;
    let mut listen = None;
    let mut token = None;
    let mut no_qr = false;
    while let Some(arg) = args.next() {
        let is_first = std::mem::take(&mut first);
        match arg.as_str() {
            "serve" if is_first => web = true,
            "--web" => {
                if web {
                    return Err("Web mode was already selected".into());
                }
                web = true;
            }
            "--server" | "-S" => {
                endpoint = Some(args.next().ok_or("--server requires an endpoint")?);
            }
            "--session" => {
                let id = args
                    .next()
                    .filter(|id| !id.is_empty() && !id.starts_with('-'))
                    .ok_or("--session requires a session ID")?;
                session = Some(id);
            }
            "--listen" => {
                if listen.is_some() {
                    return Err("--listen cannot be given more than once".into());
                }
                let raw =
                    args.next().ok_or("--listen requires an IPv4:port or [IPv6]:port address")?;
                listen = Some(parse_listen(&raw)?);
            }
            "--token" => {
                if token.is_some() {
                    return Err("--token cannot be given more than once".into());
                }
                let secret = args.next().ok_or("--token requires a secret")?;
                if !valid_token(&secret) {
                    return Err(
                        "--token must be 1 to 64 of the characters A-Z a-z 0-9 . _ ~ -".into()
                    );
                }
                token = Some(secret);
            }
            "--no-qr" => {
                if no_qr {
                    return Err("--no-qr cannot be given more than once".into());
                }
                no_qr = true;
            }
            "--probe" => probe = true,
            "--help" | "-h" => return Ok(Mode::Help),
            "--version" => return Ok(Mode::Version),
            _ => return Err(format!("Unknown argument: {arg}. Try --help.")),
        }
    }
    if !web && (listen.is_some() || token.is_some() || no_qr) {
        return Err("--listen, --token and --no-qr require `rexy serve` or `--web`".into());
    }
    if web {
        if probe {
            return Err("--probe cannot be used with web mode".into());
        }
        if endpoint.as_deref() == Some("") {
            return Err("--server requires a non-empty endpoint in web mode".into());
        }
        return Ok(Mode::Web {
            listen: listen.unwrap_or(DEFAULT_LISTEN),
            token,
            endpoint,
            session,
            qr: !no_qr,
        });
    }
    if probe {
        if session.is_some() {
            return Err("--session opens a window and cannot be used with --probe".into());
        }
        return Ok(Mode::Probe { endpoint });
    }
    Ok(Mode::Desktop { endpoint, session })
}

fn main() -> eframe::Result {
    let mode = parse_args(std::env::args().skip(1)).unwrap_or_else(|message| {
        eprintln!("{message}");
        std::process::exit(2);
    });
    match mode {
        Mode::Help => {
            println!("{HELP}");
            Ok(())
        }
        Mode::Version => {
            println!("rexy {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Mode::Web { listen, token, endpoint, session, qr } => {
            let endpoint = endpoint.unwrap_or_else(default_endpoint);
            let options = rexy::web::Options { listen, token, endpoint, session, qr };
            if let Err(error) = rexy::web::serve(options) {
                eprintln!("{error:#}");
                std::process::exit(1);
            }
            Ok(())
        }
        Mode::Probe { endpoint } => {
            let endpoint = endpoint.unwrap_or_else(default_endpoint);
            match rexy::backend::probe(endpoint, std::time::Duration::from_secs(12)) {
                Ok(summary) => println!("{summary}"),
                Err(error) => {
                    eprintln!("{error:#}");
                    std::process::exit(1);
                }
            }
            Ok(())
        }
        Mode::Desktop { endpoint, session } => {
            let endpoint = endpoint.unwrap_or_else(default_endpoint);
            // The window's fonts are found among this machine's, which are listed
            // while it opens.
            rexy::ui::fonts::list();
            let mut remembered = rexy::ui::Remembered::load();
            remembered.requested = session;
            let options = eframe::NativeOptions {
                viewport: egui::ViewportBuilder::default()
                    .with_title("Rexy")
                    // The window draws its own frame, in the row its tabs and buttons have.
                    .with_decorations(false)
                    // Its corners are round, and what lies behind the window shows past them.
                    .with_transparent(true)
                    .with_inner_size(remembered.kept.window)
                    .with_min_inner_size(rexy::ui::LEAST_WINDOW)
                    .with_app_id(rexy::notify::APP_ID)
                    .with_icon(rexy::ui::icon()),
                renderer: eframe::Renderer::Glow,
                // Ctrl+C, X and V belong to terminal programs; the UI maps the clipboard itself.
                clipboard_shortcuts: false,
                ..Default::default()
            };
            eframe::run_native(
                "Rexy",
                options,
                Box::new(move |cc| Ok(Box::new(rexy::ui::App::new(cc, endpoint, remembered)))),
            )
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/home.rs"]
mod tests;
