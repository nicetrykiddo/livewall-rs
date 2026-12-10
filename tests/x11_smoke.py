#!/usr/bin/env python3
"""Run real LiveWall rendering on a DISPOSABLE X11 display.

Requires Python 3 (test only), the built Rust binary, ffmpeg with x11grab,
mpv, xrandr, xprop, xwininfo and system Xlib/Xext. Xvfb is fine. No Steam
login, downloads, compositor or physical display are needed. This script
must never be pointed at a real desktop: it briefly manipulates test focus.
"""
import argparse
import ctypes as ct
import json
import os
from pathlib import Path
import re
import select
import shutil
import signal
import subprocess
import tempfile
import time
from contextlib import contextmanager

ENV = dict(os.environ, LC_ALL="C")


def run(*args, ok=True, binary=False, timeout=18):
    p = subprocess.run(args, env=ENV, capture_output=True, text=not binary, timeout=timeout)
    if ok:
        assert p.returncode == 0, (args, p.returncode, p.stderr)
    return p


def rectangle(window):
    raw = run("xwininfo", "-id", hex(window)).stdout
    keys = ("Absolute upper-left X", "Absolute upper-left Y", "Width", "Height")
    return tuple(int(re.search(rf"^\s*{key}:\s*(-?\d+)", raw, re.M)[1]) for key in keys)


def mapped(window):
    return run("xwininfo", "-id", hex(window), ok=False).returncode == 0


def fresh_fixture(path):
    # Original synthetic video; no commercial wallpaper or Steam data.
    run("ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi",
        "-i", "testsrc2=size=384x216:rate=15", "-t", "1.6", "-c:v", "ffv1", str(path))


def capture(w, h, x=0, y=0):
    return run("ffmpeg", "-hide_banner", "-loglevel", "error", "-f", "x11grab",
        "-draw_mouse", "0", "-video_size", f"{w}x{h}", "-i", f"{ENV['DISPLAY']}.0+{x},{y}",
        "-frames:v", "1", "-threads", "1", "-pix_fmt", "rgb24", "-f", "rawvideo", "-",
        binary=True).stdout


