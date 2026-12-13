# Rexy

A small, fast, native Linux client for [Rex](https://www.superlogical.com/rex), built with Rust, egui and libghostty.

> **This is a fork.** [audreyt/rexy-fold](https://github.com/audreyt/rexy-fold) carries Rexy past [haydn-jones/rexy](https://github.com/haydn-jones/rexy), where the desktop client comes from. It adds `rexy serve`, a browser bridge with a client made for the Google Pixel 11 Pro Fold, which reaches its servers over the home network or the Cloudflare WARP mesh. What belongs upstream goes there as a pull request; the rest stays here.

![Rexy showing a split tab: an editor, a chart drawn in the terminal and a training log, beside a sidebar of sessions on three servers](assets/screenshot.png)

Every Rex server you use, with its sessions and tabs, in one window: a sidebar that tells you what each agent is doing, split panes, and a Ghostty terminal in each of them. Closing the window leaves your sessions running, and connecting never starts or installs a server.

Rexy is unofficial and not affiliated with Superlogical. It is early software for Linux, on Wayland and X11.

## Features

- **Every server in one sidebar.** Your home server and every host it knows of, over a Unix socket, SSH or WebSocket.
- **Agent status at a glance.** Each tab shows its programs, a status dot and a line such as *Working* or *Needs approval*. An activity view gathers every pane that needs you, on every server, with how long it has waited.
- **Answer an agent without leaving your tab.** Peek at a pane that needs you: its terminal opens over the tab you are in and takes the keyboard, so you answer and carry on. The same key takes you to the next one, and closes the peek after the last. Coming back to the window, you are told what came to need you while you were away.
- **Notifications that take you there.** Click one to go to the pane that sent it.
- **Splits.** Split, resize and zoom panes, and move them between tabs.
- **Floating panes.** A scratch terminal over any tab: one key makes it, takes you to it, and from it puts it away, still running. Float any pane out of the layout and dock it again, and move and resize it with the mouse. They are Rex's own floating layers, so every client sees them.
- **A real terminal.** libghostty does the emulation: Kitty graphics and their animations, hyperlinks, search through the whole history, and your Ghostty theme and font.
- **Files and pictures reach the pane's machine.** Drop files on a pane, or paste a picture, and their paths are typed there. For a server on another machine they are sent to it first.
- **Rex's own keymap**, from your home server's `init.lua`, and a command palette, where the actions you write there ask their questions. They act on the session on show, whichever server it is on, and can call your other servers by name.

## Install

Rexy builds from source, with Rust 1.100 and Zig 0.17.x. Both are pinned for [mise](https://mise.jdx.dev/):

```sh
mise install
./scripts/icons    # optional: program icons
mise exec -- cargo build --release --locked
install -Dm755 target/release/rexy ~/.local/bin/rexy
```

Without mise, put Zig on `PATH` or point `ZIG` at it. A desktop entry and an icon to install are in `assets/`.

The program icons are Superlogical's and are not in this repository. See [assets/icons/NOTICE.md](assets/icons/NOTICE.md) before passing on a build that includes them.

## Usage

```sh
rexy                          # your Rex home, or else this machine's server
rexy --server ssh://studio    # or unix:///path, ws://, wss://, or a host name
rexy --session "$id"          # the full session_id from rex ls --json
rexy serve                    # serve the browser client on 127.0.0.1:7420
rexy --web --listen 0.0.0.0:7420 --no-qr
```

`--session` opens the window at an existing session on the chosen server. If it was
the last session shown, you get your tab back too. If the session is gone, Rexy
tells you and opens as usual. The choice is made once, when the server connects.

### Browser and Pixel Fold client

`rexy serve` (or `rexy --web`) runs a single HTTP and WebSocket bridge over the
same Rex backend and libghostty terminal workers, serving an embedded standalone
PWA with no external dependencies or build step. It binds `127.0.0.1:7420` by
default, generates a random 43-character secret (or uses `--token SECRET`, 1 to
64 characters from `A-Z a-z 0-9 . _ ~ -`), and prints a pairing URL and QR code
(omitted with `--no-qr`).

- **Reachability and security.** Loopback serves only this machine. For a phone,
  bind an explicit address on a trusted network or forward the port to phone
  localhost; prefer HTTPS through a trusted proxy or tunnel because plain HTTP
  carries credentials and terminal bytes in clear and PWA installation requires a
  secure context. Pairing exchanges the token once for an `HttpOnly; SameSite=Strict`
  cookie; the bridge acts as one shared window across paired browsers, caps
  uploads at 16 MiB, and never embeds optional `assets/icons/*.svg` files.
- **Foldable postures.** Built for the Google Pixel 11 Pro Fold and desktop
  browsers: **Cover** (one-hand terminal + thumb deck), **Unfolded** (hinge-aware
  split across viewport segments), **Tabletop** (terminal on the upper half,
  Command Deck with sticky modifiers and symbol pad on the lower half), and
  **Desktop** (USB-C display with full rail). Pass `?posture=cover|unfolded|tabletop|desktop`
  and `?theme=dark|amoled|light` to preview any layout or theme.
- **Home network, then WARP.** Bound to every address (`--listen [::]:7420`), the
  bridge finds its own addresses on the home network and on the Cloudflare WARP
  mesh, and prints a pairing link for each. A paired page carries a single-use
  pass to each other address, so **Settings › Network** moves it between them
  without pairing again: **LAN, then WARP** (the default) leaves the home network
  for WARP when the bridge stops answering there, and **LAN** or **WARP** holds
  to one. A page on WARP cannot ask a home address whether it answers, as the
  browser keeps public pages from private addresses, so it returns to the LAN when
  you choose it. The phone needs WARP enrolled in the same organization, and the
  firewall must let the port in from both.

The sidebar lists that server, then every host it knows of. **Add Remote Host…** in the command palette adds one, typed as `rex hosts add` takes it: `studio ssh://studio`. Right-click a server's name to change or remove it; a host declared in `init.lua` is changed there. A server that cannot be reached is retried, so the window can be opened before the server is up. `ssh://` needs `rex` on the other machine and an `ssh` that connects without prompting.

## Keys

Rexy also uses the [Rex for Mac shortcuts](https://www.superlogical.com/rex/docs/reference/mac-actions) for many shared actions. **Super** (the Windows or Command key) acts as **Cmd**: **Super+T** opens a tab, **Super+1** through **Super+8** select tabs by position, and **Super+9** selects the last tab. **Super+Shift+[ / ]** and **Ctrl+Tab / Ctrl+Shift+Tab** cycle tabs. If the desktop reserves a Super shortcut, use the Linux alternatives below. `rex.bind` in your home server's `init.lua` can override the defaults.

| Keys | Action |
|---|---|
| **Ctrl Shift K** | Find a session, or a tab on any server |
| **Ctrl Shift A** | Go to the next pane that needs you |
| **Ctrl Shift Space** | Peek at the next pane that needs you |
| **Ctrl Shift P** | Command palette |
| **Ctrl Shift B** | Sidebar, or tabs along the top |
| **Ctrl Shift N**, **Ctrl Shift T** | New session, new tab |
| **Ctrl Tab**, **Ctrl Shift Tab** | Next and previous tab |
| **Alt 1** to **Alt 9** | Tab by its number; 9 is the last |
| **Ctrl Shift L** | Back to the tab shown before |
| **Ctrl Shift D**, **Ctrl Alt D** | Split the pane right or down |
| **Ctrl Alt** + arrow | Focus the pane on that side |
| **Ctrl Shift Enter** | Zoom the pane |
| **Ctrl Shift S** | Go to the floating panes, or from one put them away; with none, make one |
| **Ctrl Alt F** | Float the pane, or dock it |
| **Ctrl Shift W** | Close the pane |
| **Ctrl Shift C**, **Ctrl Shift V** | Copy and paste |
| **Ctrl Shift F** | Find in the pane |
| **Ctrl Shift X** | Select with the keyboard |

**Ctrl Shift X** puts a caret in the pane, which moves through its history with Vim's keys: **h j k l**, **w b e** and **W B E**, **0 ^ $**, **gg G**, **H M L**, **Ctrl D U F B**, and the arrows, Home, End and Page Up and Down. **v**, **V** and **Ctrl V** select characters, lines or a block from the caret, and **o** goes to the other end. **y** copies and stops selecting, and **Esc**, **q** or **Ctrl C** stop without copying. Something already selected, by the mouse or as a match found, is where the caret begins. Keys the mode doesn't bind never reach the program, and the window's own keys still work. They are bound in the `select` mode, which `rex.bind` can change too.

With the mouse: drag the line between two panes to resize them, drag a pane's header onto a tab to move it there, drag a floating pane by its header to move it and by an edge or corner to resize it, click beside a server's or a session's name to fold it away, drag the bar at a pane's right edge to scroll through its history, double-click a name to rename it, and right-click anything for its menu. A pane's menu also clears it, and copies all its output. **Shift** overrides a program's mouse capture, and **Super** (Command) with a click opens a link. It opens the path of a file or a folder too, such as `src/main.rs:12`, where the pane's machine has it: with whatever your desktop opens such files with, or with **Shift** held as well, in your `$EDITOR` at that line in a new pane. A file on another host is opened as a copy, kept until you log out and not to be written to.

## Good to know

- **Your tab stays put.** The window shows the tab you chose, not the one another client or the `rex` CLI has the server show.
- **Panes fit the window that shows them.** Showing a tab takes its panes from any other client, which takes them back when it shows the tab.
- **A key bound straight to a Lua function is answered by the pane's own server.** In a session on another server, the function in your home's `init.lua` does not run. Name it with `rex.action` and bind the key to that, and it runs everywhere.
- **Remote control is off by default.** `rex -C <client> do …` works only after you choose **Allow Remote Control** in the palette. With it on, any client of the server can type into a pane or close things.
- **Text is drawn as Ghostty draws it**, on whole pixels, in the `font-family` of your Ghostty configuration or else JetBrains Mono. Emoji and Nerd Font icons come from the fonts on your machine.
- **Programs cannot reach your machine.** They can copy to the clipboard but never read it, `file` links are never opened, a path is opened only when you click it, and pictures are accepted only as pixels sent inline.
- **State** is kept in `rexy/state.json` under `$XDG_STATE_HOME` or `~/.local/state`.
- **Not yet:** moving a pane to another session, which Rex has no call for.

Rexy speaks revisions 13 to 24 of Rex's control API, and refuses a server too old for the first of them.

## Development

Each live pane has its own Ghostty worker thread, so parsing never runs on the UI thread, and the UI draws the newest frame it has. The last sixteen tabs shown on each server stay streamed; any other is restored from a snapshot when shown.

`scripts/dev` runs `cargo` with the local Zig toolchain found for you:

```sh
./scripts/dev test --locked
./scripts/dev clippy --locked --all-targets -- -D warnings
bun test web/tests/*.test.js
./scripts/dev build --locked && python3 tests/smoke.py
```

`tests/smoke.py` starts its own disposable Rex server, Xvfb display and D-Bus session, and drives the real window. It needs `rex`, `Xvfb`, `dbus-run-session`, `xclip` and ImageMagick. `tests/live.rs` changes the server it is pointed at, so it refuses any that was not made for testing.

## Credits

Rex is made by [Superlogical](https://www.superlogical.com/rex). Terminal emulation is [Ghostty](https://ghostty.org)'s, through [libghostty-rs](https://github.com/Uzaaft/libghostty-rs), and the interface is [egui](https://github.com/emilk/egui). Parts of the terminal metadata handling are adapted from [rex-rune](https://github.com/shuv1337/rex-rune). The fonts are Inter and JetBrains Mono.

Rexy is under the [MIT licence](LICENSE). See [THIRD_PARTY.md](THIRD_PARTY.md) for the licences of what it includes, and attribution.
