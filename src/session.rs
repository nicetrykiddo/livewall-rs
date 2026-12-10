//! Backend choice is derived from session evidence, never desktop branding.
use crate::{wayland, x11};
use serde_json::{json, Value};
use std::{env, fs, os::unix::fs::PermissionsExt, path::Path};

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Choice {
    #[default]
    Auto,
    X11,
    Wayland,
}
impl Choice {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "auto" => Ok(Self::Auto),
            "x11" => Ok(Self::X11),
            "wayland" => Ok(Self::Wayland),
            _ => Err("--backend accepts auto, x11 or wayland.".into()),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Session {
    X11(String),
    Wayland,
    Headless,
}

#[derive(Default)]
struct Hints {
    pub session_type: String,
    pub x: Option<String>,
    pub wayland: bool,
}
impl Hints {
    fn read() -> Self {
        let present = |name| env::var_os(name).is_some_and(|s| !s.is_empty());
        Self {
            session_type: env::var("XDG_SESSION_TYPE")
                .unwrap_or_default()
                .to_ascii_lowercase(),
            x: env::var("DISPLAY").ok().filter(|s| !s.is_empty()),
            wayland: present("WAYLAND_DISPLAY") || present("WAYLAND_SOCKET"),
        }
    }
    fn is_wayland(&self) -> bool {
        self.session_type == "wayland" || (self.session_type != "x11" && self.wayland)
    }
}

fn decide(choice: Choice, display: Option<String>, hint: Hints) -> Result<Session> {
    let wants = match choice {
        Choice::Auto if hint.is_wayland() => Choice::Wayland,
        Choice::Auto if display.is_some() || hint.x.is_some() => Choice::X11,
        other => other,
    };
    match wants {
        Choice::Wayland if display.is_some()=>Err("--display selects an X11 server; it cannot be used with a native Wayland session.".into()),
        Choice::Wayland=>Ok(Session::Wayland),
        Choice::X11 if hint.is_wayland()=>Err("XWayland windows cannot become native Wayland wallpaper. Use --backend wayland, preview, or log into X11.".into()),
        Choice::X11=>Ok(Session::X11(display.or(hint.x).filter(|s|!s.is_empty()).ok_or("DISPLAY is unset.")?)),
        Choice::Auto=>Ok(Session::Headless),
    }
}

pub fn choose(choice: Choice, display: Option<String>) -> Result<Session> {
    decide(choice, display, Hints::read())
}

pub fn executable(name: &str) -> bool {
    env::var_os("PATH").is_some_and(|p| {
        env::split_paths(&p).any(|d| {
            let file = d.join(Path::new(name));
            fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
    })
}
fn library(name: &str) -> bool {
    // Presence is not proof of a working graphics stack.
    unsafe { libloading::Library::new(name) }.is_ok()
}
pub fn inspect_session(session: Session) -> Value {
    let mpv = executable("mpv");
    let mpvpaper = executable("mpvpaper");
    let webkit = cfg!(feature = "web") && library("libwebkit2gtk-4.1.so.0");
    let desktop = env::var("XDG_CURRENT_DESKTOP").ok();
    match session {
        Session::Headless => {
            json!({"session":"headless","desktop_hint":desktop,"connected":false,"mpv":mpv,"mpvpaper":mpvpaper,
            "webkitgtk":webkit,"wallpaper":false,"hint":"Open LiveWall inside a graphical session."})
        }
        Session::X11(name) => {
            let display = x11::Desktop::new(name.clone()).and_then(|d| d.screen());
            json!({"session":"x11","desktop_hint":desktop,"display":name,"connected":display.is_ok(),
                "geometry":display.as_ref().ok().map(|a|a.json()),"error":display.as_ref().err(),
                "mpv":mpv,"mpvpaper":mpvpaper,"webkitgtk":webkit,"wallpaper":display.is_ok()&&(mpv||webkit),
                "video_wallpaper":display.is_ok()&&mpv,"html_wallpaper":display.is_ok()&&webkit,
                "hint":"X11 is supported; a desktop manager can still cover the background window."})
        }
        Session::Wayland => {
            let result = wayland::probe();
            let layer_version = result
                .as_ref()
                .ok()
                .and_then(|value| value.layer_shell_version);
            let outputs = result.as_ref().ok().map(|value| {
                value
                    .outputs
                    .values()
                    .map(wayland::Output::json)
                    .collect::<Vec<_>>()
            });
            let gtk_layer = webkit && library("libgtk-layer-shell.so.0");
            let video_unavailable = match result.as_ref() {
                Err(_) => Some(
                    "Could not verify the compositor. Run this from the Wayland session.".into(),
                ),
                Ok(caps) => caps.mpvpaper_protocol().err().or_else(|| {
                    (!mpvpaper).then(|| {
                        "Install the separate system program mpvpaper for video wallpaper.".into()
                    })
                }),
            };
            let video_wallpaper = video_unavailable.is_none();
            let hint = match &video_unavailable {
                Some(reason) => format!("{reason} Ordinary video preview is available with mpv when connected."),
                None => "Eligible Wayland video backend; desktop stacking and the renderer still determine actual playback.".into(),
            };
            let compositor_version = result
                .as_ref()
                .ok()
                .and_then(|value| value.compositor_version);
            json!({"session":"wayland","desktop_hint":desktop,"display":env::var("WAYLAND_DISPLAY").ok(),
                "connected":result.is_ok(),"layer_shell_version":layer_version,"wl_compositor_version":compositor_version,
                "outputs":outputs,"error":result.as_ref().err(),
                "mpv":mpv,"mpvpaper":mpvpaper,"webkitgtk":webkit,"gtk_layer_shell":gtk_layer,
                "preview_video":result.is_ok()&&mpv,"wallpaper":video_wallpaper,
                "video_wallpaper":video_wallpaper,"video_wallpaper_unavailable_reason":video_unavailable,
                "experimental_html_wallpaper":layer_version.is_some()&&gtk_layer,"hint":hint})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn xwayland_display_never_wins_an_explicit_wayland_session() {
        let hints = || Hints {
            session_type: "wayland".into(),
            x: Some(":0".into()),
            wayland: true,
        };
        assert_eq!(
            decide(Choice::Auto, None, hints()).unwrap(),
            Session::Wayland
        );
        assert!(decide(Choice::X11, None, hints()).is_err());
        assert!(decide(Choice::Auto, Some(":0".into()), hints()).is_err());
    }
    #[test]
    fn actual_x11_is_preserved_even_if_wayland_proxies_are_installed() {
        let hints = Hints {
            session_type: "x11".into(),
            x: Some(":2".into()),
            wayland: true,
        };
        assert_eq!(
            decide(Choice::Auto, None, hints).unwrap(),
            Session::X11(":2".into())
        );
        assert_eq!(
            decide(Choice::Auto, None, Hints::default()).unwrap(),
            Session::Headless
        );
        assert!(Choice::parse("gnome").is_err());
    }
}
