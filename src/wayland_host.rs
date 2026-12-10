//! Own a native Wayland renderer without owning or reconfiguring the desktop.
use crate::{
    media::Media,
    runtime::{self, ChildOwner, Options, PrivateDir},
    session, wayland,
};
use serde_json::{json, Value};
use std::{
    ffi::OsString,
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, String>;
#[cfg(feature = "web")]
const WEB_READY: &str = "LIVEWALL-WEB-READY";

fn mount_wayland(cmd: &mut Command) -> Result<()> {
    // A read-only probe and renderer must never share an inherited Wayland fd.
    cmd.env("WAYLAND_DISPLAY", wayland::socket_path()?)
        .env_remove("WAYLAND_SOCKET");
    Ok(())
}

fn video_target<'a>(options: &'a Options, caps: &wayland::Capabilities) -> Result<&'a str> {
    if options.managed {
        return Err("--managed is an X11-only option.".into());
    }
    if options.software {
        return Err("mpvpaper uses its own compositor renderer. --software is available for ordinary Wayland video previews only.".into());
    }
    caps.mpvpaper_protocol().map_err(|reason| {
        format!("{reason} Try livewall preview or use the desktop's native wallpaper tools.")
    })?;
    if let Some(requested) = options.monitor.as_deref() {
        if requested == "ALL"
            || requested.starts_with('-')
            || !caps
                .outputs
                .values()
                .any(|o| o.name.as_deref() == Some(requested))
        {
            let names = caps
                .outputs
                .values()
                .filter_map(|o| o.name.as_deref())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!("Unknown named Wayland output {requested:?}. Available: {}. Omit --monitor to use all outputs.",if names.is_empty(){"none reported"}else{&names}));
        }
        Ok(requested)
    } else {
        Ok("ALL")
    }
}

fn helper_arguments(target: &str, path: &Path) -> Vec<OsString> {
    // No -o: mpvpaper uses a non-private temporary config to parse that flag.
    // Never pass manifest values through options or shell interpolation.
    vec![
        OsString::from("--"),
        OsString::from(target),
        path.as_os_str().to_owned(),
    ]
}

fn player_config(opt: &Options, socket: &Path) -> String {
    let mut lines = vec![
        "load-scripts=no",
        "ytdl=no",
        "osc=no",
        "input-default-bindings=no",
        "input-terminal=no",
        "autoload-files=no",
        "access-references=no",
        "load-unsafe-playlists=no",
        "demuxer=lavf",
        "demuxer-lavf-o=protocol_whitelist=file",
        "stop-screensaver=no",
        "terminal=yes",
        "resume-playback=no",
        "save-position-on-quit=no",
        "term-playing-msg=LIVEWALL-PLAYBACK-READY",
        if opt.once {
            "loop-file=no"
        } else {
            "loop-file=inf"
        },
        if opt.contain {
            "panscan=0"
        } else {
            "panscan=1"
        },
    ];
    if !opt.audio {
        lines.push("audio=no");
    }
    let mut settings = lines.join("\n");
    if let Some(volume) = opt.volume {
        settings.push_str(&format!("\nvolume={volume}"));
    }
    if let Some(speed) = opt.speed_percent {
        settings.push_str(&format!("\nspeed={}", runtime::speed_multiplier(speed)));
    }
    // 'socket' is an application-generated absolute pathname in a mode-0700
    // directory; no content from the media or its manifest is interpolated.
    format!("{}\ninput-ipc-server={}\n", settings, socket.display())
}

fn own_marked(mut cmd: Command, marker: &'static str) -> Result<(ChildOwner, Arc<AtomicBool>)> {
    mount_wayland(&mut cmd)?;
    cmd.stdin(Stdio::null()).stdout(Stdio::piped());
    let mut child = ChildOwner::launch(cmd)?;
    let flag = Arc::new(AtomicBool::new(false));
    if let Some(pipe) = child.0.stdout.take() {
        let seen = flag.clone();
        thread::spawn(move || {
            for line in BufReader::new(pipe)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if line.trim() == marker {
                    seen.store(true, Ordering::Relaxed);
                }
            }
        });
    }
    Ok((child, flag))
}

fn remaining(child: &mut ChildOwner) -> Result<()> {
    while !runtime::stopping() {
        if let Some(code) = child.0.try_wait().map_err(|e| e.to_string())? {
            return if code.success() {
                Ok(())
            } else {
                Err(format!("Native renderer stopped ({code})."))
            };
        }
        thread::sleep(Duration::from_millis(55));
    }
    Ok(())
}

