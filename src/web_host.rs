//! Parent-side lifecycle for the trusted local GTK/WebKit renderer.
use crate::{
    media::Media,
    runtime::{self, ChildOwner, Options},
    x11::Desktop,
};
use serde_json::json;
use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, String>;

pub fn run(media: &Media, options: &Options, display: String) -> Result<()> {
    runtime::install_signals();
    let mut desktop = Desktop::new(display.clone())?;
    let area = desktop.area_for(options.monitor.as_deref())?;
    let window = desktop.show(area, options.managed)? as u64;
    let exe =
        std::env::current_exe().map_err(|e| format!("Cannot locate Livewall executable: {e}"))?;
    let mut cmd = Command::new(exe);
    cmd.args(["__web", "--trust-web"])
        .arg(&media.file)
        .args([
            window.to_string(),
            area.width.to_string(),
            area.height.to_string(),
        ])
        .env("DISPLAY", &display)
        .env("GDK_BACKEND", "x11")
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    let mut child = ChildOwner::launch(cmd)?;
    let ready = Arc::new(AtomicBool::new(false));
    if let Some(pipe) = child.0.stdout.take() {
        let flag = ready.clone();
        thread::spawn(move || {
            for line in BufReader::new(pipe)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if line.trim() == "LIVEWALL-WEB-READY" {
                    flag.store(true, Ordering::Relaxed);
                }
            }
        });
    }
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        if runtime::stopping() {
            return Ok(());
        }
        if let Some(status) = child.0.try_wait().map_err(|e| e.to_string())? {
            return Err(format!(
                "Native WebKit renderer exited before embedding ({status})."
            ));
        }
        if desktop.has_player_window() && ready.load(Ordering::Relaxed) {
            break;
        }
        if Instant::now() >= deadline {
            return Err("Native WebKit renderer did not finish loading within 12 seconds.".into());
        }
        thread::sleep(Duration::from_millis(50));
    }
    if options.json {
        let info = json!({"state":"playing","backend":"webkitgtk","file":media.file.to_string_lossy(),
            "display":display,"window":window,"renderer_pid":child.0.id(),"ipc":null,
            "readiness":"webkit-load-and-x11-child","preview":false,"geometry":area.json()});
        writeln!(std::io::stdout().lock(), "{info}")
            .map_err(|e| format!("Could not write status: {e}"))?;
    } else {
        eprintln!(
            "Livewall: rendering {} (Ctrl-C to stop)",
            media.file.display()
        );
    }
    let mut updated = Instant::now();
    loop {
        if runtime::stopping() {
            return Ok(());
        }
        if let Some(status) = child.0.try_wait().map_err(|e| e.to_string())? {
            return if status.success() {
                Ok(())
            } else {
                Err(format!("WebKit renderer stopped ({status})."))
            };
        }
        if updated.elapsed() >= Duration::from_secs(1) {
            let area = desktop.area_for(options.monitor.as_deref())?;
            desktop.resize(area);
            updated = Instant::now();
        }
        thread::sleep(Duration::from_millis(50));
    }
}

pub fn internal(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    if !args.next().is_some_and(|s| s == "--trust-web") {
        return Err("Internal renderer requires --trust-web.".into());
    }
    let path = PathBuf::from(args.next().ok_or("Missing entry path.")?);
    let media = crate::media::resolve(&path)?;
    if media.kind != crate::media::Kind::Web {
        return Err("Renderer needs a local HTML entry.".into());
    }
    fn number(args: &mut impl Iterator<Item = OsString>) -> Result<u64> {
        args.next()
            .and_then(|s| s.to_str()?.parse().ok())
            .ok_or("Invalid embed geometry.".into())
    }
    let window = number(&mut args)?;
    let width = number(&mut args)?;
    let height = number(&mut args)?;
    if window == 0
        || width == 0
        || height == 0
        || width > 65535
        || height > 65535
        || args.next().is_some()
    {
        return Err("Invalid renderer parent or geometry.".into());
    }
    crate::web::run(&media.file, window, width as u32, height as u32)
}
