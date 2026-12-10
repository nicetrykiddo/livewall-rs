//! Keep the library selection separate from preview and desktop playback.
//! A failed replacement must never stop the wallpaper already on-screen.
mod gtk;
mod playback;
mod typeface;
use crate::{
    library::{EntryId, Library, Preferences, DEMO_ID},
    media::{self, Kind},
    runtime::PrivateDir,
    session::{self, Choice, Session},
};
use gtk::{Action, Ui};
use playback::{Event, Item, Playback, State};
use std::{
    fs,
    path::{Path, PathBuf},
};

struct App {
    library: Library,
    demo: Item,
    cover: String,
    visible: Vec<EntryId>,
    outputs: Vec<String>,
    wayland: bool,
    prefer_software: bool,
    preview: Option<Playback>,
    pending: Option<Playback>,
    pending_entry: Option<EntryId>,
    active: Option<Playback>,
    active_entry: Option<EntryId>,
    message: String,
}

impl App {
    fn row(&self) -> EntryId {
        self.library.selected()
    }
    fn kind(&self) -> Kind {
        self.library
            .entry(self.row())
            .map_or(Kind::Video, |entry| entry.kind)
    }
    fn name(&self) -> &str {
        self.library
            .entry(self.row())
            .map_or(&self.demo.name, |entry| &entry.name)
    }
    fn source(&self) -> &Path {
        self.library
            .entry(self.row())
            .map_or(&self.demo.path, |entry| &entry.source)
    }
    fn item(&self) -> Result<Item, String> {
        match self.library.entry(self.row()) {
            None => Ok(self.demo.clone()),
            Some(entry) => entry
                .resolve()
                .map(|resolved| Item {
                    name: entry.name.clone(),
                    path: resolved.file,
                    kind: resolved.kind,
                })
                .map_err(|e| format!("Can’t open this wallpaper. {e}")),
        }
    }
    fn prefs(&self) -> Preferences {
        self.library
            .preferences(self.row())
            .cloned()
            .unwrap_or_default()
    }
    fn target_supported(&self) -> bool {
        !self.wayland || self.kind() == Kind::Video
    }
    fn target_available(&self) -> bool {
        self.target_supported() && (!self.outputs.is_empty() || self.prefs().monitor.is_some())
    }
    fn sync_preferences(&self, ui: &Ui) {
        ui.populate_settings(
            &self.prefs(),
            &self.outputs,
            self.kind() == Kind::Video,
            self.target_available(),
        );
    }
    fn refresh_library(&mut self, ui: &Ui) {
        let query = ui.search().trim().to_lowercase();
        let matches = |title: &str| title.to_lowercase().contains(&query);
        let mut names = Vec::new();
        self.visible.clear();
        if matches(&self.demo.name) {
            names.push(self.demo.name.clone());
            self.visible.push(DEMO_ID);
        }
        for entry in self.library.entries() {
            if matches_wallpaper(&query, &entry.name, &entry.source) {
                names.push(entry.name.clone());
                self.visible.push(entry.id);
            }
        }
        let selection = self.visible.iter().position(|&row| row == self.row());
        ui.library(&names, selection);
        ui.label(
            "search-empty",
            if self.visible.is_empty() {
                "No matches"
            } else {
                ""
            },
        );
    }
    fn refresh(&self, u: &Ui) {
        for (index, &row) in self.visible.iter().enumerate() {
            let name = self
                .library
                .entry(row)
                .map_or(self.demo.name.as_str(), |entry| &entry.name);
            u.library_label(index, name, self.active_entry == Some(row));
        }
        let demo = self.row() == DEMO_ID;
        let video = self.kind() == Kind::Video;
        let ready = video || cfg!(feature = "web");
        u.label("selection", self.name());
        u.label(
            "kind",
            if demo {
                "Built-in video"
            } else if video {
                "Video"
            } else {
                "Web wallpaper"
            },
        );
        let origin = if demo {
            "Included with LiveWall".into()
        } else {
            self.source().to_string_lossy()
        };
        u.tooltip("selection", &origin);
        u.tooltip("kind", &origin);
        u.tooltip(
            "save-settings",
            "Save for this wallpaper. Used the next time you preview or apply.",
        );
        u.tooltip(
            "reset-settings",
            "Restore this wallpaper’s default settings.",
        );
        u.tooltip("apply", "Set as your desktop wallpaper.");
        u.cover(&self.cover, demo, !video);
        u.sensitive("remove", !demo);
        u.tooltip(
            "remove",
            "Remove this entry. Your original files stay where they are.",
        );
        u.sensitive("settings", video || self.target_available());
        u.tooltip(
            "software",
            if self.wayland {
                "Only affects the separate preview window on Wayland."
            } else {
                "Try this if the wallpaper appears black or your graphics driver has trouble."
            },
        );
        u.button(
            "preview",
            if self.preview.is_some() {
                "Close _preview"
            } else {
                "_Preview"
            },
        );
        u.sensitive("preview", self.preview.is_some() || ready);
        u.tooltip(
            "preview",
            "Open a separate preview window without changing your desktop",
        );
        u.sensitive("apply", self.pending.is_none() && ready);
        u.sensitive("stop", self.active.is_some() || self.pending.is_some());
        u.label("indicator", if self.active.is_some() { "●" } else { "○" });
        let mut state = match &self.active {
            Some(p) if matches!(p.state, State::Running) => {
                format!("Started · {}", p.item.name)
            }
            Some(p) => format!("Playing · {}", p.item.name),
            None => "Idle".into(),
        };
        if let Some(p) = &self.pending {
            if self.active.is_none() {
                state.clear();
            } else {
                state.push('\n');
            }
            state.push_str(&format!("Starting · {}", p.item.name));
        }
        u.label("active", &state);
        u.tooltip(
            "active",
            if self
                .active
                .as_ref()
                .is_some_and(|p| matches!(p.state, State::Running))
            {
                "The player is running. Desktop output hasn’t been confirmed."
            } else {
                &state
            },
        );
        u.label("message", &self.message);
    }
    fn save(&mut self) {
        if let Err(e) = self.library.save() {
            self.message = e;
        }
    }
    fn select(&mut self, ui: &Ui, row: EntryId) {
        if self.row() != row && self.library.select(row) {
            self.preview.take();
            self.message.clear();
            self.sync_preferences(ui);
            self.save();
        }
    }
    fn import(&mut self, ui: &Ui, paths: Vec<PathBuf>, folder: bool) {
        if paths.is_empty() {
            return;
        }
        let old_count = self.library.entries().len();
        let mut last = None;
        let mut errors = 0;
        for path in paths {
            if folder {
                let paths = folder_sources(&path);
                if paths.is_empty() {
                    errors += 1;
                }
                for p in paths {
                    match self.library.import(&p) {
                        Ok(id) => last = Some(id),
                        Err(_) => errors += 1,
                    }
                }
            } else {
                match self.library.import(&path) {
                    Ok(id) => last = Some(id),
                    Err(_) => errors += 1,
                }
            }
        }
        if let Some(id) = last {
            if self.row() != id && self.library.select(id) {
                self.preview.take();
                self.sync_preferences(ui);
            }
            let added = self.library.entries().len().saturating_sub(old_count);
            self.message = match (added, errors) {
                (0, 0) => "Already in your library.".into(),
                (0, _) => {
                    format!("Already added. {errors} couldn’t be imported.")
                }
                (1, 0) => "Added 1 wallpaper.".into(),
                (_, 0) => format!("Added {added} wallpapers."),
                (_, _) => format!("Added {added}. Couldn’t import {errors} selected item(s)."),
            };
            ui.clear_search();
            self.refresh_library(ui);
            self.save();
        } else {
            self.message = if folder {
                "No supported wallpapers in this folder. Choose a video, local HTML file, or a folder containing a wallpaper project."
            } else {
                "That selection couldn’t be imported. Choose a video, local HTML file, or project.json."
            }.into();
        }
    }
    fn remove(&mut self, ui: &Ui) {
        let id = self.row();
        if id == DEMO_ID {
            return;
        }
        let prompt = format!(
            "Remove “{}” from the library?\n\nYour original files won’t be deleted.",
            self.name()
        );
        if !ui.confirm(&prompt, "Cancel", "Remove") {
            return;
        }
        if self.library.remove(id) {
            self.preview.take();
            self.message = "Removed from library.".into();
            ui.clear_search();
            self.refresh_library(ui);
            self.sync_preferences(ui);
            self.save();
        }
    }
    fn update_preferences(&mut self, ui: &Ui, reset: bool) {
        let prefs = if reset {
            Preferences::default()
        } else {
            ui.read_settings(self.kind() == Kind::Video, self.target_available())
        };
        match self.library.set_preferences(self.row(), prefs) {
            Ok(()) => {
                self.message = if reset {
                    "Defaults restored."
                } else {
                    "Settings saved."
                }
                .into();
                self.sync_preferences(ui);
                self.save();
            }
            Err(e) => self.message = e,
        }
    }
    fn start(&mut self, u: &Ui, preview: bool) {
        if preview && self.preview.is_some() {
            self.preview.take();
            self.message.clear();
            return;
        }
        if !preview && self.pending.is_some() {
            return;
        }
        let item = match self.item() {
            Ok(item) => item,
            Err(e) => {
                self.message = e;
                return;
            }
        };
        let preferences = self.prefs();
        if !preview && self.target_supported() {
            if let Some(output) = preferences.monitor.as_ref() {
                if !self.outputs.contains(output) {
                    self.message =
                        format!("{output} is disconnected. Choose another screen in Settings.");
                    return;
                }
            }
        }
        if !preview
            && self
                .active
                .as_ref()
                .is_some_and(|p| p.item.path == item.path && p.preferences == preferences)
        {
            self.message.clear();
            return;
        }
        if item.kind == Kind::Web {
            let action = if preview { "Preview" } else { "Apply" };
            let extra = if self.wayland && !preview {
                " Desktop mode for web wallpapers is experimental on this desktop."
            } else {
                ""
            };
            let prompt = format!("{action} “{}”?\n\nThis local web project can run JavaScript. Continue only if you trust its source.{extra}", item.name);
            if !u.confirm(&prompt, "Cancel", "Trust and open") {
                return;
            }
        }
        let software = self.prefer_software && item.kind == Kind::Video;
        match Playback::start(&item, preview, self.wayland, software, &preferences) {
            Ok(p) => {
                if preview {
                    self.preview = Some(p);
                    self.message = "Opening preview…".into();
                } else {
                    self.pending = Some(p);
                    self.pending_entry = Some(self.row());
                    self.message.clear();
                }
            }
            Err(e) => self.message = e,
        }
    }
    fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(Event::Finished(result)) = self.active.as_mut().and_then(Playback::poll) {
            self.active.take();
            self.active_entry = None;
            self.message = result.err().unwrap_or_default();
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
                    self.message.clear();
                }
                Event::Ready => {
                    self.active = self.pending.take();
                    self.active_entry = self.pending_entry.take();
                    self.preview.take();
                    self.message.clear();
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
                        if let Ok(retry) = Playback::start(
                            &old.item,
                            preview,
                            self.wayland,
                            true,
                            &old.preferences,
                        ) {
                            *slot = Some(retry);
                            self.message = "Trying a different video output…".into();
                            continue;
                        }
                    }
                    if !preview {
                        self.pending_entry = None;
                    }
                    self.message = result.err().unwrap_or_default();
                }
            }
        }
        changed
    }
}

