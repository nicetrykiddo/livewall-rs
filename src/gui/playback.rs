//! A GUI owns precisely the backend children it starts. Never inspect unrelated
//! processes, change desktop settings, or shell-expand a user-selected path.
use crate::{library::Preferences, media::Kind, runtime::ChildOwner};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Read},
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};
#[derive(Clone)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub kind: Kind,
}
#[derive(Copy, Clone)]
pub enum State {
    Starting,
    Playing,
    Running,
}
pub enum Event {
    Ready,
    Finished(Result<(), String>),
}
pub struct Playback {
    child: ChildOwner,
    notice: Receiver<State>,
    error: Receiver<String>,
    pub state: State,
    pub item: Item,
    pub software: bool,
    pub preferences: Preferences,
}
/// Preview is a normal window, not an assigned monitor. Native Wayland
/// wallpaper likewise has no software switch, and experimental HTML does
/// not offer per-output targeting. Other saved settings remain intact.
fn playback_arguments(
    item: &Item,
    preview: bool,
    wayland: bool,
    prefer_software: bool,
    preferences: &Preferences,
) -> (Vec<std::ffi::OsString>, bool) {
    let use_software = item.kind == Kind::Video
        && (!wayland || preview)
        && (prefer_software || preferences.software);
    let mut args = [if preview { "preview" } else { "play" }, "--json"]
        .into_iter()
        .map(std::ffi::OsString::from)
        .collect::<Vec<_>>();
    if item.kind == Kind::Web {
        // GUI supplies this only after its separate, in-memory consent gate.
        args.push("--trust-web".into());
        if wayland && !preview {
            args.push("--experimental-web-layer".into());
        }
    } else {
        if use_software {
            args.push("--software".into());
        }
        if preferences.audio {
            args.extend([
                "--audio".into(),
                "--volume".into(),
                preferences.volume.to_string().into(),
            ]);
        }
        if preferences.speed != 100 {
            args.extend([
                "--speed-percent".into(),
                preferences.speed.to_string().into(),
            ]);
        }
        if preferences.fit == crate::library::Fit::Contain {
            args.extend(["--fit".into(), "contain".into()]);
        }
        if !preferences.loop_video {
            args.push("--once".into());
        }
    }
    if !preview && (item.kind == Kind::Video || !wayland) {
        if let Some(monitor) = &preferences.monitor {
            args.extend(["--monitor".into(), monitor.into()]);
        }
    }
    args.extend(["--".into(), item.path.as_os_str().to_owned()]);
    (args, use_software)
}
impl Playback {
    pub fn start(
        item: &Item,
        preview: bool,
        wayland: bool,
        software: bool,
        preferences: &Preferences,
    ) -> Result<Self, String> {
        preferences.validate()?;
        let (args, software) = playback_arguments(item, preview, wayland, software, preferences);
        let mut cmd = Command::new("/proc/self/exe");
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = ChildOwner::launch(cmd)?;
        let out = child
            .0
            .stdout
            .take()
            .ok_or("Could not read the player’s status.")?;
        let err = child
            .0
            .stderr
            .take()
            .ok_or("Could not read the player’s messages.")?;
        let (sx, notice) = mpsc::channel();
        thread::spawn(move || {
            // Only the LiveWall parent writes JSON to stdout; its renderer is private.
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    let state = match v["state"].as_str() {
                        Some("playing") => State::Playing,
                        Some("running") => State::Running,
                        _ => continue,
                    };
                    let _ = sx.send(state);
                    break;
                }
            }
        });
        let (tx, error) = mpsc::channel();
        thread::spawn(move || {
            let mut tail = Vec::<u8>::new();
            let mut reader = err;
            let mut buf = [0; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                tail.extend_from_slice(&buf[..n]);
                if tail.len() > 8192 {
                    tail.drain(..tail.len() - 8192);
                }
            }
            let s = String::from_utf8_lossy(&tail);
            let _ = tx.send(s.into_owned());
        });
        Ok(Self {
            child,
            notice,
            error,
            state: State::Starting,
            item: item.clone(),
            software,
            preferences: preferences.clone(),
        })
    }
    pub fn poll(&mut self) -> Option<Event> {
        match self.child.0.try_wait() {
            Ok(Some(status)) => {
                let err = self
                    .error
                    .recv_timeout(Duration::from_millis(80))
                    .unwrap_or_default();
                return Some(Event::Finished(if status.success() {
                    Ok(())
                } else {
                    Err(friendly(&err))
                }));
            }
            Err(e) => return Some(Event::Finished(Err(e.to_string()))),
            Ok(None) => {}
        }
        if matches!(self.state, State::Starting) {
            if let Ok(state) = self.notice.try_recv() {
                self.state = state;
                return Some(Event::Ready);
            }
        }
        None
    }
}
pub fn friendly(raw: &str) -> String {
    let s = raw.to_lowercase();
    if s.contains("mpvpaper was not found") {
        return "Install mpvpaper from your software manager to apply videos here. Preview still works with mpv.".into();
    }
    if s.contains("layer_shell") || s.contains("layer-shell") || s.contains("layer shell") {
        return "This desktop doesn’t support LiveWall’s wallpaper mode. You can still preview a video in a window.".into();
    }
    if s.contains("install mpv") || s.contains("install the mpv") {
        return "Install mpv from your software manager, then try again.".into();
    }
    if s.contains("webkit") || s.contains("sandbox") {
        return "The web wallpaper couldn’t open. Check that WebKitGTK 4.1 is installed and that you can open graphical apps here.".into();
    }
    if s.contains("compositor")
        || s.contains("wayland socket")
        || s.contains("no graphical session")
        || s.contains("x11 display")
    {
        return "LiveWall couldn’t connect to this desktop. Open it again from your app menu."
            .into();
    }
    if s.contains("cannot open") || s.contains("no such file") {
        return "This file is no longer available. Choose it again or try a different file.".into();
    }
    "This wallpaper couldn’t play. Try the included Asterline video or choose another local file."
        .into()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn error_copy_never_asks_for_a_command() {
        for s in [
            "does not advertise zwlr_layer_shell_v1; try livewall preview",
            "wayland layer-shell v4 required",
            "Install mpv for native Wayland preview.",
            "mpvpaper was not found",
            "WebKitGTK 4.1",
        ] {
            assert!(!friendly(s).contains("livewall "));
        }
        assert!(friendly("mpvpaper was not found").contains("software manager"));
    }
}

