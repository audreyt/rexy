# PROJECT KNOWLEDGE BASE

**Generated:** 2026-12-13T03:28:13.027Z
**Commit:** 01db5a4
**Branch:** main

## OVERVIEW
Rexy is a minimal native Linux desktop client for the Rex terminal multiplexer, built with Rust 2024 (`eframe`/`egui` + `libghostty-vt`). Single-package Cargo repo exposing both a binary (`src/main.rs`) and library (`src/lib.rs`).

## STRUCTURE
```
rexy/
├── .cargo/config.toml      # Forces LIBGHOSTTY_VT_SYS_OPTIMIZE=ReleaseFast
├── assets/                 # Bundled Inter/JetBrains fonts, desktop entry, app SVG; icons/ is fetched-only
├── scripts/                # `dev` (Cargo wrapper + local Zig fallback), `icons` (optional icon fetch)
├── src/                    # Core backend, protocol, Ghostty VT workers, CLI (see src/AGENTS.md)
│   ├── terminal/           # Caret, incremental find, requests, pointer selection
│   └── ui/                 # 27 egui/canvas/Wayland UI modules (see src/ui/AGENTS.md)
├── tests/                  # Integration/live/smoke harnesses + module-included unit/ (see tests/AGENTS.md)
├── build.rs                # Generates $OUT_DIR/icons.rs from optional assets/icons/*.svg
├── mise.toml               # Pins Zig 0.17.1 (needed to build libghostty-vt)
└── rust-toolchain.toml     # Pins Rust 1.100.0 + rustfmt + clippy
```

## WHERE TO LOOK
| Task | Location | Notes |
|------|----------|-------|
| CLI args, home endpoint, `--probe` | `src/main.rs` | Parses `--server`/`-S`, `--session`, `--probe`; runs `eframe::run_native` |
| Crate exports & module privacy | `src/lib.rs` | `fetch`, `ssh`, `wire` are private; rest are `pub` |
| Async Rex RPC & stream lifecycle | `src/backend.rs` | 2,501 LOC; `Client`, `probe()`, Tokio `rex-io` thread (see `src/AGENTS.md`) |
| UI-facing state & action contract | `src/model.rs` | `View`, `Action`, `Session`, `Tab`, `Pane`, `Float`, `Host`, `Question` |
| Ghostty VT worker & frames | `src/terminal.rs` | 1,136 LOC; per-pane `rex-terminal` thread, `Arc<Frame>` snapshots |
| Desktop shell, canvas, shortcuts | `src/ui.rs`, `src/ui/` | 27 child modules; `App`, `PaneView`, `commands`, `keymap` (see `src/ui/AGENTS.md`) |
| Ghostty config & theme watcher | `src/ghostty.rs` | Parses `config-file` includes, watches dir/file swaps |
| Remote SSH / upload / fetch / links | `src/ssh.rs`, `src/upload.rs`, `src/fetch.rs`, `src/link.rs` | SSH Unix-socket forwarding, data-channel file transfers, link detection |
| Desktop D-Bus notifications | `src/notify.rs` | `zbus` session notifications; `APP_ID = "dev.rexy.client"` |
| Program icon catalog & buildgen | `src/program.rs`, `build.rs` | 156 icon names; optional SVG embedding via `assets/icons/` |
| Unit, live & GUI smoke tests | `tests/unit/`, `tests/live.rs`, `tests/smoke.py` | See `tests/AGENTS.md` |

## CODE MAP
_Note: LSP daemon timed out and `ast-grep` is absent; reference centrality is unmeasured via LSP (cross-file lexical reference counts verified directly across all `.rs` files)._