fn output(doc: Value) -> Result<()> {
    writeln!(std::io::stdout().lock(), "{doc}")
        .map_err(|err| format!("Could not write status: {err}"))
}

pub fn video(media: &Media, opt: &Options) -> Result<()> {
    let caps = wayland::probe()?;
    let target = if opt.preview {
        None
    } else {
        Some(video_target(opt, &caps)?)
    };
    let dir = PrivateDir::new()?;
    let ip = dir.path().join("player.sock");
    let (mut cmd, backend) = if opt.preview {
        if !session::executable("mpv") {
            return Err("Install mpv for native Wayland preview.".into());
        }
        let mut args = runtime::player_args(media, opt, None, &ip);
        for arg in &mut args {
            if arg == "--vo=x11" {
                *arg = "--vo=wlshm".into();
            }
            if arg == "--gpu-context=x11egl" {
                *arg = "--gpu-context=wayland".into();
            }
        }
        args.retain(|arg| arg != "--x11-bypass-compositor=never");
        let mut c = Command::new("mpv");
        c.args(args);
        (c, "mpv-wayland-preview")
    } else {
        if !session::executable("mpvpaper") {
            return Err("The compositor supports layer-shell, but mpvpaper was not found. Install mpvpaper separately, or use livewall preview.".into());
        }
        fs::write(dir.path().join("mpv.conf"), player_config(opt, &ip))
            .map_err(|e| format!("Cannot write private mpv settings: {e}"))?;
        let mut c = Command::new("mpvpaper");
        c.args(helper_arguments(target.unwrap(), &media.file))
            .env("MPV_HOME", dir.path())
            .env("XDG_CONFIG_HOME", dir.path())
            .env("XDG_CACHE_HOME", dir.path())
            .env("XDG_STATE_HOME", dir.path());
        (c, "mpvpaper")
    };
    // A stock Wayland preview does not create an X11 wallpaper host.
    cmd.env_remove("DISPLAY");
    runtime::install_signals();
    let (mut child, marked) = own_marked(cmd, "LIVEWALL-PLAYBACK-READY")?;
    let start = Instant::now();
    let readiness = loop {
        if runtime::stopping() {
            return Ok(());
        }
        if let Some(status) = child.0.try_wait().map_err(|e| e.to_string())? {
            return Err(format!(
                "{backend} exited before the startup check ({status})."
            ));
        }
        if runtime::property(&ip, "video-params").is_ok_and(|value| value.is_object()) {
            break "mpv-video-params";
        }
        if marked.load(Ordering::Relaxed) {
            break "mpv-playback-log";
        }
        // A verified protocol and an owned live helper are a usable launch;
        // neither proves frames were painted. Never label it "playing".
        if !opt.preview && start.elapsed() >= Duration::from_secs(2) {
            break "owned-layer-shell-helper";
        }
        if start.elapsed() >= Duration::from_secs(10) {
            return Err("Wayland preview did not report video readiness within 10 seconds.".into());
        }
        thread::sleep(Duration::from_millis(60));
    };
    if opt.json {
        output(
            json!({"state":if readiness=="owned-layer-shell-helper"{"running"}else{"playing"},
            "backend":backend,"session":"wayland","file":media.file.to_string_lossy(),"output":target,
            "window":null,"player_pid":child.0.id(),"preview":opt.preview,"readiness":readiness,
            "ipc":ip.exists().then(||ip.to_string_lossy())}),
        )?;
    } else if readiness == "owned-layer-shell-helper" {
        eprintln!("LiveWall: mpvpaper started on {} (playback not independently confirmed; Ctrl-C to stop)",target.unwrap_or("Wayland"));
    } else {
        eprintln!("LiveWall: {backend} reported playback (Ctrl-C to stop)");
    }
    remaining(&mut child)
}