fn matches_wallpaper(query: &str, title: &str, source: &Path) -> bool {
    title.to_lowercase().contains(query)
        || source
            .file_name()
            .is_some_and(|name| name.to_string_lossy().to_lowercase().contains(query))
}

#[cfg(test)]
mod search_tests {
    use super::*;

    #[test]
    fn library_search_can_match_the_source_beyond_the_short_display_title() {
        let name = "Wallpaper ".repeat(14) + "Winter 2026.mp4";
        let path = PathBuf::from("/other-folder").join(&name);
        let title: String = name.chars().take(100).collect();
        assert!(matches_wallpaper("2026", &title, &path));
        assert!(matches_wallpaper("winter", &title, &path));
        assert!(matches_wallpaper(
            "wallpaper",
            "Wallpaper project",
            Path::new("/projects/item")
        ));
        assert!(!matches_wallpaper("other-folder", &title, &path));
    }
}

// Add a selected project as one item, or browse one level of a collection.
// Don't recurse into arbitrary trees or follow subdirectory symlinks.
fn folder_sources(path: &Path) -> Vec<PathBuf> {
    if path.join("project.json").is_file() {
        return vec![path.to_path_buf()];
    }
    let Ok(list) = fs::read_dir(path) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for e in list.take(2048).flatten() {
        let Ok(kind) = e.file_type() else { continue };
        let p = e.path();
        if (kind.is_dir() && p.join("project.json").is_file())
            || (kind.is_file() && media::resolve(&p).is_ok())
        {
            entries.push(p);
        }
    }
    entries.sort();
    entries
}

