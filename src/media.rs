use serde_json::{json, Value};
use std::{
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
};

type Result<T> = std::result::Result<T, String>;
const LIMIT: u64 = 256 * 1024;
const EXTENSIONS: &[&str] = &["mp4", "m4v", "mov", "webm", "mkv", "avi", "ogv", "gif"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Video,
    Web,
}
impl Kind {
    fn text(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Web => "web",
        }
    }
}

#[derive(Debug)]
pub struct Media {
    pub kind: Kind,
    pub file: PathBuf,
    pub manifest: Option<PathBuf>,
    pub title: Option<String>,
}

impl Media {
    pub fn json(&self) -> Value {
        json!({
            "type": self.kind.text(), "file": self.file.to_string_lossy(),
            "trusted_launch_required": self.kind==Kind::Web,
            "manifest": self.manifest.as_ref().map(|p| p.to_string_lossy()), "title": self.title
        })
    }
}

fn local(path: &Path) -> Result<()> {
    let s = path.to_string_lossy();
    if s.contains("://") || s.starts_with("//") || s.starts_with("\\\\") {
        Err("Use a local file or directory, not a URL or network path.".into())
    } else {
        Ok(())
    }
}

fn canonical(path: &Path) -> Result<PathBuf> {
    path.canonicalize()
        .map_err(|err| format!("Cannot open {}: {err}", path.display()))
}

fn regular(path: &Path) -> Result<()> {
    if path.is_file() {
        Ok(())
    } else {
        Err(format!("Expected a regular local file: {}", path.display()))
    }
}

fn file_kind(path: &Path) -> Result<Kind> {
    regular(path)?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)) {
        Ok(Kind::Video)
    } else if ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm") {
        Ok(Kind::Web)
    } else {
        Err(
            "Unsupported file type. Use a local video, HTML entry point, or matching project.json."
                .into(),
        )
    }
}

fn project(lexical: &Path) -> Result<Media> {
    let base = canonical(
        lexical
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    let manifest = canonical(lexical)?;
    if !manifest.starts_with(&base) {
        return Err("Manifest symlink leaves the project directory.".into());
    }
    regular(&manifest)?;
    let mut data = Vec::new();
    File::open(&manifest)
        .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut data))
        .map_err(|e| format!("Cannot read {}: {e}", manifest.display()))?;
    if data.len() as u64 > LIMIT {
        return Err("Manifest exceeds the 256 KiB limit.".into());
    }
    let obj: Value =
        serde_json::from_slice(data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data))
            .map_err(|e| format!("Invalid project.json: {e}"))?;
    let kind=match obj.get("type").and_then(Value::as_str) {
        Some("video")=>Kind::Video,
        Some("web")=>Kind::Web,
        _=>return Err("Only type=video and type=web manifests are supported; scenes and applications are not executed.".into()),
    };
    let raw = obj
        .get("file")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && !s.contains(':') && !s.contains('\0'))
        .ok_or("Manifest needs a relative local file entry.")?
        .replace('\\', "/");
    let rel = Path::new(&raw);
    if rel.is_absolute()
        || rel
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
    {
        return Err("Manifest media must stay in the project directory.".into());
    }
    let media = canonical(&base.join(rel))?;
    if !media.starts_with(&base) {
        return Err("Manifest media symlink escapes the project directory.".into());
    }
    if file_kind(&media)? != kind {
        return Err("Manifest type and entry extension do not match.".into());
    }
    Ok(Media {
        kind,
        file: media,
        manifest: Some(manifest),
        title: obj.get("title").and_then(Value::as_str).map(str::to_owned),
    })
}

pub fn resolve(path: &Path) -> Result<Media> {
    local(path)?;
    if path.file_name().is_some_and(|n| n == "project.json") {
        return project(path);
    }
    let file = canonical(path)?;
    if file.is_dir() {
        return project(&file.join("project.json"));
    }
    let kind = file_kind(&file)?;
    Ok(Media {
        kind,
        file,
        manifest: None,
        title: None,
    })
}

pub fn scan(path: &Path) -> Result<Value> {
    local(path)?;
    let root = canonical(path)?;
    let mut entries: Vec<_> = root
        .read_dir()
        .map_err(|e| format!("Cannot list {}: {e}", root.display()))?
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(|e| format!("Cannot enumerate {}: {e}", root.display()))?;
    entries.sort_by_key(|e| e.file_name());
    let mut items = Vec::new();
    for entry in entries {
        if !entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            continue;
        }
        let p = entry.path().join("project.json");
        if !p.is_file() {
            continue;
        }
        let name = entry.file_name();
        match project(&p) {
            Ok(media) => {
                let mut item = media.json();
                item["item"] = json!(name.to_string_lossy());
                item["playable"] = json!(true);
                items.push(item);
            }
            Err(reason) => {
                items.push(json!({"item":name.to_string_lossy(),"playable":false,"reason":reason}))
            }
        }
    }
    Ok(json!(items))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::PrivateDir;
    use std::{fs, os::unix::fs::symlink};
    #[test]
    fn a_local_html_bundle_is_inspectable_but_requires_trust_to_run() {
        let fixture = PrivateDir::new().unwrap();
        let page = fixture.path().join("index.html");
        let doc = fixture.path().join("project.json");
        fs::write(&page, b"<!doctype html><title>Local</title>").unwrap();
        fs::write(&doc, r#"{"type":"web","file":"index.html"}"#).unwrap();
        let web = resolve(fixture.path()).unwrap();
        assert_eq!(web.kind, Kind::Web);
        assert_eq!(web.file, page);
        assert_eq!(web.json()["trusted_launch_required"], true);
        fs::write(&doc, r#"{"type":"video","file":"index.html"}"#).unwrap();
        assert!(resolve(fixture.path()).is_err());
    }
    #[test]
    fn manifests_are_confined_to_the_local_item() {
        let fixture = PrivateDir::new().unwrap();
        let base = fixture.path();
        let item = base.join("item");
        fs::create_dir(&item).unwrap();
        let local = item.join("space name.webm");
        fs::write(&local, b"synthetic").unwrap();
        let doc = item.join("project.json");
        fs::write(
            &doc,
            r#"{"type":"video","file":"space name.webm","title":"Test"}"#,
        )
        .unwrap();
        assert_eq!(resolve(&item).unwrap().file, local);
        fs::write(base.join("elsewhere.mp4"), b"synthetic").unwrap();
        symlink(base.join("elsewhere.mp4"), item.join("link.mp4")).unwrap();
        for raw in [
            "../elsewhere.mp4",
            "link.mp4",
            "https://example.test/z.mp4",
            "C:\\outside.mp4",
            "/tmp/demo.mp4",
        ] {
            fs::write(&doc, json!({"type":"video","file":raw}).to_string()).unwrap();
            assert!(resolve(&doc).is_err(), "{raw}");
        }
        for variant in ["web", "scene", "application"] {
            fs::write(
                &doc,
                json!({"type":variant,"file":"space name.webm"}).to_string(),
            )
            .unwrap();
            assert!(resolve(&doc).is_err(), "{variant}");
        }
        assert!(resolve(Path::new("https://example.test/item.mp4")).is_err());
    }
}
