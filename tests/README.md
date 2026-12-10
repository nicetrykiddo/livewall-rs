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
