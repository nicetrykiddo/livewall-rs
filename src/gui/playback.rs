//! A GUI owns precisely the backend children it starts. Never inspect unrelated
//! processes, change desktop settings, or shell-expand a user-selected path.
use crate::{media::Kind, runtime::ChildOwner};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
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
}
impl Playback {
    pub fn start(
        item: &Item,
        preview: bool,
        wayland: bool,
        software: bool,
    ) -> Result<Self, String> {
        // Keep using this instance’s binary even if an installed update replaces its pathname.
        let mut cmd = Command::new("/proc/self/exe");
        cmd.arg(if preview { "preview" } else { "play" })
            .arg("--json");
        if item.kind == Kind::Web {
            cmd.arg("--trust-web");
            if wayland && !preview {
                cmd.arg("--experimental-web-layer");
            }
        }
        if software {
            cmd.arg("--software");
        }
        cmd.arg("--")
            .arg(&item.path)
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
pub fn display_name(title: Option<String>, path: &Path) -> String {
    let text = title.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    });
    let clean: String = text
        .chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(100)
        .collect();
    if clean.trim().is_empty() {
        "Untitled wallpaper".into()
    } else {
        clean
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_names_are_not_instructions() {
        assert_eq!(
            display_name(None, Path::new("/tmp/-- help %s.mp4")),
            "-- help %s.mp4"
        );
        assert_eq!(
            display_name(Some("A\n\u{202e}B".into()), Path::new("x.mp4")),
            "AB"
        );
    }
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
