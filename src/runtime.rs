use crate::{media::Media, x11::Desktop};
use serde_json::{json, Value};
use std::{
    ffi::OsString,
    fs::{self, DirBuilder},
    io::{BufRead, BufReader, Read, Write},
    os::unix::{fs::DirBuilderExt, net::UnixStream, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

type Result<T> = std::result::Result<T, String>;
static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}
pub(crate) fn install_signals() {
    STOP.store(false, Ordering::Relaxed);
    // Only a lock-free atomic is written from a signal handler.
    unsafe {
        libc::signal(libc::SIGINT, stop as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, stop as *const () as libc::sighandler_t);
        libc::signal(libc::SIGHUP, stop as *const () as libc::sighandler_t);
    }
}
pub(crate) fn stopping() -> bool {
    STOP.load(Ordering::Relaxed)
}

pub struct PrivateDir(PathBuf);
impl PrivateDir {
    pub fn new() -> Result<Self> {
        // mpv IPC is unauthenticated; protect it with an atomic mode-0700 mkdir.
        let clock = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        for i in 0..16 {
            let path = PathBuf::from(format!(
                "/tmp/livewall-{}-{clock:x}-{i:x}",
                std::process::id()
            ));
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("Cannot create private runtime directory: {e}")),
            }
        }
        Err("Cannot allocate an unused private runtime directory.".into())
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
pub struct Options {
    pub software: bool,
    pub managed: bool,
    pub once: bool,
    pub audio: bool,
    pub volume: Option<u8>,
    pub speed_percent: Option<u16>,
    pub contain: bool,
    pub json: bool,
    pub preview: bool,
    pub trust_web: bool,
    pub monitor: Option<String>,
}
// Render an integer setting as a locale-independent mpv multiplier.
pub fn speed_multiplier(percent: u16) -> String {
    format!("{}.{:02}", percent / 100, percent % 100)
}

const MARKER: &str = "LIVEWALL-PLAYBACK-READY";

pub fn player_args(m: &Media, opt: &Options, window: Option<u64>, ipc: &Path) -> Vec<OsString> {
    let mut args = vec![
        "--no-config",
        "--load-scripts=no",
        "--ytdl=no",
        "--osc=no",
        "--input-default-bindings=no",
        "--autoload-files=no",
        "--access-references=no",
        "--load-unsafe-playlists=no",
        "--demuxer=lavf",
        "--demuxer-lavf-o=protocol_whitelist=file",
        "--stop-screensaver=no",
        "--input-terminal=no",
        "--cursor-autohide=no",
        "--x11-bypass-compositor=never",
        if opt.once {
            "--loop-file=no"
        } else {
            "--loop-file=inf"
        },
        if opt.contain {
            "--panscan=0"
        } else {
            "--panscan=1"
        },
    ]
    .into_iter()
    .map(OsString::from)
    .collect::<Vec<_>>();
    args.push(format!("--term-playing-msg={MARKER}").into());
    let mut socket = OsString::from("--input-ipc-server=");
    socket.push(ipc.as_os_str());
    args.push(socket);
    if !opt.audio {
        args.push("--no-audio".into());
    }
    if let Some(volume) = opt.volume {
        args.push(format!("--volume={volume}").into());
    }
    if let Some(speed) = opt.speed_percent {
        args.push(format!("--speed={}", speed_multiplier(speed)).into());
    }
    if opt.software {
        args.push("--vo=x11".into());
    } else {
        args.push("--vo=gpu".into());
        args.push("--gpu-context=x11egl".into());
        args.push("--hwdec=auto-safe".into());
    }
    if let Some(w) = window {
        args.push(format!("--wid={w}").into());
    } else {
        args.push("--title=Livewall preview".into());
    }
    // One argument: never shell-expand a user-selected path.
    args.push("--".into());
    args.push(m.file.as_os_str().into());
    args
}

pub(crate) struct ChildOwner(pub Child);
impl ChildOwner {
    pub(crate) fn launch(mut cmd: Command) -> Result<Self> {
        let parent = std::process::id() as libc::pid_t;
        unsafe {
            // These Linux syscalls run before exec, not arbitrary Rust/GTK code.
            cmd.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM, 0, 0, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() != parent {
                    libc::_exit(125);
                }
                Ok(())
            });
        }
        cmd.spawn()
            .map(Self)
            .map_err(|e| format!("Could not start renderer: {e}"))
    }
}
impl Drop for ChildOwner {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_some() {
            return;
        }
        unsafe {
            libc::kill(self.0.id() as libc::pid_t, libc::SIGTERM);
        }
        let end = Instant::now() + Duration::from_millis(750);
        while Instant::now() < end {
            if self.0.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(25));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(crate) fn property(ipc: &Path, key: &str) -> std::io::Result<Value> {
    let mut client = UnixStream::connect(ipc)?;
    client.set_read_timeout(Some(Duration::from_millis(160)))?;
    client.set_write_timeout(Some(Duration::from_millis(160)))?;
    writeln!(
        client,
        "{}",
        json!({"command":["get_property",key],"request_id":1})
    )?;
    let mut input = BufReader::new(client).take(65536);
    for _ in 0..24 {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            break;
        }
        if let Ok(parsed) = serde_json::from_str::<Value>(&line) {
            if parsed.get("request_id").and_then(Value::as_i64) == Some(1)
                && parsed.get("error").and_then(Value::as_str) == Some("success")
            {
                return Ok(parsed["data"].clone());
            }
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "mpv did not return that property",
    ))
}

