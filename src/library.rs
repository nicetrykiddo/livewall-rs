//! Local wallpaper index. It never copies/deletes user assets or persists web trust.
use crate::media::{self, Kind, Media};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    env,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::{OsStrExt, OsStringExt},
            fs::{DirBuilderExt, OpenOptionsExt},
        },
    },
    path::{Path, PathBuf},
};

pub type EntryId = u64;
pub const DEMO_ID: EntryId = 0;
const VERSION: u64 = 1;
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_ENTRIES: usize = 1024;
type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Fit {
    #[default]
    Cover,
    Contain,
}

impl Fit {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cover => "cover",
            Self::Contain => "contain",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Preferences {
    pub fit: Fit,
    pub audio: bool,
    pub volume: u8,
    pub speed: u16, // Percentage, from 25 to 400.
    pub loop_video: bool,
    pub monitor: Option<String>,
    pub software: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            fit: Fit::Cover,
            audio: false,
            volume: 100,
            speed: 100,
            loop_video: true,
            monitor: None,
            software: false,
        }
    }
}
impl Preferences {
    pub fn validate(&self) -> Result<()> {
        if self.volume > 100 || !(25..=400).contains(&self.speed) {
            return Err("Use volume 0–100% and playback speed 25–400%.".into());
        }
        if self.monitor.as_ref().is_some_and(|name| {
            name.is_empty() || name.len() > 512 || name.chars().any(char::is_control)
        }) {
            return Err("Invalid display name.".into());
        }
        Ok(())
    }

    fn json(&self) -> Value {
        json!({
            "fit":self.fit.as_str(),
            "audio":self.audio,
            "volume":self.volume,
            "speed":self.speed,
            "loop_video":self.loop_video,
            "monitor":self.monitor,
            "software":self.software,
        })
    }

    fn decode(v: &Value) -> Self {
        let defaults = Self::default();
        let candidate = Self {
            fit: if v["fit"] == "contain" {
                Fit::Contain
            } else {
                Fit::Cover
            },
            audio: v["audio"].as_bool().unwrap_or(defaults.audio),
            volume: v["volume"]
                .as_u64()
                .filter(|n| *n <= 100)
                .map_or(defaults.volume, |n| n as u8),
            speed: v["speed"]
                .as_u64()
                .filter(|n| (25..=400).contains(n))
                .map_or(defaults.speed, |n| n as u16),
            loop_video: v["loop_video"].as_bool().unwrap_or(defaults.loop_video),
            monitor: v["monitor"]
                .as_str()
                .filter(|name| {
                    !name.is_empty() && name.len() <= 512 && !name.chars().any(char::is_control)
                })
                .map(str::to_owned),
            software: v["software"].as_bool().unwrap_or(defaults.software),
        };
        debug_assert!(candidate.validate().is_ok());
        candidate
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: EntryId,
    pub source: PathBuf,
    pub name: String,
    pub kind: Kind,
    preferences: Preferences,
}

impl Entry {
    pub fn resolve(&self) -> Result<Media> {
        let media = media::resolve(&self.source)?;
        if media.kind != self.kind {
            return Err(
                "This source changed wallpaper type. Remove it and import it again.".into(),
            );
        }
        Ok(media)
    }
}

pub struct Library {
    path: Option<PathBuf>,
    /// Revision of the file we loaded. Detect concurrent edits instead of silently losing data.
    revision: Option<Vec<u8>>,
    selected: EntryId,
    next_id: EntryId,
    demo: Preferences,
    entries: Vec<Entry>,
}

fn config_path() -> Result<PathBuf> {
    let absolute_env = |key| {
        env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let base = absolute_env("XDG_CONFIG_HOME")
        .or_else(|| absolute_env("HOME").map(|p| p.join(".config")))
        .ok_or("Cannot locate the current user’s LiveWall configuration folder.")?;
    Ok(base.join("livewall/library.json"))
}

fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    // Never follow an unexpected symlink or block on a FIFO.
    let input = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(input) => input,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    if !input.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a regular file",
        ));
    }
    let mut bytes = Vec::new();
    input.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "wallpaper library exceeds 2 MiB",
        ));
    }
    Ok(Some(bytes))
}

fn encode_path(path: &Path) -> Value {
    match path.to_str() {
        Some(s) => json!(s),
        None => json!({"bytes": path.as_os_str().as_bytes()}),
    }
}

