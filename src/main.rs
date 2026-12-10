#![cfg(target_os = "linux")]
mod gui;
mod library;
mod media;
mod runtime;
mod session;
mod wayland;
mod wayland_host;
#[cfg(feature = "web")]
mod web;
#[cfg(feature = "web")]
mod web_host;
mod x11;

use std::{ffi::OsString, path::PathBuf, process::ExitCode};
type Result<T> = std::result::Result<T, String>;

const HELP: &str = "Livewall — independent local wallpaper player for Linux

Usage:
  livewall gui
  livewall --font-license
  livewall play PATH [--backend auto|x11|wayland] [--display DISPLAY] [--monitor OUTPUT]
                     [--software] [--experimental-web-layer]
                     [--fit cover|contain] [--managed] [--audio] [--once] [--json] [--trust-web]
                     [--volume 0..100] [--speed-percent 25..400]
  livewall preview PATH [--backend auto|x11|wayland] [--display DISPLAY] [--software]
                        [--audio] [--once] [--json] [--trust-web] [--fit cover|contain]
                        [--volume 0..100] [--speed-percent 25..400]
  livewall inspect PATH
  livewall scan ITEMS_DIRECTORY
  livewall monitors [--backend auto|x11|wayland] [--display DISPLAY]
  livewall doctor [--backend auto|x11|wayland] [--display DISPLAY] [--json]

PATH is a local video, a trusted local HTML entry, or a matching project.json / directory.
Video loops muted by default. Ctrl-C or SIGTERM stops playback.
Use --trust-web only for HTML/CSS/JavaScript you trust. No external URLs or remote scripts.
";

fn utf8(value: Option<OsString>, flag: &str) -> Result<String> {
    value
        .ok_or_else(|| format!("{flag} requires a value."))?
        .into_string()
        .map_err(|_| format!("{flag} requires a valid UTF-8 value."))
}
fn exact_path<I: Iterator<Item = OsString>>(mut args: I, action: &str) -> Result<PathBuf> {
    let path = PathBuf::from(
        args.next()
            .ok_or_else(|| format!("{action} requires a path."))?,
    );
    if args.next().is_some() {
        return Err(format!("{action} takes exactly one path."));
    }
    Ok(path)
}
fn percentage(input: String, min: u16, max: u16, flag: &str) -> Result<u16> {
    input
        .parse::<u16>()
        .ok()
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(|| format!("{flag} requires a whole number between {min} and {max}."))
}

fn playback<I: Iterator<Item = OsString>>(mut args: I, preview: bool) -> Result<()> {
    let mut options = runtime::Options {
        preview,
        ..Default::default()
    };
    let mut path = None;
    let mut display = None;
    let mut backend = session::Choice::Auto;
    let mut experimental_web_layer = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--") => {
                let value = args.next().ok_or("Missing path after --.")?;
                if path.replace(PathBuf::from(value)).is_some() || args.next().is_some() {
                    return Err("Give exactly one media path.".into());
                }
                break;
            }
            Some("--display") => display = Some(utf8(args.next(), "--display")?),
            Some("--backend") => {
                backend = session::Choice::parse(&utf8(args.next(), "--backend")?)?
            }
            Some("--experimental-web-layer") if !preview => experimental_web_layer = true,
            Some("--monitor") if !preview => {
                options.monitor = Some(utf8(args.next(), "--monitor")?)
            }
            Some("--software") => options.software = true,
            Some("--managed") if !preview => options.managed = true,
            Some("--audio") => options.audio = true,
            Some("--volume") => {
                options.volume =
                    Some(percentage(utf8(args.next(), "--volume")?, 0, 100, "--volume")? as u8);
            }
            Some("--speed-percent") => {
                options.speed_percent = Some(percentage(
                    utf8(args.next(), "--speed-percent")?,
                    25,
                    400,
                    "--speed-percent",
                )?);
            }
            Some("--trust-web") => options.trust_web = true,
            Some("--once") => options.once = true,
            Some("--json") => options.json = true,
            Some("--fit") => {
                options.contain = match utf8(args.next(), "--fit")?.as_str() {
                    "cover" => false,
                    "contain" => true,
                    _ => return Err("--fit must be cover or contain.".into()),
                }
            }
            Some("-h" | "--help") => {
                print!("{HELP}");
                return Ok(());
            }
            Some(s) if s.starts_with('-') => {
                return Err(format!(
                    "Unknown option {s:?}; use -- before a path starting with '-'."
                ))
            }
            _ => {
                if path.replace(PathBuf::from(arg)).is_some() {
                    return Err("Give exactly one media path.".into());
                }
            }
        }
    }
    let m = media::resolve(&path.ok_or("Give a local media path.")?)?;
    if m.kind == media::Kind::Web && !options.trust_web {
        return Err(
            "HTML can run JavaScript. Pass --trust-web only for a local project you trust.".into(),
        );
    }
    let selected = session::choose(backend, display)?;
    if selected == session::Session::Headless {
        return Err("No graphical session found. Run LiveWall inside X11 or Wayland.".into());
    }
    match m.kind {
        media::Kind::Video => {
            if experimental_web_layer {
                return Err(
                    "--experimental-web-layer is only for trusted native Wayland HTML.".into(),
                );
            }
            match selected {
                session::Session::X11(display) => runtime::run(&m, &options, display),
                session::Session::Wayland => wayland_host::video(&m, &options),
                session::Session::Headless => unreachable!(),
            }
        }
        media::Kind::Web => {
            if options.audio
                || options.once
                || options.contain
                || options.software
                || options.volume.is_some()
                || options.speed_percent.is_some()
            {
                return Err("The --audio, --volume, --speed-percent, --once, --software and --fit contain options apply to video only.".into());
            }
            #[cfg(feature = "web")]
            {
                if preview {
                    return web::preview(&m.file, selected, options.json);
                }
                match selected {
                    session::Session::X11(display) => {
                        if experimental_web_layer {
                            return Err("--experimental-web-layer is Wayland-only.".into());
                        }
                        web_host::run(&m, &options, display)
                    }
                    session::Session::Wayland => {
                        if !experimental_web_layer {
                            return Err("Wayland HTML is experimental; pass --experimental-web-layer in addition to --trust-web.".into());
                        }
                        wayland_host::html(&m, &options)
                    }
                    session::Session::Headless => unreachable!(),
                }
            }
            #[cfg(not(feature = "web"))]
            {
                Err("This build does not include the native WebKitGTK backend.".into())
            }
        }
    }
}