pub fn run(media: &Media, options: &Options, display: String) -> Result<()> {
    install_signals();
    let runtime = PrivateDir::new()?;
    let socket = runtime.path().join("player.sock");
    let mut desktop = Desktop::new(display.clone())?;
    let area = desktop.area_for(options.monitor.as_deref())?;
    let window = if options.preview {
        None
    } else {
        Some(desktop.show(area, options.managed)? as u64)
    };
    let mut cmd = Command::new("mpv");
    cmd.args(player_args(media, options, window, &socket))
        .env("DISPLAY", &display)
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    let mut player =
        ChildOwner::launch(cmd).map_err(|e| format!("{e}. Install mpv and check PATH."))?;
    let seen = Arc::new(AtomicBool::new(false));
    if let Some(stdout) = player.0.stdout.take() {
        let flag = seen.clone();
        thread::spawn(move || {
            for line in BufReader::new(stdout)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if line.trim() == MARKER {
                    flag.store(true, Ordering::Relaxed);
                }
            }
        });
    }
    let start = Instant::now();
    let ready = loop {
        if stopping() {
            return Ok(());
        }
        if let Some(status) = player.0.try_wait().map_err(|e| e.to_string())? {
            return Err(format!("mpv exited before playback was ready ({status})."));
        }
        if property(&socket, "video-params").is_ok_and(|v| v.is_object())
            && property(&socket, "vo-configured").ok() == Some(Value::Bool(true))
        {
            break "mpv-ipc";
        }
        if start.elapsed() >= Duration::from_millis(350) && !socket.exists() {
            if window.is_some() && desktop.has_player_window() && seen.load(Ordering::Relaxed) {
                break "mpv-playback-and-x11-child";
            }
            if options.preview && seen.load(Ordering::Relaxed) {
                break "mpv-playback";
            }
        }
        if start.elapsed() >= Duration::from_secs(10) {
            return Err("mpv did not configure local video output within 10 seconds.".into());
        }
        thread::sleep(Duration::from_millis(48));
    };
    if options.json {
        let ipc = socket.exists().then(|| socket.to_string_lossy());
        let info = json!({"state":"playing","file":media.file.to_string_lossy(),"display":display,
            "window":window,"player_pid":player.0.id(),"ipc":ipc,"readiness":ready,
            "preview":options.preview,"geometry":area.json()});
        writeln!(std::io::stdout().lock(), "{info}")
            .map_err(|e| format!("Could not write status: {e}"))?;
    } else {
        eprintln!(
            "Livewall: playing {}{} (Ctrl-C to stop)",
            media.file.display(),
            options
                .monitor
                .as_ref()
                .map_or_else(String::new, |m| format!(" on {m}"))
        );
    }
    let mut refreshed = Instant::now();
    loop {
        if stopping() {
            return Ok(());
        }
        if let Some(exit) = player.0.try_wait().map_err(|e| e.to_string())? {
            return if exit.success() {
                Ok(())
            } else {
                Err(format!("mpv stopped ({exit})."))
            };
        }
        if !options.preview && refreshed.elapsed() >= Duration::from_secs(1) {
            let next = desktop.area_for(options.monitor.as_deref())?;
            desktop.resize(next);
            refreshed = Instant::now();
        }
        thread::sleep(Duration::from_millis(50));
    }
    // Drop order stops/reaps mpv before destroying its X11 parent.
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn single_non_option_filename() {
        let m = Media {
            kind: crate::media::Kind::Video,
            file: "/tmp/-bad name; literal.mp4".into(),
            title: None,
            manifest: None,
        };
        let args = player_args(
            &m,
            &Options::default(),
            Some(370),
            Path::new("/tmp/safe/player.sock"),
        );
        assert_eq!(
            &args[args.len() - 2..],
            ["--", "/tmp/-bad name; literal.mp4"]
        );
        for flag in [
            "--wid=370",
            "--no-config",
            "--access-references=no",
            "--load-scripts=no",
            "--demuxer-lavf-o=protocol_whitelist=file",
        ] {
            assert!(args.contains(&OsString::from(flag)));
        }
    }
    #[test]
    fn preferences_map_to_actual_mpv_options() {
        let media = Media {
            kind: crate::media::Kind::Video,
            file: "/tmp/test.mp4".into(),
            title: None,
            manifest: None,
        };
        let opt = Options {
            contain: true,
            once: true,
            audio: true,
            volume: Some(34),
            speed_percent: Some(75),
            ..Options::default()
        };
        let args = player_args(&media, &opt, None, Path::new("/tmp/safe/player.sock"));
        for expected in [
            "--volume=34",
            "--speed=0.75",
            "--loop-file=no",
            "--panscan=0",
        ] {
            assert!(args.iter().any(|arg| arg == expected));
        }
        assert!(!args.iter().any(|arg| arg == "--no-audio"));
        assert_eq!(speed_multiplier(400), "4.00");
    }
    #[test]
    fn private_mode_and_cleanup() {
        use std::os::unix::fs::PermissionsExt;
        let t = PrivateDir::new().unwrap();
        let path = t.path().to_owned();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o700
        );
        drop(t);
        assert!(!path.exists());
    }
}