fn decode_path(value: &Value) -> Option<PathBuf> {
    let path = match value.as_str() {
        Some(s) => PathBuf::from(s),
        None => {
            let bytes = value.get("bytes")?.as_array()?;
            if bytes.len() > 4096 {
                return None;
            }
            let bytes = bytes
                .iter()
                .map(|v| v.as_u64()?.try_into().ok())
                .collect::<Option<Vec<u8>>>()?;
            PathBuf::from(OsString::from_vec(bytes))
        }
    };
    let raw = path.as_os_str().as_bytes();
    if !path.is_absolute() || raw.len() > 4096 || raw.contains(&0) {
        return None;
    }
    Some(path)
}

fn clean_title(text: &str) -> Option<String> {
    // Titles only label entries; control characters must not alter prompts
    // or disguise a suffix in GTK. Do not interpret text as markup.
    let clean: String = text
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}'
            | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(100)
        .collect();
    let clean = clean.trim();
    (!clean.is_empty()).then(|| clean.to_owned())
}

fn title_for(media: &Media) -> String {
    media
        .title
        .as_deref()
        .and_then(clean_title)
        .or_else(|| {
            media
                .file
                .file_name()
                .and_then(|name| clean_title(&name.to_string_lossy()))
        })
        .unwrap_or_else(|| "Untitled wallpaper".into())
}

impl Library {
    pub fn temporary() -> Self {
        Self {
            path: None,
            revision: None,
            selected: DEMO_ID,
            next_id: 1,
            demo: Preferences::default(),
            entries: Vec::new(),
        }
    }

    pub fn load() -> Result<Self> {
        let path = config_path()?;
        Self::load_at(path)
    }

