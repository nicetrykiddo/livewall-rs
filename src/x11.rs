//! Compact Xlib / XShape bridge. Load stable shared library SONAMEs at runtime.
use libloading::Library;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    ffi::CString,
    os::raw::{c_char, c_int, c_long, c_uint, c_ulong, c_void},
    process::Command,
    ptr::{null, null_mut},
};

type Result<T> = std::result::Result<T, String>;
type Display = *mut c_void;
type Window = c_ulong;
type Atom = c_ulong;
type Bool = c_int;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}
impl Area {
    pub fn new(x: i32, y: i32, width: u32, height: u32) -> Result<Self> {
        if !(-32768..=32767).contains(&x)
            || !(-32768..=32767).contains(&y)
            || !(1..=65535).contains(&width)
            || !(1..=65535).contains(&height)
        {
            return Err("Invalid X11 window dimensions or origin.".into());
        }
        Ok(Self {
            x,
            y,
            width,
            height,
        })
    }
    pub fn json(self) -> Value {
        json!({"x":self.x,"y":self.y,"width":self.width,"height":self.height})
    }
}

fn monitor_dimension(s: &str) -> Option<(u32, u32, i32, i32)> {
    let (w, rest) = s.split_once('x')?;
    let split = rest.find(['+', '-'])?;
    let (h, xy) = rest.split_at(split);
    let w = w.split('/').next()?.parse().ok()?;
    let h = h.split('/').next()?.parse().ok()?;
    let signed = |v: &str| {
        v.strip_prefix("+-")
            .map_or_else(|| v.parse().ok(), |r| r.parse::<i32>().ok()?.checked_neg())
    };
    let offset = if xy.starts_with("+-") { 2 } else { 1 };
    let second = xy.get(offset..)?.find(['+', '-'])? + offset;
    Some((w, h, signed(&xy[..second])?, signed(&xy[second..])?))
}

pub fn parse_monitors(text: &str) -> BTreeMap<String, Area> {
    let mut output = BTreeMap::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        if !parts
            .next()
            .is_some_and(|p| p.ends_with(':') && p[..p.len() - 1].parse::<u16>().is_ok())
        {
            continue;
        }
        let Some(name) = parts.next() else { continue };
        let Some((w, h, x, y)) = parts.next().and_then(monitor_dimension) else {
            continue;
        };
        let Ok(area) = Area::new(x, y, w, h) else {
            continue;
        };
        output.insert(name.trim_start_matches(['+', '*']).into(), area);
        for connector in parts {
            output.entry(connector.into()).or_insert(area);
        }
    }
    output
}

