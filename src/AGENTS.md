# CORE RUNTIME, PROTOCOL & VT ENGINE (`src/`)

_Earned file: score 9 — distinct non-UI runtime, Rex wire protocol, and Ghostty VT worker domain (14 top-level `.rs` files + `src/terminal/`, 8,909 LOC, 557 symbols, 201 exports)._

## OVERVIEW
Owns the async Tokio Rex RPC/data client (`backend`, `wire`, `ssh`, `upload`, `fetch`), UI-facing snapshot model (`model`), per-pane `libghostty-vt` worker threads (`terminal/`), Ghostty config watcher (`ghostty`), link parser (`link`), D-Bus notifications (`notify`), and program icon metadata (`program`).

## WHERE TO LOOK
| Concern | File | Key Symbols & Notes |
|---------|------|---------------------|
| Connection & RPC orchestration | `src/backend.rs` (2,501L) | `Client::spawn`, `probe`, `run_connected`; named `rex-io` Tokio current-thread OS thread |
| Rex wire framing & RPC | `src/wire.rs` (931L) | Private module; `Control::connect`, `control_loop`, `Rpc`, `Event`, `Answer`, data streams |
| Snapshot & action types | `src/model.rs` (934L) | `View::settle`, `View::follow`, `View::unshown`, `Action`, `Session`, `Tab`, `Pane`, `Float`, `Host` |
| Ghostty VT worker | `src/terminal.rs` (1,136L) | `TerminalHandle`, `Frame`, `Row`, `Cell`, `Look`, `Picture`, `Placed`; named `rex-terminal` thread per pane |
| Caret / find / request / select | `src/terminal/{caret,find,request,select}.rs` | Private submodules; `terminal.rs` re-exports `Mark`, `Motion`, `Shape`, `Request`, `Scroll`, `Copied` |
| Ghostty config & theme watch | `src/ghostty.rs` | `Theme`, `theme()`, `fonts()`; recursive `config-file` (`?` optional) loader + dir-swap watcher |
| SSH socket tunnel | `src/ssh.rs` | Private module; `Tunnel::open` asks remote `rex` for socket path and forwards to local Unix socket |
| File upload & remote fetch | `src/upload.rs`, `src/fetch.rs` | Reserve via control RPC, transfer bytes over dedicated data socket; `upload::quoted` pastes paths |
| Links, D-Bus, icons | `src/link.rs`, `src/notify.rs`, `src/program.rs` | `link::at`/`open`, `notify::{Herald,Desktop}`, `program::Program` (includes `$OUT_DIR/icons.rs`) |

## CONVENTIONS
- **Thread & channel topology**: `backend::Client::spawn` runs a single-threaded Tokio runtime on `rex-io` (bounded `mpsc(256)` for UI actions); each pane spawns its own `rex-terminal` OS thread fed by bounded `flume(16)` chunks and publishing `RwLock<Option<Arc<Frame>>>`.
- **Wire queue bounds**: `wire.rs` caps outstanding RPCs (`MAX_IN_FLIGHT = 64`) paired with oneshot replies, while control events use an unbounded MPSC so reply readers never stall behind event consumers.
- **Event priority**: `backend.rs` uses `tokio::select! { biased; ... }` so server events are applied before RPC answers, preserving server revision order.
- **Ghostty config watching**: Recursive `config-file` includes enforce depth limit 16 with cycle detection; theme watcher debounces 200 ms and tracks replaced parent directories.
- **Idle pane semantics**: `model.rs` treats a pane as `idle` only when running its original shell at its prompt (safe to close without confirmation).
- **Private vs public boundary**: Keep `wire`, `ssh`, `fetch`, and `src/terminal/*` private; expose only curated contracts via `src/lib.rs` and `src/terminal.rs` re-exports.

## ANTI-PATTERNS
- **NEVER** drop or timeout `TerminalHandle::feed()` chunks: backpressure on `flume(16)` is intentional so VT bytes are never lost.
- **NEVER** share Ghostty's `Rc<RefCell<Renderer>>` across threads or call `graphics::set_png_decoder` outside one-time `Once` setup (`SAFETY` invariant in `src/terminal.rs`).
- **NEVER** forward stale queued actions across a reconnect: `backend.rs` drains pending actions on connection failure and rejects non-reconnect actions while disconnected.
- **NEVER** apply ordinary RPC timeout eviction to `client.action` in `src/wire.rs`: the server owns action lifetime and interactive question completion.
- **NEVER** retry timed-out wire RPCs blindly (`wire.rs` forbids automatic retry).