    fn load_at(path: PathBuf) -> Result<Self> {
        let revision =
            read(&path).map_err(|err| format!("Cannot read the LiveWall library: {err}"))?;
        let mut library = Self::temporary();
        if let Some(bytes) = &revision {
            let doc: Value = serde_json::from_slice(bytes)
                .map_err(|_| "The LiveWall library is damaged. It was left unchanged.")?;
            if doc["version"].as_u64() != Some(VERSION) {
                return Err(
                    "This LiveWall library uses an unsupported format. It was left unchanged."
                        .into(),
                );
            }
            let error = "The LiveWall library contains invalid entries. It was left unchanged.";
            let entries = doc["entries"]
                .as_array()
                .filter(|entries| entries.len() <= MAX_ENTRIES)
                .ok_or(error)?;
            let (mut ids, mut paths) = (HashSet::new(), HashSet::new());
            for item in entries {
                let id = item["id"]
                    .as_u64()
                    .filter(|id| *id > DEMO_ID && *id < u64::MAX)
                    .ok_or(error)?;
                let source = decode_path(&item["source"]).ok_or(error)?;
                if !ids.insert(id) || !paths.insert(source.clone()) {
                    return Err(error.into());
                }
                let kind = match item["kind"].as_str() {
                    Some("video") => Kind::Video,
                    Some("web") => Kind::Web,
                    _ => return Err(error.into()),
                };
                let name = item["name"]
                    .as_str()
                    .and_then(clean_title)
                    .unwrap_or_else(|| "Untitled wallpaper".into());
                library.entries.push(Entry {
                    id,
                    source,
                    name,
                    kind,
                    preferences: Preferences::decode(&item["preferences"]),
                });
            }
            let min_next = ids.iter().copied().max().unwrap_or(DEMO_ID) + 1;
            library.next_id = doc["next_id"].as_u64().unwrap_or(min_next).max(min_next);
            library.demo = Preferences::decode(&doc["demo"]);
            if let Some(selected) = doc["selected"].as_u64().filter(|id| ids.contains(id)) {
                library.selected = selected;
            }
        }
        library.path = Some(path);
        library.revision = revision;
        Ok(library)
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
    pub fn entry(&self, wanted: EntryId) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == wanted)
    }
    pub fn selected(&self) -> EntryId {
        self.selected
    }
    pub fn select(&mut self, wanted: EntryId) -> bool {
        if wanted == DEMO_ID || self.entry(wanted).is_some() {
            self.selected = wanted;
            true
        } else {
            false
        }
    }

    pub fn import(&mut self, path: &Path) -> Result<EntryId> {
        let media = media::resolve(path)?;
        let source = if media.manifest.is_some() {
            // Folder and project.json are the same item. Save the project root,
            // not the resolved media file, so manifests are validated on each open.
            let dir = if path.is_dir() {
                path
            } else {
                path.parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or(Path::new("."))
            };
            dir.canonicalize()
                .map_err(|err| format!("Cannot open this wallpaper folder: {err}"))?
        } else {
            media.file.clone()
        };
        if let Some(existing) = self.entries.iter_mut().find(|entry| entry.source == source) {
            if existing.kind != media.kind {
                return Err(
                    "This source changed wallpaper type. Remove it and import it again.".into(),
                );
            }
            existing.name = title_for(&media);
            return Ok(existing.id);
        }
        if self.entries.len() >= MAX_ENTRIES {
            return Err(
                "The library has 1,024 entries. Remove one before importing another.".into(),
            );
        }
        let id = self.next_id;
        self.next_id = id
            .checked_add(1)
            .ok_or("The library can’t allocate another entry ID.")?;
        self.entries.push(Entry {
            id,
            source,
            name: title_for(&media),
            kind: media.kind,
            preferences: Preferences::default(),
        });
        Ok(id)
    }

    pub fn remove(&mut self, wanted: EntryId) -> bool {
        if wanted == DEMO_ID {
            return false;
        }
        let before = self.entries.len();
        self.entries.retain(|entry| entry.id != wanted);
        if self.selected == wanted {
            self.selected = DEMO_ID;
        }
        self.entries.len() != before
    }

    pub fn preferences(&self, id: EntryId) -> Option<&Preferences> {
        if id == DEMO_ID {
            Some(&self.demo)
        } else {
            self.entry(id).map(|entry| &entry.preferences)
        }
    }

    pub fn set_preferences(&mut self, id: EntryId, preferences: Preferences) -> Result<()> {
        preferences.validate()?;
        if id == DEMO_ID {
            self.demo = preferences;
        } else {
            self.entries
                .iter_mut()
                .find(|entry| entry.id == id)
                .ok_or("This wallpaper is no longer in the library.")?
                .preferences = preferences;
        }
        Ok(())
    }

    pub fn save(&mut self) -> Result<()> {
        let path = self
            .path
            .as_ref()
            .ok_or("Library changes are available only until you close this window.")?;
        let dir = path
            .parent()
            .ok_or("Invalid LiveWall configuration folder.")?;
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(dir)
            .map_err(|err| format!("Cannot create the LiveWall configuration folder: {err}"))?;
        let _lock = Lock::open(dir)?;
        let current =
            read(path).map_err(|err| format!("Cannot verify the saved LiveWall library: {err}"))?;
        if current != self.revision {
            return Err("The library changed in another window. Reopen LiveWall before saving more changes.".into());
        }
        let entries = self
            .entries
            .iter()
            .map(|entry| {
                json!({
                    "id":entry.id, "source":encode_path(&entry.source), "name":entry.name,
                    "kind":match entry.kind { Kind::Video=>"video", Kind::Web=>"web" },
                    "preferences":entry.preferences.json(),
                })
            })
            .collect::<Vec<_>>();
        let mut bytes = serde_json::to_vec_pretty(&json!({
            "version":VERSION, "selected":self.selected, "next_id":self.next_id,
            "demo":self.demo.json(), "entries":entries,
        }))
        .map_err(|err| format!("Cannot save the LiveWall library: {err}"))?;
        bytes.push(b'\n');
        if bytes.len() > MAX_BYTES {
            return Err("The library exceeds 2 MiB. Remove older entries before saving.".into());
        }
        atomic_replace(path, &bytes)
            .map_err(|err| format!("Cannot save the LiveWall library: {err}"))?;
        self.revision = Some(bytes);
        // The file is already atomically committed. Best-effort directory sync
        // protects rename durability on local filesystems that support it.
        if let Ok(dir) = File::open(dir) {
            let _ = dir.sync_all();
        }
        Ok(())
    }
}

// Serialize save checked against the observed revision, not read/GUI lifetime.
struct Lock {
    _file: File,
}
impl Lock {
    fn open(dir: &Path) -> Result<Self> {
        let file = OpenOptions::new()
            .mode(0o600)
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dir.join(".library.lock"))
            .map_err(|err| format!("Cannot lock the LiveWall library: {err}"))?;
        if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
            return Err("Invalid LiveWall library lock file.".into());
        }
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err("The library is being saved in another window. Try again.".into());
        }
        Ok(Self { _file: file })
    }
}