| Symbol | Type | Location | Refs | Role |
|--------|------|----------|------|------|
| `Action` | enum | `src/model.rs` | 299 | All UI-to-backend mutations and Rex server requests |
| `View` | struct | `src/model.rs` | 117 | Immutable per-server snapshot polled by UI (`sessions`, `hosts`, `peeked`, `questions`) |
| `Pane` / `Tab` | struct | `src/model.rs` | 113 / 107 | Terminal pane metadata + `Arc<Frame>`, tiled & floating tab layout |
| `Request` / `Scroll` | enum | `src/terminal/request.rs` | 91 / 52 | UI-to-terminal-worker commands (scroll, select, find, caret, copy) |
| `Program` | struct | `src/program.rs` | 55 | Recognized CLI/agent program names and optional icon lookup |
| `Frame` / `Row` | struct | `src/terminal.rs` | 40 / 28 | Immutable decoded Ghostty screen snapshot, cursor, selection, Kitty pictures |
| `App` | struct | `src/ui.rs` | 37 | Top-level `eframe::App` owning multi-host `servers`, `PaneView`s, overlays |
| `Keys` | struct | `src/ui/keymap.rs` | 27 | Server keymap parser, chord/mode resolver, shortcut display |
| `Client` | struct | `src/backend.rs` | 23 | Backend handle bridging UI to `rex-io` Tokio runtime |
| `PaneView` / `Grid` | struct | `src/ui/render.rs` | 23 / 22 | Direct cell shaper, cached row painter, and grid geometry |

## CONVENTIONS
- **Toolchains**: Rust `1.100.0` (`rust-toolchain.toml`) and Zig `0.17.1` (`mise.toml`) are pinned; `libghostty-vt` is pinned to a Git rev in `Cargo.toml` and compiled `ReleaseFast` via `.cargo/config.toml`.
- **Dev profile speed**: `[profile.dev.package."*"]` sets `opt-level = 2` and `debug = false` so Ghostty/egui stay usable in debug builds.
- **Unit test layout**: 30 unit test files live under `tests/unit/` and are included inside source modules via `#[cfg(test)] #[path = "..."] mod tests;` (not Cargo integration targets).
- **Home endpoint precedence**: `REX_HOME` env > `state_home()/rex/home.json` (`endpoint` field) > `$XDG_RUNTIME_DIR/rex/server.sock`. Never reads `REX_SERVER`.
- **Optional program icons**: `assets/icons/*.svg` are omitted from Git; `build.rs` compiles cleanly with zero SVGs or embeds whatever `./scripts/icons` fetched.

## ANTI-PATTERNS (THIS PROJECT)
- **NEVER** commit `assets/icons/*.svg` (Superlogical Rex icons lack redistribution licence here; see `assets/icons/NOTICE.md`).
- **NEVER** point `tests/live.rs` or `tests/smoke.py` at a real user Rex server (use disposable `/work/rexy-*` servers only).
- **NEVER** drop terminal VT chunks or call `libghostty-vt` outside its owning `rex-terminal` worker thread (`src/terminal.rs`).
- **NEVER** enable egui `clipboard_shortcuts` (`src/main.rs`) or `zoom_with_keyboard` (`src/ui/style.rs`): terminal programs own `Ctrl+C/X/V` and `Ctrl+/-`.
- **NEVER** open `file:` URLs from terminal output (`src/link.rs`); remote panes may show untrusted host paths.

## UNIQUE STYLES
- **Literary prose**: Doc comments, `README.md`, and commit messages use idiomatic, present-tense English sentences; commit titles are sentence case without conventional-commit prefixes (e.g., `Open pane links with Super-click`).
- **Behavior-sentence tests**: Unit test functions use full `snake_case` behavioral statements (e.g., `home_is_the_one_rex_follows`).
- **Focused sub-guides**: Core runtime invariants live in `src/AGENTS.md`, egui/Wayland UI architecture in `src/ui/AGENTS.md`, and test harnesses in `tests/AGENTS.md`.

## COMMANDS
```bash
mise install                                              # Install pinned Zig 0.17.1
./scripts/icons                                           # Optional: fetch program SVG icons
./scripts/dev test --locked                               # Run 200 unit tests (uses local Zig fallback)
./scripts/dev clippy --locked --all-targets -- -D warnings
./scripts/dev build --locked && ./target/debug/rexy --probe
mise exec -- cargo build --release --locked               # Release binary (thin LTO, 1 CGU, stripped)
./scripts/dev build --locked && python3 tests/smoke.py    # Real-window Xvfb + D-Bus GUI smoke test
```

## NOTES
- Unofficial Linux-only client (`wayland` + `x11` via `eframe::Renderer::Glow`); closing the window leaves Rex sessions running.
- `--session ID` opens a specific home session once without overwriting `state.json`, and is mutually exclusive with `--probe`.
- Remote control by other Rex clients is off by default; SSH targets require non-prompting auth and `rex` installed remotely; moving panes across sessions is unsupported.