pub fn monitors(display: &str) -> Result<BTreeMap<String, Area>> {
    let output = Command::new("xrandr")
        .args(["--display", display, "--listactivemonitors"])
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("Cannot run xrandr: {e}. Install xorg-xrandr."))?;
    if !output.status.success() {
        return Err(format!(
            "XRandR failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(parse_monitors(&String::from_utf8_lossy(&output.stdout)))
}

#[repr(C)]
#[derive(Default)]
struct SetAttrs {
    background_pixmap: c_ulong,
    background_pixel: c_ulong,
    border_pixmap: c_ulong,
    border_pixel: c_ulong,
    bit_gravity: c_int,
    win_gravity: c_int,
    backing_store: c_int,
    backing_planes: c_ulong,
    backing_pixel: c_ulong,
    save_under: Bool,
    event_mask: c_long,
    dont_propagate: c_long,
    override_redirect: Bool,
    colormap: c_ulong,
    cursor: c_ulong,
}

macro_rules! api {
    ($name:ident {$($field:ident:$signature:ty => $symbol:literal),+ $(,)?}) => {
        struct $name {_handle:Library,$($field:$signature),+}
        impl $name {
            fn load(soname:&str)->Result<Self> {
                // Keep the loader handle alive for the life of every pointer.
                let handle=unsafe{Library::new(soname)}.map_err(|e|format!("Cannot load {soname}: {e}"))?;
                $(let $field=unsafe{*handle.get::<$signature>(concat!($symbol,"\0").as_bytes())
                    .map_err(|e|format!("Cannot resolve {} in {soname}: {e}",$symbol))?};)+
                Ok(Self{_handle:handle,$($field),+})
            }
        }
    };
}
api!(X {
    open:unsafe extern "C" fn(*const c_char)->Display => "XOpenDisplay",
    close:unsafe extern "C" fn(Display)->c_int => "XCloseDisplay",
    root:unsafe extern "C" fn(Display)->Window => "XDefaultRootWindow",
    extension:unsafe extern "C" fn(Display,*const c_char,*mut c_int,*mut c_int,*mut c_int)->Bool => "XQueryExtension",
    geom:unsafe extern "C" fn(Display,Window,*mut Window,*mut c_int,*mut c_int,*mut c_uint,*mut c_uint,*mut c_uint,*mut c_uint)->c_int => "XGetGeometry",
    create:unsafe extern "C" fn(Display,Window,c_int,c_int,c_uint,c_uint,c_uint,c_ulong,c_ulong)->Window => "XCreateSimpleWindow",
    attrs:unsafe extern "C" fn(Display,Window,c_ulong,*mut SetAttrs)->c_int => "XChangeWindowAttributes",
    name:unsafe extern "C" fn(Display,Window,*const c_char)->c_int => "XStoreName",
    atom:unsafe extern "C" fn(Display,*const c_char,Bool)->Atom => "XInternAtom",
    property:unsafe extern "C" fn(Display,Window,Atom,Atom,c_int,c_int,*const u8,c_int)->c_int => "XChangeProperty",
    map:unsafe extern "C" fn(Display,Window)->c_int => "XMapWindow",
    lower:unsafe extern "C" fn(Display,Window)->c_int => "XLowerWindow",
    reshape:unsafe extern "C" fn(Display,Window,c_int,c_int,c_uint,c_uint)->c_int => "XMoveResizeWindow",
    destroy:unsafe extern "C" fn(Display,Window)->c_int => "XDestroyWindow",
    query_tree:unsafe extern "C" fn(Display,Window,*mut Window,*mut Window,*mut *mut Window,*mut c_uint)->c_int => "XQueryTree",
    free:unsafe extern "C" fn(*mut c_void)->c_int => "XFree",
    sync:unsafe extern "C" fn(Display,Bool)->c_int => "XSync"
});
api!(Shape {
    available:unsafe extern "C" fn(Display,*mut c_int,*mut c_int)->Bool => "XShapeQueryExtension",
    version:unsafe extern "C" fn(Display,*mut c_int,*mut c_int)->Bool => "XShapeQueryVersion",
    cut:unsafe extern "C" fn(Display,Window,c_int,c_int,c_int,*const c_void,c_int,c_int,c_int) -> () => "XShapeCombineRectangles"
});

pub struct Desktop {
    x: X,
    shape: Shape,
    d: Display,
    root: Window,
    win: Window,
    area: Option<Area>,
    pub display: String,
}

impl Desktop {
    pub fn new(display: String) -> Result<Self> {
        let input = CString::new(display.as_bytes()).map_err(|_| "Invalid display name.")?;
        let x = X::load("libX11.so.6")?;
        let shape = Shape::load("libXext.so.6")?;
        let d = unsafe { (x.open)(input.as_ptr()) };
        if d.is_null() {
            return Err(format!("Could not open X11 display {display:?}."));
        }
        let root = unsafe { (x.root)(d) };
        let session = Self {
            x,
            shape,
            d,
            root,
            win: 0,
            area: None,
            display,
        };
        let (mut event, mut error, mut major, mut minor) = (0, 0, 0, 0);
        let ok = unsafe {
            (session.shape.available)(d, &mut event, &mut error) != 0
                && (session.shape.version)(d, &mut major, &mut minor) != 0
        };
        if !ok || (major, minor) < (1, 1) {
            return Err("XShape 1.1 is required for input transparency.".into());
        }
        Ok(session)
    }
    /// Local EGL/DRI video outputs can claim readiness yet paint a black
    /// window on virtual/remote X servers. Without DRI3 prefer the ordinary
    /// X11 image output. DRI3 presence alone does not certify hardware.
    pub fn advertises_dri3(&self) -> bool {
        let (mut opcode, mut event, mut error) = (0, 0, 0);
        unsafe {
            (self.x.extension)(
                self.d,
                b"DRI3\0".as_ptr().cast(),
                &mut opcode,
                &mut event,
                &mut error,
            ) != 0
        }
    }
    pub fn screen(&self) -> Result<Area> {
        let (mut ri, mut x, mut y, mut w, mut h, mut border, mut depth) = (0, 0, 0, 0, 0, 0, 0);
        let ok = unsafe {
            (self.x.geom)(
                self.d,
                self.root,
                &mut ri,
                &mut x,
                &mut y,
                &mut w,
                &mut h,
                &mut border,
                &mut depth,
            )
        };
        if ok == 0 {
            return Err("Cannot read X11 root geometry.".into());
        }
        Area::new(0, 0, w, h)
    }
    pub fn area_for(&self, which: Option<&str>) -> Result<Area> {
        let full = self.screen()?;
        let Some(name) = which else { return Ok(full) };
        let outputs = monitors(&self.display)?;
        let a = outputs.get(name).ok_or_else(|| {
            format!(
                "Monitor {name:?} unavailable. Active: {}.",
                outputs.keys().cloned().collect::<Vec<_>>().join(", ")
            )
        })?;
        let x = a.x.max(0);
        let y = a.y.max(0);
        let w = (full.width as i32).min(a.x + a.width as i32) - x;
        let h = (full.height as i32).min(a.y + a.height as i32) - y;
        if w < 1 || h < 1 {
            return Err(format!("Monitor {name:?} lies outside the X11 screen."));
        }
        Area::new(x, y, w as u32, h as u32)
    }
    fn atom(&self, name: &'static [u8]) -> Atom {
        debug_assert_eq!(name.last(), Some(&0));
        unsafe { (self.x.atom)(self.d, name.as_ptr().cast(), 0) }
    }
    fn bytes(&self, name: &'static [u8], tag: &'static [u8], value: &[u8]) {
        unsafe {
            (self.x.property)(
                self.d,
                self.win,
                self.atom(name),
                self.atom(tag),
                8,
                0,
                value.as_ptr(),
                value.len() as c_int,
            );
        }
    }
    fn words(&self, name: &'static [u8], tag: &'static [u8], value: &[c_ulong]) {
        // XChangeProperty's format-32 input uses native longs, including LP64.
        unsafe {
            (self.x.property)(
                self.d,
                self.win,
                self.atom(name),
                self.atom(tag),
                32,
                0,
                value.as_ptr().cast(),
                value.len() as c_int,
            );
        }
    }
    pub fn show(&mut self, a: Area, managed: bool) -> Result<Window> {
        self.win =
            unsafe { (self.x.create)(self.d, self.root, a.x, a.y, a.width, a.height, 0, 0, 0) };
        if self.win == 0 {
            return Err("Could not create an X11 desktop window.".into());
        }
        if !managed {
            let mut attr = SetAttrs {
                override_redirect: 1,
                ..Default::default()
            };
            unsafe {
                (self.x.attrs)(self.d, self.win, 1 << 9, &mut attr);
            } // CWOverrideRedirect
        }
        unsafe {
            (self.x.name)(self.d, self.win, b"livewall\0".as_ptr().cast());
        }
        self.bytes(b"_NET_WM_NAME\0", b"UTF8_STRING\0", b"livewall");
        self.bytes(b"WM_CLASS\0", b"STRING\0", b"livewall\0Livewall\0");
        self.words(
            b"_NET_WM_WINDOW_TYPE\0",
            b"ATOM\0",
            &[self.atom(b"_NET_WM_WINDOW_TYPE_DESKTOP\0")],
        );
        self.words(
            b"_NET_WM_STATE\0",
            b"ATOM\0",
            &[
                self.atom(b"_NET_WM_STATE_BELOW\0"),
                self.atom(b"_NET_WM_STATE_STICKY\0"),
                self.atom(b"_NET_WM_STATE_SKIP_TASKBAR\0"),
                self.atom(b"_NET_WM_STATE_SKIP_PAGER\0"),
            ],
        );
        self.words(b"_NET_WM_DESKTOP\0", b"CARDINAL\0", &[0xffff_ffff]);
        self.words(
            b"_NET_WM_PID\0",
            b"CARDINAL\0",
            &[std::process::id() as c_ulong],
        );
        self.words(b"WM_HINTS\0", b"WM_HINTS\0", &[1, 0, 1, 0, 0, 0, 0, 0, 0]);
        unsafe {
            (self.shape.cut)(self.d, self.win, 2, 0, 0, null(), 0, 0, 0); // empty ShapeInput, ShapeSet
            (self.x.map)(self.d, self.win);
            if !managed {
                (self.x.lower)(self.d, self.win);
            }
            (self.x.sync)(self.d, 0);
        }
        self.area = Some(a);
        Ok(self.win)
    }
    pub fn has_player_window(&self) -> bool {
        if self.win == 0 {
            return false;
        }
        let (mut root, mut parent, mut count) = (0, 0, 0);
        let mut children = null_mut();
        let ok = unsafe {
            (self.x.query_tree)(
                self.d,
                self.win,
                &mut root,
                &mut parent,
                &mut children,
                &mut count,
            )
        };
        if !children.is_null() {
            unsafe {
                (self.x.free)(children.cast());
            }
        }
        ok != 0 && count > 0
    }
    pub fn resize(&mut self, a: Area) {
        if self.area != Some(a) {
            unsafe {
                (self.x.reshape)(self.d, self.win, a.x, a.y, a.width, a.height);
                (self.x.sync)(self.d, 0);
            }
            self.area = Some(a);
        }
    }
}
impl Drop for Desktop {
    fn drop(&mut self) {
        if self.d != null_mut() {
            unsafe {
                if self.win != 0 {
                    (self.x.destroy)(self.d, self.win);
                }
                (self.x.close)(self.d);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_primary_negative_origin_and_aliases() {
        let parsed=parse_monitors("Monitors: 2\n 0: +*LAN 3840/0x2160/0+0+0 DP-1\n 1: +Side 1920/10x1080/2-1920+0 HDMI-1\n nonsense");
        assert_eq!(parsed["LAN"], Area::new(0, 0, 3840, 2160).unwrap());
        assert_eq!(parsed["HDMI-1"], Area::new(-1920, 0, 1920, 1080).unwrap());
        assert_eq!(
            monitor_dimension("640x480+-12+-29"),
            Some((640, 480, -12, -29))
        );
    }
}