def pixels_move(w, h, x=0, y=0, required_changes=1):
    # READY means a local source loaded and a window exists. On a cold
    # WebKit start, X11 can still show a black stale compositor frame.
    # Count only transitions between two independently painted frames.
    end = time.monotonic() + 8
    previous = None
    changes = []
    step = 9
    minimum = max(25, w * h // 2000)
    distinct = 0
    while time.monotonic() < end:
        frame = capture(w, h, x, y)
        assert len(frame) == w * h * 3, f"incomplete frame: {len(frame)}"
        sample = frame[::step]
        distinct = len(set(sample))
        if distinct > 8:
            if previous is not None:
                changed = sum(abs(a - b) > 18 for a, b in zip(previous, sample))
                if changed > minimum:
                    changes.append(changed)
                    if len(changes) == required_changes:
                        return min(changes)
            previous = sample
        time.sleep(0.32)
    raise AssertionError(("did not observe enough moving painted frames", w, h, distinct, changes))


def screenshot_root(w,h,destination):
    run("ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-f", "x11grab",
        "-draw_mouse", "0", "-video_size", f"{w}x{h}", "-i", f"{ENV['DISPLAY']}.0+0,0",
        "-frames:v", "1", "-threads", "1", str(destination))


def bind(lib, name, args, result):
    f = getattr(lib, name)
    f.argtypes = args
    f.restype = result
    return f


class InputProbe:
    def __init__(self):
        x = ct.CDLL("libX11.so.6")
        s = ct.CDLL("libXext.so.6")
        D, W, I, P = ct.c_void_p, ct.c_ulong, ct.c_int, ct.POINTER
        self.x = x
        self.open = bind(x, "XOpenDisplay", [ct.c_char_p], D)
        self.d = self.open(ENV['DISPLAY'].encode())
        assert self.d, "cannot connect to the disposable X server"
        self.root = bind(x, "XDefaultRootWindow", [D], W)(self.d)
        self.close = bind(x, "XCloseDisplay", [D], I)
        self.focus = bind(x, "XGetInputFocus", [D, P(W), P(I)], I)
        self.set_focus = bind(x, "XSetInputFocus", [D, W, I, W], I)
        self.create = bind(x, "XCreateSimpleWindow", [D, W, I, I, ct.c_uint, ct.c_uint, ct.c_uint, W, W], W)
        self.map = bind(x, "XMapRaised", [D, W], I)
        self.sync = bind(x, "XSync", [D, I], I)
        self.free = bind(x, "XFree", [D], I)
        self.warp = bind(x, "XWarpPointer", [D, W, W, I, I, ct.c_uint, ct.c_uint, I, I], I)
        self.find = bind(x, "XQueryPointer", [D, W, P(W), P(W), P(I), P(I), P(I), P(I), P(ct.c_uint)], I)
        self.shape = bind(s, "XShapeGetRectangles", [D, W, I, P(I), P(I)], D)
        self.tree = bind(x, "XQueryTree", [D, W, P(W), P(W), P(P(W)), P(ct.c_uint)], I)

    def foreground(self):
        w = self.create(self.d, self.root, 12, 12, 112, 78, 0, 0, 0xCA4B26)
        self.map(self.d, w)
        self.set_focus(self.d, w, 2, 0)
        self.sync(self.d, 0)
        return w

    def stacking(self):
        root, parent, n = ct.c_ulong(), ct.c_ulong(), ct.c_uint()
        values = ct.POINTER(ct.c_ulong)()
        assert self.tree(self.d, self.root, ct.byref(root), ct.byref(parent), ct.byref(values), ct.byref(n))
        children = list(values[:n.value])
        if values: self.free(values)
        return children

    def verifies(self, wallpaper, foreground, width, height):
        count, order = ct.c_int(), ct.c_int()
        values = self.shape(self.d, wallpaper, 2, ct.byref(count), ct.byref(order))   # ShapeInput
        if values: self.free(values)
        assert count.value == 0, f"wallpaper intercepts input: {count.value} input rectangles"
        focus, revert = ct.c_ulong(), ct.c_int()
        self.focus(self.d, ct.byref(focus), ct.byref(revert))
        assert focus.value == foreground, ("wallpaper stole keyboard focus", focus.value, foreground)
        stacking = self.stacking()
        assert stacking.index(wallpaper) < stacking.index(foreground), "wallpaper is above a regular window"
        x, y = width * 3 // 4, height * 3 // 4
        self.warp(self.d, 0, self.root, 0, 0, 0, 0, x, y)
        self.sync(self.d, 0)
        root = ct.c_ulong()
        child = ct.c_ulong()
        fields = [ct.c_int() for _ in range(4)]
        mask = ct.c_uint()
        assert self.find(self.d, self.root, ct.byref(root), ct.byref(child),
                         *(ct.byref(v) for v in fields), ct.byref(mask))
        assert child.value != wallpaper, ("pointer hit wallpaper", child.value, wallpaper)


def ready(process, log):
    if not select.select([process.stdout], [], [], 15)[0]:
        raise AssertionError(f"timed out on ready, status={process.poll()}\n{log.read_text()}")
    line = process.stdout.readline()
    assert line.strip(), ("no ready output", process.poll(), log.read_text())
    return json.loads(line)


@contextmanager
def player(binary, mode, fixture, work, tag, *flags):
    log = work / f"{tag}.log"
    with log.open("w+") as stderr:
        p = subprocess.Popen([str(binary), mode, str(fixture), "--json", *flags],
                             env=ENV, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                             stderr=stderr, text=True)
        try:
            yield p, ready(p, log)
        finally:
            if p.poll() is None:
                p.terminate()
                try: p.wait(4)
                except subprocess.TimeoutExpired:
                    p.kill()
                    p.wait(4)
            if p.stdout is not None:
                p.stdout.close()


def runtime_gone(p, info):
    if info.get("window"):
        assert not mapped(info["window"]), f"X11 wallpaper window leaked: {info['window']}"
    renderer = info.get("player_pid") or info.get("renderer_pid")
    if renderer and renderer != p.pid:
        assert not Path(f"/proc/{renderer}").exists(), ("renderer child leaked", renderer)
    if info.get("ipc"):
        assert not Path(info["ipc"]).exists(), ("private IPC path leaked", info["ipc"])
    assert not list(Path("/tmp").glob(f"livewall-{p.pid}-*")), "private runtime directory leaked"


def confirm_cleanup(p, info, sig=signal.SIGTERM):
    if p.poll() is None:
        p.send_signal(sig)
    assert p.wait(5) == 0, ("app returned failure on stop", p.returncode)
    runtime_gone(p, info)


def cli_suite(binary, work, fixture):
    assert "livewall" in run(str(binary), "--help").stdout.lower()
    version = run(str(binary), "--version").stdout.strip()
    assert version.startswith("livewall "), version
    assert json.loads(run(str(binary), "inspect", str(fixture)).stdout)["type"] == "video"
    root = work / "items"
    valid = root / "local sample"
    invalid = root / "malformed"
    valid.mkdir(parents=True)
    invalid.mkdir()
    local = valid / "test video.mkv"
    shutil.copyfile(fixture, local)
    (valid / "project.json").write_text(json.dumps(dict(type="video", file=local.name,
                                                        title="Local QA Fixture")))
    (invalid / "project.json").write_text("not JSON")
    items = {i["item"]: i for i in json.loads(run(str(binary), "scan", str(root)).stdout)}
    assert items["local sample"]["playable"] is True and items["malformed"]["playable"] is False, items
    assert json.loads(run(str(binary), "inspect", str(valid)).stdout)["title"] == "Local QA Fixture"
    error = run(str(binary), "inspect", "https://example.invalid/invalid.mp4", ok=False)
    assert error.returncode and "local" in error.stderr.lower(), error.stderr
    monitors = run(str(binary), "monitors", "--display", ENV["DISPLAY"]).stdout
    denied = subprocess.run([str(binary), "play", str(fixture)], capture_output=True, text=True,
                            env=dict(ENV, XDG_SESSION_TYPE="wayland"), timeout=5)
    assert denied.returncode and "wayland" in denied.stderr.lower(), denied.stderr
    print("PASS CLI local inspect, scan, invalid manifest, URL rejection, and monitors:", monitors.strip(), flush=True)
    return version


def video_suite(binary, work, fixture, sample, monitor, screenshot):
    probe = InputProbe()
    try:
        front = probe.foreground()
        w, h = rectangle(probe.root)[2:]
        for index, clip in enumerate([fixture, fixture, sample] if sample else [fixture,fixture]):
            tag = f"video-{index+1}"
            with player(binary, "play", clip, work, tag, "--software", "--monitor", monitor) as (p, info):
                assert info["state"] == "playing" and info["file"] == str(clip.resolve()), info
                assert info["readiness"] in ("mpv-ipc", "mpv-playback-and-x11-child"), info
                win = info["window"]
                rect = rectangle(win)
                assert rect == (0,0,w,h), (rect,w,h,info)
                props = run("xprop", "-id", hex(win), "_NET_WM_WINDOW_TYPE", "_NET_WM_STATE", "WM_HINTS").stdout
                assert "_NET_WM_WINDOW_TYPE_DESKTOP" in props and "_NET_WM_STATE_BELOW" in props, props
                probe.verifies(win,front,w,h)
                if index == 1:
                    # Explicitly acquire both frames after the 1.6-second
                    # source has ended once; default looping must really run.
                    time.sleep(1.95)
                    assert p.poll() is None, "video did not loop past the end"
                changed = pixels_move(w-150,h-110,145,105)
                if screenshot and index==0:
                    screenshot_root(w,h,screenshot)
                confirm_cleanup(p,info,signal.SIGINT if index==1 else signal.SIGTERM)
                print(f"PASS {tag} live mpv pixels ({changed} changed samples), geometry {rect}, "
                      f"focus, stacking, empty input shape, cleanup, {info['readiness']}", flush=True)
        with player(binary, "preview", fixture, work, "preview", "--software", "--once") as (p,info):
            assert info["preview"] is True and info["window"] is None, info
            assert p.wait(6) == 0, ("once preview did not stop cleanly",p.returncode)
            runtime_gone(p, info)
            print("PASS one-shot preview reaches normal EOF and cleans up",flush=True)
        with player(binary, "play", fixture, work, "renderer-failure", "--software") as (p,info):
            child=info["player_pid"]
            assert child>1 and child!=p.pid
            os.kill(child,signal.SIGKILL)  # only this test's own mpv child
            assert p.wait(6)!=0, "an abruptly killed renderer was reported as success"
            runtime_gone(p,info)
            print("PASS forced renderer failure reports error and releases wallpaper/resources",flush=True)
    finally:
        probe.close(probe.d)


def web_suite(binary, work, entry, screenshot):
    w,h=rectangle(int(run("xwininfo", "-root").stdout.split("Window id: ",1)[1].split()[0],16))[2:]
    for mode in ("preview", "play"):
        denied = run(str(binary), mode, str(entry), ok=False)
        assert denied.returncode and "--trust-web" in denied.stderr, denied.stderr
    with player(binary, "preview", entry, work, "web-preview", "--trust-web") as (p, info):
        assert info["preview"] and info["backend"] == "webkitgtk-preview" and info["window"] is None, info
        tree = run("xwininfo", "-root", "-tree").stdout
        win = int(re.search(r'(0x[0-9a-fA-F]+) "LiveWall web preview"', tree)[1], 16)
        props = run("xprop", "-id", hex(win), "_NET_WM_WINDOW_TYPE").stdout
        assert "_NET_WM_WINDOW_TYPE_NORMAL" in props, props
        x, y, width, height = rectangle(win)
        changed = pixels_move(width, height, x, y, required_changes=2)
        print(f"PASS normal web preview window: {changed} moving samples; untrusted previews rejected.", flush=True)
    with player(binary, "play", entry, work, "web", "--trust-web") as (p,info):
        assert info["state"] == "playing" and info["backend"] == "webkitgtk", info
        assert info.get("window"), info
        win=info["window"]
        assert rectangle(win)==(0,0,w,h)
        changed=pixels_move(w,h,required_changes=2)
        if screenshot:
            screenshot_root(w,h,screenshot)
        confirm_cleanup(p,info)
        print(f"PASS live WebKit root pixels ({changed} changed samples), matching geometry, and cleanup",flush=True)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--binary", type=Path, required=True)
    ap.add_argument("--display", required=True, help="already-running disposable X server only")
    ap.add_argument("--xauthority", type=Path, required=True, help="cookie for the disposable X server only")
    ap.add_argument("--monitor", default="screen", help="virtual XRandR monitor name")
    ap.add_argument("--sample", type=Path, help="optional original bundled video to test")
    ap.add_argument("--web", type=Path, help="optional local animated HTML entry to test the native web renderer")
    ap.add_argument("--only-web", action="store_true")
    ap.add_argument("--screenshot", type=Path, help="save the actual video playback on the test desktop")
    ap.add_argument("--web-screenshot", type=Path, help="save actual web playback on the test desktop")
    args = ap.parse_args()
    if args.only_web and not args.web:
        ap.error("--only-web requires --web")
    ENV.update(DISPLAY=args.display,XAUTHORITY=str(args.xauthority.resolve()),XDG_SESSION_TYPE="x11")
    ENV.pop("WAYLAND_DISPLAY",None)
    # Xlib is loaded into this process too; it must see the same auth file.
    os.environ.update(DISPLAY=ENV["DISPLAY"],XAUTHORITY=ENV["XAUTHORITY"])
    binary=args.binary.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="livewall-smoke-") as d:
        work=Path(d)
        for path in ("home","run","config","cache"):
            (work/path).mkdir(mode=0o700)
        ENV.update(HOME=str(work/"home"),XDG_RUNTIME_DIR=str(work/"run"),
                   XDG_CONFIG_HOME=str(work/"config"),XDG_CACHE_HOME=str(work/"cache"))
        if not args.only_web:
            fixture=work/"known motion.mkv"
            fresh_fixture(fixture)
            print(cli_suite(binary,work,fixture),flush=True)
            video_suite(binary,work,fixture,args.sample.resolve() if args.sample else None,
                        args.monitor,args.screenshot)
        if args.web:
            web_suite(binary,work,args.web.resolve(),args.web_screenshot)
    return 0


if __name__=="__main__":
    raise SystemExit(main())
