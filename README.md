# LiveWall

LiveWall is an independent, MIT-licensed Rust wallpaper player for Linux. It plays local video and trusted HTML/CSS/JavaScript. X11 uses an input-transparent desktop window; Wayland uses a background-layer backend when the compositor supports it. You do not need Steam or Wallpaper Engine to play files you already have. Proprietary Wallpaper Engine scenes and application wallpapers are not supported.

## Open LiveWall from your app menu

**One-time setup:** Build from the project directory with Rust/Cargo 1.79 or newer and a working linker. The app needs **GTK 3**. For local video (including X11 wallpaper mode), install the packages for your distribution:

| Distribution | Install |
| --- | --- |
| Arch Linux | `sudo pacman -S --needed gtk3 mpv libx11 libxext xorg-xrandr` |
| Debian 13 (Trixie) | `sudo apt install libgtk-3-0t64 mpv libx11-6 libxext6 x11-xserver-utils` |
| Fedora 44 | `sudo dnf install gtk3 mpv libX11 libXext xrandr` |

Then run this **without sudo**:

```sh
cargo build --release --locked && ./scripts/install-app.sh
```

From then on, open **LiveWall** in your applications menu. No terminal is needed after setup. If you already have the executable on your PATH, `livewall gui` opens the same app.

The installer copies the built app, the sample video, an icon and a launcher into your user data directory; it doesn’t add autostart or change desktop settings. If it doesn’t appear right away, reopen your app menu. To upgrade, build and run the same install command again. To remove the app-menu installation, run `./scripts/install-app.sh --uninstall`. This leaves your library and personal media in place.

## Build your wallpaper library

**Switch wallpapers:** Select an item in **Library**, then choose **Apply wallpaper**. For a shortcut, double-click a library row or press **Enter** while the selected row has focus. Preview is optional.

A single click only selects the item shown in the details pane. A dot in the library and the wallpaper status show what LiveWall is already running, even when you’ve selected something else.

1. Try the bundled **Asterline** video, or use **Choose files…** to pick one or more local wallpapers. **Add folder…** can open a supported `project.json` project or import supported files and project folders immediately inside the selected folder. It does not scan recursively.
2. Use **Find a wallpaper** to filter the library, then select an item. **Preview** opens a separate playback window without changing your desktop or stopping the active wallpaper. Use **Close preview** when you’re done. Preview can still work when your desktop does not support wallpaper placement.
3. Open **Playback settings** to customize that item. **Save settings** keeps its choices. Changes apply the next time you preview or apply the item, not to playback already running. **Reset defaults** restores and saves the selected item’s original settings.
4. Use **Stop wallpaper** to stop the applied wallpaper without touching your desktop’s saved background. Keep LiveWall open or minimized while your wallpaper runs.

The library keeps references to local files, not copies. If you move a source file, add it from its new location. **Remove from library** removes the entry and its saved settings without deleting the original. The library, last selection and saved choices are kept per user in `${XDG_CONFIG_HOME:-$HOME/.config}/livewall/library.json`. LiveWall does not automatically apply the last wallpaper on launch.

