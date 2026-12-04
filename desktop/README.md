# kunai desktop

A native client for a kunai server, built on [GPUI](https://www.gpui.rs/)
(Zed's UI framework). It is one more client beside the phone and the browser:
the server stays the source of truth and this window speaks its REST and
WebSocket API.

## Build

GPUI is taken from Zed's repository at a pinned commit (see `Cargo.toml`), with
the crate patches Zed itself applies. The Rust version is pinned in
`rust-toolchain.toml`.

```sh
cd desktop
cargo build
cargo run
```

On Linux, GPUI needs the usual X11/Wayland development libraries. If the link
fails with `unable to find library -lxkbcommon-x11`, the runtime library is
installed but not its development symlink; point `LIBRARY_PATH` at a directory
holding `libxkbcommon-x11.so -> /usr/lib/x86_64-linux-gnu/libxkbcommon-x11.so.0`.

On a Mac, the Command Line Tools (`xcode-select --install`) and Rust
(rustup.rs) are all it takes: the Metal shaders compile at startup, so Xcode
itself is not needed. A binary you build yourself is ad-hoc signed by the
linker and never quarantined, so it runs without a Developer ID. It connects to
the kunai on the same machine (`http://127.0.0.1:8443`) unless given
`--server`.

## Seeing it on a headless machine

```sh
scripts/shot.sh /tmp/app.png 5          # run, wait 5 s, screenshot, stop
```

It starts a virtual display the size of the window and renders with Vulkan on
the NVIDIA GPU. `KUNAI_DESKTOP_DISPLAY` picks the display number when two runs
must not collide.

## Layout

| Path | What |
|---|---|
| `src/model.rs` | The view model: what the screen shows. The contract between the data side and the UI side, with a fixture of the reference screen. |
| `src/api/`, `src/app.rs`, `src/ui/shell/` | Data side: the server client, app state, the window and the sidebar. |
| `src/ui/conversation/`, `src/ui/composer/` | Conversation side: rendering a conversation and the message box. |
| `src/theme.rs`, `src/assets.rs` | Calm design tokens, bundled fonts, Phosphor icons. |

Fonts: Inter, Newsreader and JetBrains Mono (SIL Open Font License, licences in
`assets/fonts`). Icons: Phosphor (MIT, `assets/icons/LICENSE-phosphor.txt`).