#[cfg(feature = "web")]
pub fn html(media: &Media, opt: &Options) -> Result<()> {
    let caps = wayland::probe()?;
    if caps.layer_shell_version.is_none() {
        return Err("This compositor does not expose the native layer-shell needed for Wayland HTML wallpaper.".into());
    }
    if opt.managed || opt.monitor.is_some() {
        return Err("Experimental Wayland HTML supports compositor-chosen output only; omit --monitor and --managed.".into());
    }
    let exe =
        std::env::current_exe().map_err(|e| format!("Cannot locate LiveWall executable: {e}"))?;
    let mut cmd = Command::new(exe);
    cmd.args(["__web-wayland", "--trust-web"])
        .arg(&media.file)
        .env("GDK_BACKEND", "wayland")
        .env_remove("DISPLAY");
    runtime::install_signals();
    let (mut child, marked) = own_marked(cmd, WEB_READY)?;
    let start = Instant::now();
    loop {
        if runtime::stopping() {
            return Ok(());
        }
        if let Some(code) = child.0.try_wait().map_err(|e| e.to_string())? {
            return Err(format!(
                "Native Wayland WebKit renderer exited before loading ({code})."
            ));
        }
        if marked.load(Ordering::Relaxed) {
            break;
        }
        if start.elapsed() >= Duration::from_secs(12) {
            return Err("Native Wayland HTML did not finish loading within 12 seconds.".into());
        }
        thread::sleep(Duration::from_millis(50));
    }
    if opt.json {
        output(
            json!({"state":"running","backend":"webkitgtk-layer-shell","session":"wayland","experimental":true,
            "file":media.file.to_string_lossy(),"output":null,"window":null,"renderer_pid":child.0.id(),
            "ipc":null,"readiness":"webkit-load","preview":false}),
        )?;
    } else {
        eprintln!("LiveWall: the experimental Wayland HTML renderer loaded the local document (Ctrl-C to stop)");
    }
    remaining(&mut child)
}

#[cfg(feature = "web")]
pub fn internal(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    if !args.next().is_some_and(|s| s == "--trust-web") {
        return Err("Internal renderer requires --trust-web.".into());
    }
    let path = std::path::PathBuf::from(args.next().ok_or("Missing local HTML entry path.")?);
    if args.next().is_some() {
        return Err("Unexpected Wayland renderer argument.".into());
    }
    let media = crate::media::resolve(&path)?;
    if media.kind != crate::media::Kind::Web {
        return Err("Renderer needs a local HTML entry.".into());
    }
    crate::web::run_wayland(&media.file, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn helper_uses_one_literal_path_and_never_option_string_or_fork() {
        let v = helper_arguments("DP-1", Path::new("/tmp/a spaced;literal.mp4"));
        assert_eq!(v, ["--", "DP-1", "/tmp/a spaced;literal.mp4"]);
        let conf = player_config(&Options::default(), Path::new("/tmp/owner/private.sock"));
        assert!(conf.contains("load-scripts=no"));
        assert!(conf.contains("access-references=no"));
        assert!(conf.contains("protocol_whitelist=file"));
        assert!(conf.contains("loop-file=inf"));
    }
    #[test]
    fn video_preferences_are_rendered_as_private_numeric_options() {
        let conf = player_config(
            &Options {
                contain: true,
                once: true,
                audio: true,
                volume: Some(21),
                speed_percent: Some(150),
                ..Options::default()
            },
            Path::new("/tmp/owner/private.sock"),
        );
        for expected in ["volume=21", "speed=1.50", "panscan=0", "loop-file=no"] {
            assert!(conf.lines().any(|line| line == expected));
        }
        assert!(!conf.lines().any(|line| line == "audio=no"));
    }
    #[test]
    fn wayland_named_outputs_and_protocol_checks_are_conservative() {
        let off = wayland::Capabilities::default();
        assert!(video_target(&Options::default(), &off).is_err());
        let mut on = wayland::Capabilities {
            layer_shell_version: Some(4),
            compositor_version: Some(4),
            ..Default::default()
        };
        on.outputs.insert(
            1,
            wayland::Output {
                name: Some("DP-1".into()),
                protocol_version: 4,
                ..Default::default()
            },
        );
        assert_eq!(video_target(&Options::default(), &on).unwrap(), "ALL");
        assert_eq!(
            video_target(
                &Options {
                    monitor: Some("DP-1".into()),
                    ..Default::default()
                },
                &on
            )
            .unwrap(),
            "DP-1"
        );
        assert!(video_target(
            &Options {
                monitor: Some("HDMI-A-1".into()),
                ..Default::default()
            },
            &on
        )
        .is_err());
        assert!(video_target(
            &Options {
                software: true,
                ..Default::default()
            },
            &on
        )
        .is_err());
        on.outputs.insert(
            2,
            wayland::Output {
                protocol_version: 3,
                ..Default::default()
            },
        );
        let error = video_target(
            &Options {
                monitor: Some("DP-1".into()),
                ..Default::default()
            },
            &on,
        )
        .unwrap_err();
        assert!(error.contains("wl_output v4 for every output"));
        assert!(error.contains("livewall preview"));
    }
}