pub fn run() -> Result<(), String> {
    let mut ui = Ui::new()?;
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
    let outputs = match &session {
        Session::X11(display) => crate::x11::monitors(display)
            .unwrap_or_default()
            .into_keys()
            .collect(),
        Session::Wayland => crate::wayland::probe()
            .ok()
            .filter(|caps| caps.mpvpaper_protocol().is_ok())
            .map(|caps| caps.outputs.into_values().filter_map(|o| o.name).collect())
            .unwrap_or_default(),
        Session::Headless => Vec::new(),
    };
    let (library, message) = match Library::load() {
        Ok(library) => (library, String::new()),
        Err(e) => (
            Library::temporary(),
            format!("{e} You can still try the included wallpaper."),
        ),
    };
    let mut app = App {
        library,
        demo,
        cover: cover.to_string_lossy().into_owned(),
        visible: Vec::new(),
        outputs,
        wayland: session == Session::Wayland,
        prefer_software,
        preview: None,
        pending: None,
        pending_entry: None,
        active: None,
        active_entry: None,
        message,
    };
    app.refresh_library(&ui);
    app.refresh(&ui);
    ui.show();
    app.sync_preferences(&ui);
    loop {
        let event = ui.next(app.preview.is_some() || app.pending.is_some() || app.active.is_some());
        let mut changed = app.poll();
        if let Some(a) = event {
            changed = true;
            match a {
                Action::File | Action::Folder => {
                    let folder = matches!(a, Action::Folder);
                    app.import(&ui, ui.choose(folder), folder);
                }
                Action::Select => {
                    if let Some(&row) = ui.selected_row().and_then(|i| app.visible.get(i)) { app.select(&ui, row); }
                }
                Action::Activate => {
                    if let Some(&row) = ui.activated_row().and_then(|i| app.visible.get(i)) {
                        app.select(&ui, row);
                        app.start(&ui, false);
                    }
                }
                Action::Search => app.refresh_library(&ui),
                Action::Preview => app.start(&ui, true),
                Action::Apply => app.start(&ui, false),
                Action::Remove => app.remove(&ui),
                Action::SaveSettings => app.update_preferences(&ui, false),
                Action::ResetSettings => app.update_preferences(&ui, true),
                Action::Stop => {
                    app.pending.take();
                    app.active.take();
                    app.active_entry = None;
                    app.pending_entry = None;
                    app.message.clear();
                }
                Action::Quit => {
                    if (app.active.is_none() && app.pending.is_none()) || ui.confirm(
                        "Stop the wallpaper and quit LiveWall?\n\nTo keep your wallpaper running, choose Keep open and minimize LiveWall.",
                        "Keep open", "Stop and quit") { break; }
                }
            }
        }
        if changed {
            app.refresh(&ui);
        }
    }
    Ok(())
}
