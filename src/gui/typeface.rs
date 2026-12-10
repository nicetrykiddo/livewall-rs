//! GTK runs with app-only fonts; never install them in the user's Fontconfig
//! directories or change their desktop font settings.
use libloading::Library;
use std::{
    ffi::{c_char, c_int, c_void, CStr, CString},
    fs::File,
    io::Write,
    os::fd::{AsRawFd, FromRawFd},
    ptr,
};

type Object = *mut c_void;
const SOURCES: [(&str, &[u8]); 2] = [
    (
        "LiveWallUI-Medium.ttf",
        include_bytes!("fonts/LiveWallUI-Medium.ttf"),
    ),
    (
        "LiveWallUI-Bold.ttf",
        include_bytes!("fonts/LiveWallUI-Bold.ttf"),
    ),
];

pub struct Typeface {
    // These descriptors stay open through GTK teardown. On ordinary exit or
    // after a crash/kill, the kernel drops the anonymous files automatically.
    _files: [File; 2],
    usable: bool,
}

impl Typeface {
    pub fn load() -> Option<Self> {
        let files = [
            anonymous_font(SOURCES[0].0, SOURCES[0].1)?,
            anonymous_font(SOURCES[1].0, SOURCES[1].1)?,
        ];
        let paths = [
            CString::new(format!("/proc/self/fd/{}", files[0].as_raw_fd())).ok()?,
            CString::new(format!("/proc/self/fd/{}", files[1].as_raw_fd())).ok()?,
        ];
        let usable = unsafe { register(&paths).unwrap_or(false) };
        Some(Self {
            _files: files,
            usable,
        })
    }

    pub fn usable(&self) -> bool {
        self.usable
    }
}

fn anonymous_font(name: &str, bytes: &[u8]) -> Option<File> {
    let name = CString::new(name).ok()?;
    // Fontconfig requires a file path, but Linux can provide one without
    // writing any shared or persistent cache. Children never inherit it.
    let fd =
        unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING) };
    if fd < 0 {
        return None;
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    if unsafe { libc::fchmod(fd, 0o600) } != 0 {
        return None;
    }
    file.write_all(bytes).ok()?;
    let seals = libc::F_SEAL_WRITE | libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL;
    if unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, seals) } != 0 {
        return None;
    }
    Some(file)
}

unsafe fn register(paths: &[CString; 2]) -> Option<bool> {
    let cairo = Library::new("libpangocairo-1.0.so.0").ok()?;
    let fc = Library::new("libfontconfig.so.1").ok()?;
    let ft = Library::new("libpangoft2-1.0.so.0").ok()?;
    macro_rules! symbol {
        ($lib:ident, $name:ident($($arg:ty),*) $(-> $ret:ty)?) => {
            #[allow(non_snake_case)]
            let $name = *$lib.get::<unsafe extern "C" fn($($arg),*) $(-> $ret)?>(
                concat!(stringify!($name), "\0").as_bytes()).ok()?;
        }
    }
    symbol!(cairo, pango_cairo_font_map_get_default() -> Object);
    symbol!(cairo, g_type_check_instance_is_a(Object, usize) -> c_int);
    symbol!(cairo, pango_font_map_create_context(Object) -> Object);
    symbol!(cairo, pango_context_load_font(Object, Object) -> Object);
    symbol!(
        cairo,
        pango_font_description_from_string(*const c_char) -> Object
    );
    symbol!(cairo, pango_font_description_free(Object));
    symbol!(cairo, g_object_unref(Object));
    symbol!(ft, pango_fc_font_map_get_type() -> usize);
    symbol!(ft, pango_fc_font_map_get_config(Object) -> Object);
    symbol!(ft, pango_fc_font_map_config_changed(Object));
    symbol!(ft, pango_fc_font_get_type() -> usize);
    symbol!(ft, pango_fc_font_get_pattern(Object) -> Object);
    symbol!(fc, FcConfigAppFontAddFile(Object, *const u8) -> c_int);
    symbol!(
        fc,
        FcPatternGetString(Object, *const c_char, c_int, *mut *const c_char) -> c_int
    );

    let map = pango_cairo_font_map_get_default();
    if map.is_null() || g_type_check_instance_is_a(map, pango_fc_font_map_get_type()) == 0 {
        return Some(false);
    }
    let config = pango_fc_font_map_get_config(map);
    for path in paths {
        // NULL means the map uses Fontconfig's current process configuration.
        if FcConfigAppFontAddFile(config, path.as_ptr().cast()) == 0 {
            return Some(false);
        }
    }
    pango_fc_font_map_config_changed(map);

    // A usable registration must really resolve the exact app-private file at
    // each weight; a silent fallback to a similarly named desktop face is not enough.
    let context = pango_font_map_create_context(map);
    if context.is_null() {
        return Some(false);
    }
    let mut matched = true;
    for (name, wanted) in [
        b"LiveWall UI Medium 13\0".as_slice(),
        b"LiveWall UI Bold 13\0",
    ]
    .iter()
    .zip(paths)
    {
        let desc = pango_font_description_from_string(name.as_ptr().cast());
        let font = pango_context_load_font(context, desc);
        pango_font_description_free(desc);
        if font.is_null() {
            matched = false;
            break;
        }
        let mut actual = ptr::null();
        let found = if g_type_check_instance_is_a(font, pango_fc_font_get_type()) != 0 {
            let pattern = pango_fc_font_get_pattern(font);
            !pattern.is_null()
                && FcPatternGetString(pattern, b"file\0".as_ptr().cast(), 0, &mut actual) == 0
                && !actual.is_null()
                && CStr::from_ptr(actual) == wanted.as_c_str()
        } else {
            false
        };
        g_object_unref(font);
        if !found {
            matched = false;
            break;
        }
    }
    g_object_unref(context);
    Some(matched)
}
