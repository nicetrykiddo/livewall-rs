# LiveWall

LiveWall is an independent, MIT-licensed wallpaper player for **Linux X11**. The application is written in Rust. It embeds the system **mpv** for video and optionally embeds **WebKitGTK** for local HTML/CSS/JavaScript. It is not affiliated with Wallpaper Engine and does not implement its proprietary scene format. You do not need Wallpaper Engine or a Steam account to play files you already have.

## Install on Arch

With an existing Rust toolchain on PATH:

```sh
sudo pacman -S --needed mpv libx11 libxext xorg-xrandr
cargo build --release --locked
```

To use HTML wallpapers, also install:

```sh
sudo pacman -S --needed gtk3 webkit2gtk-4.1
```

If you want the command on PATH, use `cargo install --path . --locked` from the project directory. WebKitGTK is loaded only when a web wallpaper is requested; video does not require GTK. `cargo build --release --locked --no-default-features` makes a video-only binary. Node, Python and Steam are not runtime dependencies.

## Play a wallpaper

From an X11 desktop session:

```sh
./target/release/livewall play sample/asterline.mp4
./target/release/livewall play sample/orbit.html --trust-web
```

The player stays in the foreground. **Ctrl-C** or **SIGTERM** stops the owned renderer and removes its desktop window. The original desktop wallpaper is not rewritten. Video loops without audio by default; opt into sound with `--audio`. `--fit contain` keeps the full frame. `--software` selects mpv's X11 output if the GPU renderer fails.

| Command | Use |
| --- | --- |
| `livewall play PATH` | Play a video or a supported local item as wallpaper. |
| `livewall preview PATH` | Play a video in an ordinary window without changing the wallpaper. |
| `livewall monitors` | List active XRandR names. |
| `livewall play PATH --monitor DP-1` | Fit the wallpaper to one named active monitor. |
| `livewall inspect PATH` | Validate an input and print its resolved metadata, without playing it. |
| `livewall scan ITEMS_DIRECTORY` | Read manifests directly inside a directory of already-local items. |
| `livewall play PATH --json` | Print readiness metadata after the renderer starts. MPV's IPC socket is private when available. |

The default selection is the complete X11 root area, which can span multiple monitors. `--once` plays video once. Use `--help` for exact flags.

## Local Workshop items and HTML

You can point `play` or `inspect` at a local item directory or its `project.json`. Supported types are `video` and `web`, and their entries must resolve inside the item directory and match the type. For example:

```json
{"type":"video","file":"wallpaper.mp4","title":"My wallpaper"}
```

LiveWall does not download from Workshop, access Steam credentials, circumvent ownership restrictions or bundle paid assets. Use files you own or have permission to use, or obtain an authorized copy from its creator. Scene and application wallpapers are not supported.

HTML uses a private local asset origin for the directory containing the entry point. Local CSS and JavaScript work; remote pages and assets are not supported. The renderer runs with WebKit's sandbox enabled and an ephemeral session. **HTML can run code: only pass `--trust-web` for a wallpaper you trust. This is not a general sandbox for hostile downloads.** The wallpaper window is intentionally click-through, so sites that need mouse or keyboard interaction are out of scope.

## Compatibility and testing

- **X11 only.** Native Wayland and XWayland wallpaper placement, Wallpaper Engine scenes, executables and in-app Workshop browsing are not implemented.
- The desktop mode was tested on an **isolated Xvfb server**, not on a physical Arch session running i3 or Cinnamon. It created a genuine input-transparent desktop window below a normal test window, played changing video frames, preserved focus and click-through, and cleaned up after SIGTERM and Ctrl-C. i3 could not start inside the test environment because it blocked Unix-domain sockets. Cinnamon may put its own desktop window above LiveWall. If that happens, try `--managed` (experimental) or use ordinary `preview`; LiveWall does not make desktop settings changes.
- The build's Rust unit tests exercise local manifests, path confinement, XRandR parsing, mpv argument construction and the web asset boundary.

```sh
cargo test --locked
cargo build --release --locked
```

For an end-to-end test, use only a **disposable authenticated X11 display**. The test changes focus inside that display. Test-only tools: Python 3, Xvfb, xauth, ffmpeg with `x11grab`, xrandr, xprop and xwininfo. Stock WebKitGTK sandbox support is needed for the HTML test.

```sh
xvfb-run -a -s '-screen 0 960x540x24' sh -c 'python3 tests/x11_smoke.py --binary target/release/livewall --display "$DISPLAY" --xauthority "$XAUTHORITY" --sample sample/asterline.mp4'
```

Add `--web sample/orbit.html` inside the command to include the trusted HTML test. See [sample credits and regeneration](sample/README.md).

## Technical references

- [mpv: embedding with an existing X11 window](https://mpv.io/manual/stable/#options-wid) and [private JSON IPC](https://mpv.io/manual/stable/#json-ipc)
- [freedesktop.org: EWMH window types and states](https://specifications.freedesktop.org/wm-spec/latest/ar01s05.html)
- [WebKitGTK API](https://webkitgtk.org/reference/webkit2gtk/stable/)
- [Steam Workshop documentation](https://partner.steamgames.com/doc/features/workshop)
