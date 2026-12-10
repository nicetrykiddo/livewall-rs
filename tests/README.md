# LiveWall tests

Run the Rust unit tests with `cargo test --locked`. To exercise the
release binary with real rendering, use a disposable X11 server, not your
regular desktop. The smoke script creates its own moving test video and
does not contact Steam or use its credentials.

Test-only tools: Python 3, mpv, ffmpeg with x11grab, Xvfb, xauth, xrandr,
xwininfo and xprop.

```sh
cargo build --release --locked
xvfb-run -a -s '-screen 0 960x540x24' sh -c '
  python3 tests/x11_smoke.py --binary target/release/livewall     --display "$DISPLAY" --xauthority "$XAUTHORITY"     --sample sample/asterline.mp4
'
```

For a default build with a working WebKitGTK installation and sandbox,
add `--web sample/orbit.html` to the smoke invocation. The test uses the
bundled trusted local sample and checks that the native X11 pixels change.
`--only-web --web sample/orbit.html` runs just that portion.

The video test verifies real moving pixels, playback looping, desktop
window type, stacking below a foreground test window, retained keyboard
focus, empty pointer input shape, and cleanup after signals or renderer
failure. Xvfb exercises these X11 behaviors, but does not represent a
hardware GPU, a particular window manager, or Wayland.

## Desktop app on X11

The desktop workflow additionally needs GTK3, libXtst and `xdpyinfo`.
The GUI test sends real keyboard events, so run it only on an isolated
virtual desktop. It checks native file selection (including a filename
with spaces), moving video preview, desktop Apply with moving pixels,
and Stop removing the wallpaper without closing the app.

```sh
cargo build --release --locked
xvfb-run -a -s '-screen 0 1280x920x24' sh -c '
  PYTHONDONTWRITEBYTECODE=1 python3 tests/gui_smoke.py \
    --binary target/release/livewall --disposable-display "$DISPLAY" \
    --xauthority "$XAUTHORITY"
'
```

The `--web sample/orbit.html` check in `x11_smoke.py` also tests that
untrusted WebKit requests are refused and that a normal preview window
renders moving content without turning into a wallpaper.
