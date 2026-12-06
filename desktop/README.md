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

## Updates

A release build updates itself (`src/update/`). It asks its own channel a few
seconds after it opens, whenever its window comes to the front (at most once a
minute) and every fifteen minutes; a newer build is downloaded, checked, and
put in place of the running copy, and the sidebar offers **Restart** to finish.
Settings > This app > About shows the version, the channel, when it last
checked, **Check now**, and a switch for automatic updates.

- **Channels.** A build is stamped at build time with `KUNAI_DESKTOP_VERSION`
  and `KUNAI_DESKTOP_CHANNEL` (`build.rs`, set by
  `scripts/desktop-version.sh`): the `nightly` branch builds `nightly-<commit>`
  for the moving `nightly` pre-release, a `v*` tag builds that tag for its own
  release. A build without the stamp (anything you build yourself), a copy run
  from a `target/` folder, or one started with `KUNAI_NO_SELF_UPDATE=1` never
  replaces itself. `kunai-desktop --self-update` runs one update from a
  terminal; `--version` prints the stamp.
- **No API.** GitHub's API allows sixty unauthenticated requests an hour, so
  the check never calls it: stable reads its newest tag from the redirect
  `/releases/latest` answers with, and both channels read
  `kunai-desktop-checksums.txt` from the release's download URL. That file
  names each asset's sha256 and, per asset, the build it holds (the platforms
  are published at different times, so one id per release would make one
  platform's publish look like an update to the others).
- **Assets.** `kunai-desktop-macos-arm64.zip` (the stapled app, zipped with
  `ditto`), `kunai-desktop-windows-x64.zip`, `kunai-desktop-linux-x64.tar.gz`,
  plus `kunai-desktop-checksums.txt`.
- **Checks.** The sha256 must match, and on a Mac the new app's signature must
  hold (`codesign --verify --deep --strict`) and carry the same Team ID as the
  running app, read from the running app. A download that fails is deleted and
  the update refused with the reason.
- **The swap.** The new copy is written whole next to the old one, then
  renamed into place, so a failure leaves the old app where it was. Mac: the
  bundle is swapped (`kunai.app` aside, the new one in, the old one deleted).
  Windows: the running `.exe` is renamed to `.exe.old` and deleted at the next
  start. Linux: the new file is renamed over the running one. After a Mac
  update the bundled server is restarted onto the new build the first time no
  session is mid-turn.

**Publishing.** CI publishes every platform: `.github/workflows/desktop.yml`
builds Windows and Linux, and the Mac app signed and notarized with the
secrets in the `mac-release` environment, on every push to `nightly` and every
`v*` tag. By hand, on the Mac, from `desktop/` with the branch or tag to
release checked out:

```sh
KUNAI_SIGN_IDENTITY="Developer ID Application: <name> (<team>)" \
KUNAI_NOTARY_PROFILE=<notarytool profile> \
scripts/mac-publish.sh
```

It builds, signs, notarizes and staples through `scripts/mac-bundle.sh`, zips
the app, and uploads it with its line merged into the release's checksums
(`scripts/release-upload.sh`, the same script CI uses), keeping the other
platforms' lines. CI runs the same script with `--package-only`.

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