fn atomic_replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::time::{SystemTime, UNIX_EPOCH};
    let clock = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    for attempt in 0..12 {
        let temp = path.with_file_name(format!(
            ".library-{}-{clock:x}-{attempt:x}.tmp",
            std::process::id()
        ));
        let mut file = match OpenOptions::new()
            .mode(0o600)
            .write(true)
            .create_new(true)
            .open(&temp)
        {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        };
        let result = file
            .write_all(bytes)
            .and_then(|_| file.sync_all())
            .and_then(|_| fs::rename(&temp, path));
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        return result;
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "cannot allocate a temporary library file",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::PrivateDir;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn titles_are_plain_labels_without_bidirectional_or_control_codes() {
        assert_eq!(
            clean_title(" -- help %s.mp4 "),
            Some("-- help %s.mp4".into())
        );
        assert_eq!(clean_title("A\n\u{202e}B"), Some("AB".into()));
        assert_eq!(clean_title(" \u{200e} "), None);
    }

    #[test]
    fn project_paths_deduplicate_and_settings_restore_independently() {
        let dir = PrivateDir::new().unwrap();
        let file = dir.path().join("cfg/library.json");
        let workshop = dir.path().join("project");
        fs::create_dir(&workshop).unwrap();
        let video = workshop.join("motion.webm");
        fs::write(&video, b"sample stub").unwrap();
        let manifest = workshop.join("project.json");
        fs::write(
            &manifest,
            r#"{"type":"video","file":"motion.webm","title":"Example loop"}"#,
        )
        .unwrap();
        let second = dir.path().join("second.html");
        fs::write(&second, "<!doctype html>").unwrap();

        let mut library = Library::load_at(file.clone()).unwrap();
        assert_eq!(library.selected(), DEMO_ID);
        let id = library.import(&workshop).unwrap();
        assert_eq!(library.import(&manifest).unwrap(), id);
        let redirect = dir.path().join("alias");
        symlink(&workshop, &redirect).unwrap();
        assert_eq!(library.import(&redirect).unwrap(), id);
        let web = library.import(&second).unwrap();
        assert_ne!(id, web);
        assert_eq!(library.entry(id).unwrap().name, "Example loop");
        assert!(library.select(id));
        let customized = Preferences {
            fit: Fit::Contain,
            audio: true,
            volume: 31,
            speed: 125,
            loop_video: false,
            monitor: Some("DP-1".into()),
            software: true,
        };
        library.set_preferences(id, customized.clone()).unwrap();
        let demo = Preferences {
            speed: 80,
            ..Preferences::default()
        };
        library.set_preferences(DEMO_ID, demo.clone()).unwrap();
        library.save().unwrap();
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(file.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 2); // index + advisory lock

        let mut restored = Library::load_at(file.clone()).unwrap();
        assert_eq!(restored.selected(), id);
        assert_eq!(restored.entry(id).unwrap().resolve().unwrap().file, video);
        assert_eq!(restored.preferences(id), Some(&customized));
        assert_eq!(restored.preferences(web), Some(&Preferences::default()));
        assert_eq!(restored.preferences(DEMO_ID), Some(&demo));
        assert!(restored.remove(id));
        assert!(!restored.remove(DEMO_ID));
        assert_eq!(restored.selected(), DEMO_ID);
        restored.save().unwrap();
        assert!(
            manifest.exists() && video.exists(),
            "removing an entry must not delete local assets"
        );
        let mut restored = Library::load_at(file).unwrap();
        assert!(restored.entry(id).is_none());
        assert!(
            restored.import(&workshop).unwrap() > web,
            "never recycle an entry ID"
        );
    }

    #[test]
    fn malformed_or_out_of_scope_manifests_never_enter_the_library() {
        let dir = PrivateDir::new().unwrap();
        let workshop = dir.path().join("project");
        fs::create_dir(&workshop).unwrap();
        let manifest = workshop.join("project.json");
        let mut library = Library::temporary();
        fs::write(&manifest, r#"{"type":"video","file":"../external.webm"}"#).unwrap();
        assert!(library.import(&workshop).is_err());
        fs::write(&manifest, r#"{"type":"scene","file":"scene.json"}"#).unwrap();
        assert!(library.import(&workshop).is_err());
        fs::write(&manifest, "not json").unwrap();
        assert!(library.import(&workshop).is_err());
        assert!(library
            .import(Path::new("https://host.invalid/clip.webm"))
            .is_err());
        assert!(library.entries().is_empty());
    }

    #[test]
    fn missing_paths_and_changed_media_are_not_silently_restored() {
        let dir = PrivateDir::new().unwrap();
        let index = dir.path().join("library.json");
        let p = dir.path().join("p");
        fs::create_dir(&p).unwrap();
        fs::write(p.join("a.mp4"), b"fixture").unwrap();
        fs::write(p.join("b.html"), b"fixture").unwrap();
        let manifest = p.join("project.json");
        fs::write(&manifest, r#"{"type":"video","file":"a.mp4"}"#).unwrap();
        let mut library = Library::load_at(index.clone()).unwrap();
        let id = library.import(&p).unwrap();
        assert!(library.select(id));
        library.save().unwrap();
        fs::remove_file(p.join("a.mp4")).unwrap();
        let mut library = Library::load_at(index).unwrap();
        assert_eq!(library.selected(), id);
        assert!(library.entry(id).unwrap().resolve().is_err());
        fs::write(&manifest, r#"{"type":"web","file":"b.html"}"#).unwrap();
        assert!(library
            .entry(id)
            .unwrap()
            .resolve()
            .unwrap_err()
            .contains("changed wallpaper type"));
        assert!(library.import(&p).is_err());
        assert!(library.remove(id));
    }

    #[test]
    fn missing_or_untrusted_preferences_cannot_shutdown_or_execute_media() {
        let dir = PrivateDir::new().unwrap();
        let index = dir.path().join("library.json");
        let source = dir.path().join("page.html");
        fs::write(&source, "<!doctype html>").unwrap();
        let document = json!({"version":1,"selected":1,"entries":[{
            "id":1,"source":source,"kind":"web","name":"Seaside",
            "preferences":{"trust_web":true,"trusted":true,"speed":9999,"volume":-1,"monitor":"bad\nname"}
        }]});
        fs::write(&index, serde_json::to_vec(&document).unwrap()).unwrap();
        let mut library = Library::load_at(index.clone()).unwrap();
        assert_eq!(library.selected(), 1);
        assert_eq!(library.preferences(1), Some(&Preferences::default()));
        assert_eq!(library.entry(1).unwrap().resolve().unwrap().kind, Kind::Web);
        library.save().unwrap();
        assert!(
            !fs::read_to_string(index).unwrap().contains("trust"),
            "web trust never persists"
        );
    }

    #[test]
    fn corrupt_or_newer_indexes_are_never_overwritten() {
        let dir = PrivateDir::new().unwrap();
        let index = dir.path().join("library.json");
        for input in [
            "broken",
            r#"{"version":2,"entries":[]}"#,
            r#"{"version":1,"entries":[{}]}"#,
        ] {
            fs::write(&index, input).unwrap();
            assert!(Library::load_at(index.clone()).is_err());
            assert_eq!(fs::read_to_string(&index).unwrap(), input);
        }
        let actual = dir.path().join("unrelated-file");
        fs::write(&actual, "unrelated").unwrap();
        fs::remove_file(&index).unwrap();
        symlink(&actual, &index).unwrap();
        assert!(Library::load_at(index.clone()).is_err());
        assert_eq!(fs::read_to_string(actual).unwrap(), "unrelated");
    }

    #[test]
    fn competing_writers_do_not_drop_each_others_edits() {
        let dir = PrivateDir::new().unwrap();
        let index = dir.path().join("library.json");
        let mut first = Library::load_at(index.clone()).unwrap();
        let mut stale = Library::load_at(index.clone()).unwrap();
        first
            .set_preferences(
                DEMO_ID,
                Preferences {
                    speed: 73,
                    ..Preferences::default()
                },
            )
            .unwrap();
        first.save().unwrap();
        stale
            .set_preferences(
                DEMO_ID,
                Preferences {
                    speed: 82,
                    ..Preferences::default()
                },
            )
            .unwrap();
        assert!(stale.save().unwrap_err().contains("another window"));
        assert_eq!(
            Library::load_at(index)
                .unwrap()
                .preferences(DEMO_ID)
                .unwrap()
                .speed,
            73
        );
    }

    #[test]
    fn round_trips_non_utf8_filename_without_loss() {
        let dir = PrivateDir::new().unwrap();
        let index = dir.path().join("library.json");
        let name = OsString::from_vec(b"clip-\xff.mp4".to_vec());
        let video = dir.path().join(name);
        fs::write(&video, b"fixture").unwrap();
        let mut library = Library::load_at(index.clone()).unwrap();
        let id = library.import(&video).unwrap();
        library.save().unwrap();
        let library = Library::load_at(index).unwrap();
        assert_eq!(library.entry(id).unwrap().resolve().unwrap().file, video);
    }
}