Supported inputs are MP4, M4V, MOV, WebM, MKV, AVI, OGV and GIF (decoded by system mpv), local HTML/HTM entry points, or matching `project.json` projects of type `video` or `web`. For HTML, install [WebKitGTK 4.1](#install-the-runtime-tools) and confirm that you trust the source each time you preview or apply it. The shortcuts don’t skip this prompt. Remote pages, proprietary scene files and applications are not supported.

### Playback settings

Settings belong to the selected library item. Videos start with **Fill screen**, muted sound, normal speed and looping. Use **Fit whole video** to keep the full frame visible instead of cropping it.

| Setting | Where it applies |
| --- | --- |
| **Framing**, **Play with sound**, **Volume %** (0–100%), **Speed %** (25–400%) and **Loop video** | Video preview and wallpaper on a supported video backend. Volume applies when sound is enabled. These are not HTML controls. |
| **Use software video output** | X11 video playback and Wayland video preview. Not native Wayland wallpaper playback. |
| **Screen** | X11 wallpaper playback when LiveWall finds an output, and Wayland video wallpaper with named outputs. It does not move the preview window. Experimental Wayland HTML uses the compositor’s chosen output. |

## Check your desktop first

```sh
cargo build --release --locked
./target/release/livewall doctor --json
```

LiveWall checks the active session and protocols instead of assuming support from a distribution, desktop or window-manager name. An Xwayland `DISPLAY` is not evidence that the desktop is X11. LiveWall does not install extensions, change DE settings, or claim to cover another desktop's background layer.

| Session | Video wallpaper | Trusted HTML wallpaper |
| --- | --- | --- |
| **X11** | Built-in desktop host with system mpv. Tested for painting, click-through, focus and cleanup on isolated Xvfb. | WebKitGTK in the same host, tested with the bundled local CSS/JS animation on isolated X11. |
| **Wayland advertising `zwlr_layer_shell_v1`** | System `mpvpaper` adapter. Requires `wl_compositor` v4 or newer and at least one output, with every `wl_output` at v4 or newer. Sway, Hyprland, Wayfire, labwc and other compositors are candidates, not a per-version compatibility promise. | Experimental GTK3 layer-shell backend. Compositor-chosen output only. Requires explicit opt-in. |
| **Wayland without layer-shell** | No generic native live wallpaper. Ordinary video `preview` remains available with native Wayland mpv. | No generic native backend. |

On **GNOME Wayland**, generic layer-shell wallpaper is typically unavailable. A GNOME Shell integration would be separate. **Plasma Wayland** can advertise layer-shell but Plasma's own wallpaper may cover a generic background surface; a native Plasma wallpaper plugin is the right follow-up when it does. **Cinnamon Wayland** support depends on the Muffin version and its actual registry; desktop stacking is unverified. **Xfce on Wayland** follows the active compositor's behavior. This table is not a claim that every session of those desktops was tested.

## Install the runtime tools

Use Rust 1.79 or newer and Cargo to build. Then install the tools for your chosen backend using your distribution's packages. LiveWall is not tied to an Arch-only library or package manager.

On **Arch**, for X11 video:

```sh
sudo pacman -S --needed mpv libx11 libxext xorg-xrandr
```

For trusted HTML:

```sh
sudo pacman -S --needed gtk3 webkit2gtk-4.1
```

For **Wayland video wallpaper**, install [mpvpaper](https://github.com/GhostNaN/mpvpaper) separately and make its executable available on PATH. It is a separate GPL-3.0 project and is not bundled. Native Wayland video preview needs mpv, not mpvpaper. For **experimental Wayland HTML**, also install the system [GTK3 Layer Shell](https://github.com/wmww/gtk-layer-shell) library (`libgtk-layer-shell.so.0`, Arch package `gtk-layer-shell`). The release binary does not link GTK/WebKit at build time. The `--no-default-features` Cargo build omits HTML support.

With the dependencies installed, `cargo install --path . --locked` puts the command on PATH. Node, Python and Steam are not runtime dependencies.

## Play a wallpaper

```sh
livewall play sample/asterline.mp4
livewall preview sample/orbit.html --trust-web
livewall play sample/orbit.html --trust-web
# Explicitly opt in to experimental native Wayland HTML:
livewall play sample/orbit.html --backend wayland --trust-web --experimental-web-layer
```

- `livewall monitors` lists active XRandR outputs on X11 or compositor-reported Wayland outputs. `livewall play PATH --monitor DP-1` picks a named video output; omit it to cover the X11 root area or use mpvpaper's all-outputs mode.
- `livewall preview PATH` opens an ordinary window and does not change the desktop. It supports video and local HTML with `--trust-web` when WebKitGTK is available. Use it if your desktop cannot place a LiveWall wallpaper.
- Video loops without audio by default. Use `--audio`, `--volume 0..100`, `--speed-percent 25..400`, `--once` or `--fit contain` to change playback. `--software` selects software output for X11 or a Wayland preview, not mpvpaper wallpaper. `--managed` is experimental and X11-only.
- The command stays in the foreground. **Ctrl-C** or **SIGTERM** stops the renderer LiveWall started. No global kill commands; the desktop's own wallpaper settings are not rewritten.
- `--json` reports the backend, renderer PID and readiness. On Wayland, an owned mpvpaper process can be reported as `running` without a frame-presented claim. A playback signal is also not proof that a desktop component hasn't covered the surface.
- `--backend auto|x11|wayland` is explicit. `--display` is for X11; native Wayland uses its session socket. LiveWall will not route a Wayland desktop to Xwayland. A separately reconnectable Wayland socket must be available when launching a separate renderer.

## Local Workshop items and HTML

`livewall inspect PATH` validates media without executing it. `livewall scan ITEMS_DIRECTORY` reads already-local item manifests. Pass a local item directory or its `project.json` to `play`. Supported types are `video` and `web`, and the entry must stay inside the item and match its type.

```json
{"type":"video","file":"wallpaper.mp4","title":"My wallpaper"}
```

LiveWall does not download Workshop items, access Steam credentials, bypass ownership restrictions or ship paid assets. Use files you own or have permission to use.

HTML can run JavaScript. **Pass `--trust-web` only for a project you trust.** The WebKit renderer uses an ephemeral session, enables its sandbox and serves local assets from the directory containing the entry point. Remote pages/assets are not supported. This is not a general sandbox for hostile downloads. Wallpaper windows are click-through, not interactive browser tabs.

## Verification

```sh
cargo test --locked
cargo build --release --locked
```

The Rust tests cover session routing (including no XWayland fallback), a synthetic Wayland wire protocol registry with and without layer-shell, native output events, older core protocol rejection for mpvpaper, safe helper arguments/config, local manifest confinement and WebKit's local asset boundary. These are not framed video or compositor compatibility tests.

The [X11 smoke tests](tests/README.md) run on a **disposable authenticated X server**, play real media, check input transparency and window stacking, and exercise process cleanup. No physical GPU or i3/Cinnamon desktop was verified in the test environment. For Wayland, a protocol fixture exercised the GTK background surface and its empty input region; full WebKit canvas painting under a Wayland compositor and real mpvpaper video frames were not verified in the restricted environment. Use `doctor` before testing on your own compositor.

- [Wayland layer-shell protocol](https://wayland.app/protocols/wlr-layer-shell-unstable)
- [mpv embedding, configuration and IPC](https://mpv.io/manual/stable/)
- [mpvpaper's upstream usage](https://github.com/GhostNaN/mpvpaper)
- [Plasma native wallpaper plugins](https://develop.kde.org/docs/plasma/wallpapers/)
- [WebKitGTK API](https://webkitgtk.org/reference/webkit2gtk/stable/)
- [Sample credits and regeneration](sample/README.md)
