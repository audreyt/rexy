# DESKTOP UI SUBSYSTEM (`src/ui/`)

_Earned file: score 12 — high complexity & distinct egui/canvas/Wayland domain (`src/ui.rs` + 26 child modules, 8,182 LOC, 416 symbols, 174 exports)._

## OVERVIEW
Centralized `eframe::App` shell in `src/ui.rs` coordinating multi-host `Server` views, custom borderless window chrome, direct cell-painted terminal panes, keymap/command planning, overlays, and Linux Wayland/X11 platform hooks.

## WHERE TO LOOK
| Group | Files | Role |
|-------|-------|------|
| Orchestration & chrome | `../ui.rs` (828L), `frame.rs`, `style.rs` (1,060L), `toolbar.rs`, `sidebar.rs`, `rows.rs` (611L) | `App`/`Server` state, rounded borderless frame, palette/icons/widgets, tab strip, sidebar & DnD rows |
| Terminal painting & layout | `pane.rs` (574L), `render.rs` (422L), `boxes.rs`, `fonts.rs`, `borders.rs`, `floats.rs`, `motion.rs` | `PaneView`/`Grid` direct cell shaping, custom box/block glyphs, fontique lookup, split/float drag & animations |
| Input, keymap & commands | `commands.rs` (896L), `keymap.rs`, `keys.rs`, `input.rs`, `pointer.rs`, `find.rs` | Command table + `Standing::plan` -> `Deed` -> `App::act`, server keymap, egui->VT/IME translation, mouse/wheel, find |
| Multi-host & overlays | `agents.rs`, `heard.rs`, `peek.rs`, `palette.rs` (509L), `hosts.rs`, `close.rs` | Cross-server activity/bells/mute, off-screen `Peek` card, searchable palette + server `Question`s, 2-press close |
| Platform & persistence | `offers.rs`, `raise.rs`, `remembered.rs` | Wayland clipboard/DnD listener thread, Wayland activation-token raise, debounced `state.json` persistence |

## CONVENTIONS
- **Render order**: `App::ui` runs `style::theme` -> `frame::ground` -> `sidebar` -> `toolbar` -> `pane::terminal_pane` (with `motion::Motion::place`, `floats::held`, `borders`) -> overlays (`peek`, `palette`, toasts).
- **Direct terminal painting**: Terminal cells are painted directly by `render::PaneView` (NOT egui widgets), caching shaped rows by source `Row` address and invalidating on font/atlas change; `boxes::paint` draws box-drawing/block glyphs as crisp geometry.
- **Home-server authority**: `servers[0]` (home) is the sole source of server keymaps (`keymap.rs`), remote host lists (`follow_hosts`), and cross-server action relay (`keys::relay`).
- **Deferred server switch**: `App::open`/`turn` defers switching `current` until next frame so actions triggered during the current frame stay bound to the originating server.
- **Super = Cmd**: Shortcut resolution (`keymap.rs`, `commands.rs`) binds macOS Cmd equivalents to `SUPER` while keeping Ctrl/Alt; `pane.rs` uses `SUPER` + click (via `self.keyboard.bits(...) & SUPER`) to follow links.
- **Persistence & timers**: `remembered.rs` debounces saves and writes via sibling `state.new` atomic rename; `close.rs` expires 2-press confirmation after 4 s (or on pointer leave); `floats.rs` holds optimistic drag geometry up to 3 s until server catches up.

## ANTI-PATTERNS
- **NEVER** render terminal grids as egui text widgets (breaks shaping cache, Kitty graphics layers, and box-drawing alignment).
- **NEVER** rely on egui's built-in Wayland clipboard/drop or window-raise alone: keep Wayland-specific isolation in `offers.rs` (dedicated data-device thread) and `raise.rs` (activation tokens), returning graceful no-ops off Wayland.
- **NEVER** remove `Keyboard::settle`'s empty-preedit filter in `input.rs`: Wayland sends duplicate empty IME preedit events that otherwise cause a repaint loop.
- **NEVER** mutate `servers[i]` for another host during the same frame as a server switch without routing through `App::tell(server, action)`.
- **NEVER** enable `Ctrl+C/X/V` clipboard shortcuts globally: `keys.rs` restores them only when a UI text input holds focus.
