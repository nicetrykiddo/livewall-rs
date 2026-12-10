//! Front door for people who only want to change their wallpaper. A previous
//! wallpaper stays alive until a replacement backend reports readiness.
mod gtk;
mod playback;
use crate::{
    media::{self, Kind},
    runtime::PrivateDir,
    session::{self, Choice, Session},
};
use gtk::{Action, Ui};
use playback::{Event, Item, Playback, State};
use std::{fs, path::Path};
struct App {
    selected: Item,
    demo: Item,
    cover: String,
    wayland: bool,
    prefer_software: bool,
    trusted: bool,
    preview: Option<Playback>,
    pending: Option<Playback>,
    active: Option<Playback>,
    message: String,
}
impl App {
    fn refresh(&self, u: &Ui) {
        let demo = self.selected.path == self.demo.path;
        u.label("selection", &self.selected.name);
        u.tooltip(
            "selection",
            if demo {
                "Included with LiveWall"
            } else {
                self.selected.path.to_str().unwrap_or("Local file")
            },
        );
        u.label(
            "kind",
            if demo {
                "Included with LiveWall · Silent video loop"
            } else if self.selected.kind == Kind::Web {
                "Local web wallpaper · Only open projects you trust."
            } else {
                "Local video · Loops without sound"
            },
        );
        u.cover(
            demo.then_some(&self.cover).map(String::as_str),
            self.selected.kind == Kind::Web,
        );
        u.button(
            "preview",
            if self.preview.is_some() {
                "Close _preview"
            } else {
                "_Preview"
            },
        );
        u.sensitive(
            "preview",
            self.preview.is_some() || self.selected.kind == Kind::Video || cfg!(feature = "web"),
        );
        u.tooltip(
            "preview",
            "Open a separate preview window without changing your desktop",
        );
        u.sensitive(
            "apply",
            self.pending.is_none()
                && self
                    .active
                    .as_ref()
                    .map_or(true, |p| p.item.path != self.selected.path),
        );
        u.sensitive("stop", self.active.is_some() || self.pending.is_some());
        let mut state = match &self.active {
            Some(p) if matches!(p.state, State::Running) => {
                format!("Wallpaper started: {} (display not confirmed)", p.item.name)
            }
            Some(p) => format!("Wallpaper: {}", p.item.name),
            None => "No wallpaper is running.".into(),
        };
        if let Some(p) = &self.pending {
            if self.active.is_none() {
                state.clear();
            } else {
                state.push('\n');
            }
            state.push_str(&format!("Starting wallpaper: {}…", p.item.name));
        }
        u.label("active", &state);
        u.label("message", &self.message);
    }
    fn select(&mut self, path: &Path, is_folder: bool) {
        match media::resolve(path) {
            Ok(m) => {
                self.preview.take();
                self.selected = Item { name: playback::display_name(m.title, &m.file), path: m.file, kind: m.kind };
                self.trusted = false;
                self.message = if m.kind == Kind::Web {
                    "Preview this local web project in a separate window, or apply it to your desktop."
                } else {
                    "Preview opens a separate window. Your desktop won’t change."
                }.into();
            }
            Err(_) => {
                self.message = if is_folder {
                    "That folder isn’t a supported wallpaper project. Choose a folder containing project.json for a video or web wallpaper, or pick the video or HTML file itself."
                } else {
                    "That file couldn’t be opened. Choose a local video, HTML file or wallpaper project.json."
                }.into()
            }
        }
    }
    fn start(&mut self, u: &Ui, preview: bool) {
        if preview && self.preview.is_some() {
            self.preview.take();
            self.message = "Preview closed.".into();
            return;
        }
        if self.selected.kind == Kind::Web && (!self.trusted || (self.wayland && !preview)) {
            let action = if preview { "Preview" } else { "Apply" };
            let extra = if self.wayland && !preview {
                " Desktop mode for web wallpapers is experimental on this desktop."
            } else {
                ""
            };
            let prompt = format!("{action} “{}”?\n\nThis local web project can run JavaScript. Continue only if you trust its source.{extra}", self.selected.name);
            if !u.confirm(&prompt, "Cancel", "Trust and open") {
                return;
            }
            self.trusted = true;
        }
        if !preview
            && (self.pending.is_some()
                || self
                    .active
                    .as_ref()
                    .is_some_and(|p| p.item.path == self.selected.path))
        {
            return;
        }
        let software = self.prefer_software && self.selected.kind == Kind::Video;
        match Playback::start(&self.selected, preview, self.wayland, software) {
            Ok(p) => {
                if preview {
                    self.preview = Some(p);
                    self.message = "Opening a preview window…".into();
                } else {
                    self.pending = Some(p);
                    self.message = "Checking the wallpaper player…".into();
                }
            }
            Err(e) => self.message = e,
        }
    }
    fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(Event::Finished(result)) = self.active.as_mut().and_then(Playback::poll) {
            self.active.take();
            self.message = result.err().unwrap_or_else(|| "Wallpaper stopped.".into());
            changed = true;
        }
        for preview in [true, false] {
            let slot = if preview {
                &mut self.preview
            } else {
                &mut self.pending
            };
            let Some(event) = slot.as_mut().and_then(Playback::poll) else {
                continue;
            };
            changed = true;
            match event {
                Event::Ready if preview => {
                    self.message = "Preview is open in a separate window.".into();
                }
                Event::Ready => {
                    let ready = self.pending.take();
                    self.active = ready;
                    self.preview.take();
                    self.message = "Minimize LiveWall to keep it running.".into();
                }
                Event::Finished(result) => {
                    let Some(old) = slot.take() else {
                        continue;
                    };
                    if result.is_err()
                        && matches!(old.state, State::Starting)
                        && old.item.kind == Kind::Video
                        && !old.software
                        && (!self.wayland || preview)
                        && session::executable("mpv")
                    {
                        if let Ok(retry) = Playback::start(&old.item, preview, self.wayland, true) {
                            *slot = Some(retry);
                            self.message = "Trying a different video output…".into();
                            continue;
                        }
                    }
                    self.message = result.err().unwrap_or_else(|| {
                        if preview {
                            "Preview closed.".into()
                        } else {
                            "Wallpaper stopped.".into()
                        }
                    });
                }
            }
        }
        changed
    }
}
pub fn run() -> Result<(), String> {
    let mut ui = Ui::new()?;
    // Keep both bundled assets independent of install location and cwd.
    let assets = PrivateDir::new()?;
    let path = assets.path().join("Asterline.mp4");
    let cover = assets.path().join("Asterline.jpg");
    fs::write(&path, include_bytes!("../../sample/asterline.mp4"))
        .and_then(|_| fs::write(&cover, include_bytes!("asterline.jpg")))
        .map_err(|e| format!("Couldn’t prepare the included wallpaper: {e}"))?;
    let demo = Item {
        path,
        kind: Kind::Video,
        name: "Asterline".into(),
    };
    let session = session::choose(Choice::Auto, None)?;
    let prefer_software = match &session {
        Session::X11(display) => {
            crate::x11::Desktop::new(display.clone()).map_or(true, |desk| !desk.advertises_dri3())
        }
        _ => false,
    };
    let mut app = App {
        selected: demo.clone(),
        demo,
        cover: cover.to_string_lossy().into_owned(),
        wayland: session == Session::Wayland,
        prefer_software,
        trusted: false,
        preview: None,
        pending: None,
        active: None,
        message: "Preview the included wallpaper or choose one of your own.".into(),
    };
    app.refresh(&ui);
    ui.show();
    loop {
        let event = ui.next(app.preview.is_some() || app.pending.is_some() || app.active.is_some());
        let mut changed = app.poll();
        if let Some(a) = event {
            changed = true;
            match a{
            Action::File|Action::Folder=>{let folder=matches!(a,Action::Folder);if let Some(p)=ui.choose(folder){app.select(&p,folder);}},
            Action::Preview=>app.start(&ui,true),Action::Apply=>app.start(&ui,false),
            Action::Stop=>{app.pending.take();app.active.take();app.message="Wallpaper stopped. Your previous desktop is back.".into();},
            Action::Quit=>{if (app.active.is_none() && app.pending.is_none()) || ui.confirm("Stop the wallpaper and quit LiveWall?\n\nTo keep your wallpaper running, choose Keep open and minimize LiveWall.","Keep open","Stop and quit"){break;}}
        }
        }
        if changed {
            app.refresh(&ui);
        }
    }
    Ok(())
}