fn cli() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let Some(command) = args.next() else {
        print!("{HELP}");
        return Ok(());
    };
    match command.to_str() {
        Some("gui") if args.next().is_none() => gui::run(),
        Some("gui") => {
            Err("The graphical app takes no arguments. Choose a wallpaper in its window.".into())
        }
        Some("play") => playback(args, false),
        Some("preview") => playback(args, true),
        Some("inspect") => {
            let m = media::resolve(&exact_path(args, "inspect")?)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&m.json()).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        Some("scan") => {
            let value = media::scan(&exact_path(args, "scan")?)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        #[cfg(feature = "web")]
        Some("__web") => web_host::internal(args),
        #[cfg(feature = "web")]
        Some("__web-wayland") => wayland_host::internal(args),
        Some("doctor") => {
            let mut choice = session::Choice::Auto;
            let mut display = None;
            let mut json_mode = false;
            while let Some(arg) = args.next() {
                match arg.to_str() {
                    Some("--backend") => {
                        choice = session::Choice::parse(&utf8(args.next(), "--backend")?)?
                    }
                    Some("--display") => display = Some(utf8(args.next(), "--display")?),
                    Some("--json") => json_mode = true,
                    _ => return Err("doctor accepts --backend, --display and --json.".into()),
                }
            }
            let report = session::inspect_session(session::choose(choice, display)?);
            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Session: {}",
                    report["session"].as_str().unwrap_or("unknown")
                );
                println!("{}", report["hint"].as_str().unwrap_or(""));
                if let Some(e) = report["error"].as_str() {
                    println!("Detail: {e}");
                }
                println!("Run livewall doctor --json for capabilities and installed backends.");
            }
            Ok(())
        }
        Some("monitors") => {
            let mut backend = session::Choice::Auto;
            let mut display = None;
            while let Some(arg) = args.next() {
                match arg.to_str() {
                    Some("--backend") => {
                        backend = session::Choice::parse(&utf8(args.next(), "--backend")?)?
                    }
                    Some("--display") => display = Some(utf8(args.next(), "--display")?),
                    _ => return Err("monitors accepts --backend and --display.".into()),
                }
            }
            match session::choose(backend, display)? {
                session::Session::X11(name) => {
                    for (output, area) in x11::monitors(&name)? {
                        println!("{output}\t{}", area.json());
                    }
                }
                session::Session::Wayland => {
                    for (id, output) in wayland::probe()?.outputs {
                        println!(
                            "{}\t{}",
                            output
                                .name
                                .clone()
                                .unwrap_or_else(|| format!("[unnamed output {id}]")),
                            output.json()
                        );
                    }
                }
                session::Session::Headless => return Err("No graphical session found.".into()),
            }
            Ok(())
        }
        Some("-h" | "--help" | "help") => {
            print!("{HELP}");
            Ok(())
        }
        Some("--font-license") if args.next().is_none() => {
            print!("{}", include_str!("gui/fonts/OFL-Manrope.txt"));
            Ok(())
        }
        Some("-V" | "--version") => {
            println!("livewall {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => Err(format!(
            "Unknown command {:?}; see livewall --help.",
            command
        )),
    }
}
fn main() -> ExitCode {
    match cli() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("livewall: {e}");
            ExitCode::FAILURE
        }
    }
}
