#!/usr/bin/env python3
"""Exercise real GUI input, preview, apply and stop on a disposable X11 display.

Use Xvfb (1280x920 is recommended); NEVER point this at your normal desktop.
Requires the usual x11_smoke.py dependencies, GTK3, and XTest (libXtst).
"""
import argparse
import ctypes as ct
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time

from x11_smoke import ENV, bind, fresh_fixture, pixels_move, rectangle, run, screenshot_root


def target(title, minimum_width=2):
    raw = run("xwininfo", "-root", "-tree").stdout
    for wid, width in re.findall(
        rf'^\s*(0x[0-9a-f]+)\s+"{re.escape(title)}"[^\n]*?\s(\d+)x\d+[-+]',
        raw, re.M,
    ):
        if int(width) >= minimum_width:
            # The X window exists before GTK shows it. Trying to focus that
            # unmapped window with XTest fails with BadMatch on Xvfb.
            window = run("xwininfo", "-id", wid, ok=False)
            if window.returncode == 0 and "Map State: IsViewable" in window.stdout:
                return int(wid, 16)
    return None


def wait(description, predicate, seconds=15):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if result := predicate():
            return result
        time.sleep(0.12)
    raise AssertionError(f"timed out: {description}")


class Keys:
    def __init__(self):
        self.lib = ct.CDLL("libX11.so.6")
        self.test = ct.CDLL("libXtst.so.6")
        ptr, num, integer = ct.c_void_p, ct.c_ulong, ct.c_int
        self.d = bind(self.lib, "XOpenDisplay", [ct.c_char_p], ptr)(None)
        assert self.d, "could not open disposable X11 display"
        self.sym = bind(self.lib, "XStringToKeysym", [ct.c_char_p], num)
        self.key = bind(self.lib, "XKeysymToKeycode", [ptr, num], ct.c_uint)
        self.focus = bind(self.lib, "XSetInputFocus", [ptr, num, integer, num], integer)
        self.fake = bind(self.test, "XTestFakeKeyEvent", [ptr, ct.c_uint, integer, num], integer)
        self.sync = bind(self.lib, "XSync", [ptr, integer], integer)

    def press(self, wid, *keys):
        self.focus(self.d, wid, 1, 0)
        codes = [self.key(self.d, self.sym(key.encode())) for key in keys]
        assert all(codes), keys
        for idx in codes:
            self.fake(self.d, idx, 1, 0)
        for idx in reversed(codes):
            self.fake(self.d, idx, 0, 0)
        self.sync(self.d, 0)


def select_file(keys, main, file):
    keys.press(main, "Alt_L", "c")
    caption = "Choose a wallpaper file"
    picker = wait(caption, lambda: target(caption))
    time.sleep(0.55)  # Wait for the native dialog and focused widgets to map.
    keys.press(picker, "Control_L", "l")
    time.sleep(0.35)
    # Typing a real native pathname through the chooser also verifies spaces.
    symbols = {"/": "slash", "-": "minus", ".": "period", " ": "space"}
    for character in str(file):
        if character == "_":
            keys.press(picker, "Shift_L", "minus")
            continue
        if character.isupper():
            keys.press(picker, "Shift_L", character.lower())
        else:
            keys.press(picker, symbols.get(character, character))
        time.sleep(0.025)
    time.sleep(0.4)
    keys.press(picker, "Return")
    wait("chooser closes after selecting a video", lambda: not target(caption))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--disposable-display", required=True)
    parser.add_argument("--xauthority", type=Path, required=True)
    parser.add_argument("--screenshot", type=Path)
    args = parser.parse_args()
    ENV.update(
        DISPLAY=args.disposable_display, XAUTHORITY=str(args.xauthority.resolve()),
        XDG_SESSION_TYPE="x11", GTK_USE_PORTAL="0", GDK_BACKEND="x11", GSETTINGS_BACKEND="memory",
    )
    ENV.pop("WAYLAND_DISPLAY", None)
    ENV.pop("WAYLAND_SOCKET", None)
    os.environ.update(DISPLAY=ENV["DISPLAY"], XAUTHORITY=ENV["XAUTHORITY"])
    keys = Keys()
    assert not target("LiveWall"), "use a fresh disposable X11 desktop"
    width, height = map(int, re.search(r"dimensions:\s+(\d+)x(\d+)", run("xdpyinfo").stdout).groups())
    assert width >= 1024 and height >= 750, "use Xvfb with 1280x920 or similar"
    # Explicit /tmp ensures a keyboard-safe test path regardless of unusual TMPDIR names.
    with tempfile.TemporaryDirectory(prefix="livewall-gui-test-", dir="/tmp") as tmp:
        work = Path(tmp)
        for name in ("home", "run", "config", "cache", "data"):
            (work/name).mkdir(mode=0o700)
        ENV.update(
            HOME=str(work/"home"), XDG_RUNTIME_DIR=str(work/"run"),
            XDG_CONFIG_HOME=str(work/"config"), XDG_CACHE_HOME=str(work/"cache"),
            XDG_DATA_HOME=str(work/"data"),
        )
        file = work/"Moving wallpaper.mkv"
        fresh_fixture(file)
        with (work/"gui.log").open("w+") as log:
            gui = subprocess.Popen([str(args.binary.resolve(strict=True)), "gui"], env=ENV,
                                   stdout=log, stderr=subprocess.STDOUT)
            try:
                main = wait("GTK main window", lambda: target("LiveWall"))
                select_file(keys, main, file)
                keys.press(main, "Alt_L", "p")
                preview = wait("GUI video preview", lambda: target("Livewall preview"))
                assert not target("livewall", minimum_width=500), "preview changed wallpaper"
                def configured_preview():
                    geometry = rectangle(preview)
                    # mpv initially maps a placeholder and moves/resizes the
                    # window after decoding the 384×216 fixture's first frame.
                    return geometry if geometry[2:] == (384, 216) else None

                x, y, w, h = wait("preview at decoded video geometry", configured_preview)
                assert pixels_move(w, h, x, y, required_changes=2) > 0
                keys.press(main, "Alt_L", "p")
                wait("preview toggles closed", lambda: not target("Livewall preview"))

                keys.press(main, "Alt_L", "a")
                wallpaper = wait("native X11 wallpaper", lambda: target("livewall", minimum_width=500))
                assert rectangle(wallpaper) == (0, 0, width, height)
                # Region outside the GUI; require changes between painted frames.
                changed = pixels_move(200, height, 0, 0, required_changes=2)
                if args.screenshot:
                    screenshot_root(width, height, args.screenshot.resolve())
                keys.press(main, "Alt_L", "s")
                wait("Stop removes the wallpaper surface", lambda: not target("livewall", minimum_width=500))
                assert target("LiveWall") == main
                print(f"PASS GUI picker, moving video preview, Apply ({changed} moving samples), and Stop")
            except Exception:
                log.seek(0)
                print(log.read())
                raise
            finally:
                gui.terminate()
                try:
                    gui.wait(5)
                except subprocess.TimeoutExpired:
                    gui.kill()
                    gui.wait()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