#[cfg(test)]
mod preference_tests {
    use super::*;
    use crate::library::Fit;

    fn item(kind: Kind) -> Item {
        Item {
            name: "Local fixture".into(),
            path: "/tmp/local ;$fixture.mp4".into(),
            kind,
        }
    }

    #[test]
    fn default_gui_video_matches_legacy_argv() {
        let (args, soft) = playback_arguments(
            &item(Kind::Video),
            false,
            false,
            false,
            &Preferences::default(),
        );
        assert_eq!(args, ["play", "--json", "--", "/tmp/local ;$fixture.mp4"]);
        assert!(!soft);
    }

    #[test]
    fn video_options_follow_native_backend_and_preview_limits() {
        let p = Preferences {
            fit: Fit::Contain,
            audio: true,
            volume: 20,
            speed: 175,
            loop_video: false,
            monitor: Some("DP-2".into()),
            software: true,
        };
        let (x11, soft) = playback_arguments(&item(Kind::Video), false, false, false, &p);
        assert!(soft);
        assert_eq!(
            x11,
            [
                "play",
                "--json",
                "--software",
                "--audio",
                "--volume",
                "20",
                "--speed-percent",
                "175",
                "--fit",
                "contain",
                "--once",
                "--monitor",
                "DP-2",
                "--",
                "/tmp/local ;$fixture.mp4"
            ]
        );
        let (wayland, soft) = playback_arguments(&item(Kind::Video), false, true, true, &p);
        assert!(!soft);
        assert!(wayland.iter().any(|a| a == "--monitor"));
        assert!(wayland.iter().any(|a| a == "--speed-percent"));
        let (preview, soft) = playback_arguments(&item(Kind::Video), true, true, false, &p);
        assert!(soft);
        assert!(!preview.iter().any(|a| a == "--monitor"));
        assert!(preview.iter().any(|a| a == "--volume"));
    }

    #[test]
    fn experimental_web_does_not_inherit_video_or_unsupported_monitor_options() {
        let p = Preferences {
            fit: Fit::Contain,
            audio: true,
            volume: 20,
            speed: 50,
            loop_video: false,
            monitor: Some("DP-2".into()),
            software: true,
        };
        let (args, soft) = playback_arguments(&item(Kind::Web), false, true, true, &p);
        assert_eq!(
            args,
            [
                "play",
                "--json",
                "--trust-web",
                "--experimental-web-layer",
                "--",
                "/tmp/local ;$fixture.mp4"
            ]
        );
        assert!(!soft);
        let (x11, _) = playback_arguments(&item(Kind::Web), false, false, false, &p);
        assert!(x11.iter().any(|arg| arg == "DP-2"));
    }
}
