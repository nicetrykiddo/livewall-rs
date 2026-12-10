#![cfg(target_os = "linux")]
mod media;
mod runtime;
mod x11;

use std::{ffi::OsString, path::PathBuf, process::ExitCode};
type Result<T> = std::result::Result<T,String>;

const HELP:&str="Livewall — independent local wallpaper player for Linux X11

Usage:
  livewall play PATH [--display DISPLAY] [--monitor OUTPUT] [--software]
                     [--fit cover|contain] [--managed] [--audio] [--once] [--json]
  livewall preview PATH [--display DISPLAY] [--software] [--audio] [--once] [--json]
  livewall inspect PATH
  livewall scan ITEMS_DIRECTORY
  livewall monitors [--display DISPLAY]

PATH is a local video, a project.json with type=video, or a directory that contains one.
Video loops muted by default. Ctrl-C or SIGTERM stops playback.
";

fn utf8(value:Option<OsString>,flag:&str)->Result<String> {
    value.ok_or_else(||format!("{flag} requires a value."))?
        .into_string().map_err(|_|format!("{flag} requires a valid UTF-8 value."))
}
fn exact_path<I:Iterator<Item=OsString>>(mut args:I,action:&str)->Result<PathBuf> {
    let path=PathBuf::from(args.next().ok_or_else(||format!("{action} requires a path."))?);
    if args.next().is_some() {return Err(format!("{action} takes exactly one path."));}
    Ok(path)
}
fn playback<I:Iterator<Item=OsString>>(mut args:I,preview:bool)->Result<()> {
    let mut options=runtime::Options{preview,..Default::default()};
    let mut path=None;let mut display=None;
    while let Some(arg)=args.next() {
        match arg.to_str() {
            Some("--")=>{
                let value=args.next().ok_or("Missing path after --.")?;
                if path.replace(PathBuf::from(value)).is_some() || args.next().is_some() {
                    return Err("Give exactly one media path.".into());
                }
                break;
            },
            Some("--display")=>display=Some(utf8(args.next(),"--display")?),
            Some("--monitor") if !preview=>options.monitor=Some(utf8(args.next(),"--monitor")?),
            Some("--software")=>options.software=true,
            Some("--managed") if !preview=>options.managed=true,
            Some("--audio")=>options.audio=true,
            Some("--once")=>options.once=true,
            Some("--json")=>options.json=true,
            Some("--fit") if !preview=>options.contain=match utf8(args.next(),"--fit")?.as_str(){
                "cover"=>false,"contain"=>true,_=>return Err("--fit must be cover or contain.".into())
            },
            Some("-h"|"--help")=>{print!("{HELP}");return Ok(());},
            Some(s) if s.starts_with('-')=>return Err(format!("Unknown option {s:?}; use -- before a path starting with '-'.")),
            _=>if path.replace(PathBuf::from(arg)).is_some() {return Err("Give exactly one media path.".into());}
        }
    }
    let m=media::resolve(&path.ok_or("Give a local media path.")?)?;
    runtime::run(&m,&options,x11::session_display(display)?)
}
fn cli()->Result<()> {
    let mut args=std::env::args_os().skip(1);
    let Some(command)=args.next() else {print!("{HELP}");return Ok(());};
    match command.to_str() {
        Some("play")=>playback(args,false),
        Some("preview")=>playback(args,true),
        Some("inspect")=>{
            let m=media::resolve(&exact_path(args,"inspect")?)?;
            println!("{}",serde_json::to_string_pretty(&m.json()).map_err(|e|e.to_string())?);Ok(())
        },
        Some("scan")=>{
            let value=media::scan(&exact_path(args,"scan")?)?;
            println!("{}",serde_json::to_string_pretty(&value).map_err(|e|e.to_string())?);Ok(())
        },
        Some("monitors")=>{
            let mut display=None;
            if let Some(opt)=args.next() {
                if opt!="--display" {return Err("monitors accepts only --display DISPLAY.".into());}
                display=Some(utf8(args.next(),"--display")?);
                if args.next().is_some(){return Err("Unexpected argument.".into());}
            }
            let name=x11::session_display(display)?;
            for (output,area) in x11::monitors(&name)? {println!("{output}\t{}",area.json());}
            Ok(())
        },
        Some("-h"|"--help"|"help")=>{print!("{HELP}");Ok(())},
        Some("-V"|"--version")=>{println!("livewall {}",env!("CARGO_PKG_VERSION"));Ok(())},
        _=>Err(format!("Unknown command {:?}; see livewall --help.",command)),
    }
}
fn main()->ExitCode {
    match cli(){Ok(())=>ExitCode::SUCCESS,Err(e)=>{eprintln!("livewall: {e}");ExitCode::FAILURE}}
}
