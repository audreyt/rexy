# TEST ARCHITECTURE (`tests/`)

_Earned file: score 10 — distinct testing domain across `tests/` and `tests/unit/` (33 files, 6,883 LOC, 333 symbols)._

## OVERVIEW
Splits verification into three tiers: 30 module-included unit test files in `tests/unit/`, 4 opt-in disposable-server integration tests in `tests/live.rs`, and real-window Xvfb/D-Bus GUI smoke scripts in `tests/smoke.py` and `tests/native_input.py`.

## WHERE TO LOOK
| Tier | Path | Notes |
|------|------|-------|
| Unit tests (200 cases) | `tests/unit/*.rs` | 30 files included into `src/` modules via `#[cfg(test)] #[path = "..."] mod tests;` |
| Largest unit suites | `tests/unit/{backend,terminal,wire,ui_commands}.rs` | 1,058L / 1,054L / 634L / 405L — core protocol, VT worker, and command planning coverage |
| Live Rex integration | `tests/live.rs` (959L) | 4 `#[ignore]` tests verifying live RPC, resize/splits/reconnect, uploads, copy-all, keymaps |
| Real-window GUI smoke | `tests/smoke.py` | Spawns disposable Rex server, Xvfb, and D-Bus session; drives built `target/debug/rexy` |
| X11 native input helper | `tests/native_input.py` (213L) | Opt-in `libX11`/`libXtst` input probe on an already-isolated display and disposable pane |

## CONVENTIONS
- **Unit test wiring**: Top-level source modules include `#[cfg(test)] #[path = "../tests/unit/<module>.rs"] mod tests;`; nested modules under `src/terminal/` or `src/ui/` include `#[path = "../../tests/unit/<parent>_<nested>.rs"]` (e.g., `src/ui/keymap.rs` -> `tests/unit/ui_keymap.rs`; `src/main.rs` -> `tests/unit/home.rs`).
- **Private access**: Because unit files compile inside their owning module, they use `use super::*;` to test private helpers directly and run under normal `./scripts/dev test --locked`.
- **Naming & fixtures**: Test functions are descriptive `snake_case` behavioral sentences; fixtures use small local builder helpers; live tests use explicit readiness waits with labels.
- **Opt-in tier commands**:
  - Live integration: `REXY_TEST_SERVER=unix:///.../work/rexy-live-.../server.sock cargo test --test live -- --ignored`
  - GUI smoke: `./scripts/dev build --locked && python3 tests/smoke.py` (requires `rex`, `Xvfb`, `dbus-run-session`, `xclip`, ImageMagick)
  - X11 input probe: `python3 tests/native_input.py` on an already-isolated X11 display and disposable pane

## ANTI-PATTERNS
- **NEVER** drop a new `.rs` file into `tests/unit/` without adding the matching `#[cfg(test)] #[path = "..."] mod tests;` in its `src/` module — Cargo ignores `tests/unit/` as standalone targets.
- **NEVER** bypass `tests/live.rs` endpoint safety guards: `endpoint()` enforces `REXY_TEST_SERVER` with `unix://`, `rexy`, and `/work/`, and config mutations require `/work/rexy-live-` or `/work/rexy-smoke-`.
- **NEVER** run `tests/smoke.py` or `tests/native_input.py` against the active desktop display or user Rex server.
- **NEVER** edit disposable-server test helpers to read `REX_SERVER` or fall back to `$XDG_RUNTIME_DIR/rex/server.sock`.
