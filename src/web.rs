//! WebKitGTK-backed renderer with X11 embedding and opt-in Wayland placement.
#[path = "web_wayland.rs"]
mod wayland;
use libloading::Library;
use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_int, c_ulong, c_void, CStr, CString, OsStr};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::mem::ManuallyDrop;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::ptr;

type Object = *mut c_void;
type SchemeCallback = unsafe extern "C" fn(Object, Object);
const ORIGIN: &str = "livewall://wallpaper/";
const POLICY: &[u8] = b"default-src 'none'; script-src livewall: 'unsafe-inline'; style-src livewall: 'unsafe-inline'; img-src livewall: data: blob:; media-src livewall: blob: data:; font-src livewall: data:; connect-src livewall:; worker-src 'none'; frame-src 'none'; object-src 'none'; form-action 'none'; base-uri 'none'\0";

fn c(bytes: &'static [u8]) -> *const c_char {
    bytes.as_ptr().cast()
}

macro_rules! bindings {
    ($(fn $name:ident($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        #[allow(non_snake_case)]
        struct Api {
            $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            _library: ManuallyDrop<Library>,
        }

        impl Api {
            fn load() -> Result<Self, String> {
                // GTK, GDK, GIO and libsoup are transitive ELF dependencies.
                let library = unsafe { Library::new("libwebkit2gtk-4.1.so.0") }.map_err(|err|
                    format!("the web renderer requires WebKitGTK 4.1 with GTK 3: {err}"))?;
                Ok(unsafe {
                    Self {
                        $($name: *library.get(concat!(stringify!($name), "\0").as_bytes())
                            .map_err(|err| format!("WebKitGTK runtime symbol {}: {err}", stringify!($name)))?,)*
                        // GLib keeps registered GTK/WebKit GTypes and method pointers for
                        // the process lifetime. Never dlclose this in the renderer child.
                        _library: ManuallyDrop::new(library),
                    }
                })
            }
        }
    }
}

bindings! {
    fn gdk_set_allowed_backends(*const c_char);
    fn gtk_init_check(*mut c_int, *mut *mut *mut c_char) -> c_int;
    fn gtk_window_new(c_int) -> Object;
    fn gtk_window_set_decorated(Object, c_int);
    fn gtk_window_set_title(Object, *const c_char);
    fn gtk_window_set_default_size(Object, c_int, c_int);
    fn gtk_container_add(Object, Object);
    fn gtk_widget_realize(Object);
    fn gtk_widget_get_display(Object) -> Object;
    fn gtk_widget_get_window(Object) -> Object;
    fn gtk_widget_show_all(Object);
    fn gtk_widget_destroy(Object);
    fn gtk_main();
    fn gtk_main_quit();
    fn gtk_main_level() -> u32;
    fn g_signal_connect_data(Object, *const c_char, *const c_void, Object, *const c_void, c_int) -> c_ulong;
    fn g_object_unref(Object);

    fn webkit_web_context_new_ephemeral() -> Object;
    fn webkit_web_context_set_sandbox_enabled(Object, c_int);
    fn webkit_web_context_get_sandbox_enabled(Object) -> c_int;
    fn webkit_web_context_get_security_manager(Object) -> Object;
    fn webkit_security_manager_register_uri_scheme_as_cors_enabled(Object, *const c_char);
    fn webkit_web_context_register_uri_scheme(Object, *const c_char, SchemeCallback, Object, *const c_void);
    fn webkit_web_view_new_with_context(Object) -> Object;
    fn webkit_web_view_get_settings(Object) -> Object;
    fn webkit_settings_set_enable_webrtc(Object, c_int);
    fn webkit_settings_set_enable_media_stream(Object, c_int);
    fn webkit_settings_set_enable_dns_prefetching(Object, c_int);
    fn webkit_settings_set_default_charset(Object, *const c_char);
    fn webkit_settings_set_allow_modal_dialogs(Object, c_int);
    fn webkit_web_view_set_is_muted(Object, c_int);
    fn webkit_web_view_load_uri(Object, *const c_char);
    fn webkit_navigation_policy_decision_get_navigation_action(Object) -> Object;
    fn webkit_navigation_action_get_request(Object) -> Object;
    fn webkit_uri_request_get_uri(Object) -> *const c_char;
    fn webkit_policy_decision_ignore(Object);
    fn webkit_permission_request_deny(Object);

    fn webkit_uri_scheme_request_get_uri(Object) -> *const c_char;
    fn webkit_uri_scheme_request_finish_error(Object, *mut GError);
    fn webkit_uri_scheme_request_finish_with_response(Object, Object);
    fn webkit_uri_scheme_response_new(Object, i64) -> Object;
    fn webkit_uri_scheme_response_set_status(Object, u32, *const c_char);
    fn webkit_uri_scheme_response_set_content_type(Object, *const c_char);
    fn webkit_uri_scheme_response_set_http_headers(Object, Object);
    fn g_unix_input_stream_new(c_int, c_int) -> Object;
    fn g_io_error_quark() -> u32;
    fn g_error_new_literal(u32, c_int, *const c_char) -> *mut GError;
    fn g_error_free(*mut GError);
    fn soup_message_headers_new(c_int) -> Object;
    fn soup_message_headers_append(Object, *const c_char, *const c_char);
}

#[repr(C)]
struct GError {
    domain: u32,
    code: c_int,
    message: *const c_char,
}

struct Renderer {
    api: Api,
    root: File,
    failure: RefCell<Option<String>>,
    window_destroyed: Cell<bool>,
    ready: Cell<bool>,
    preview_status: Option<String>,
}

/// A custom origin exposes only regular files under the directory containing
/// the entry point. No TCP server, default browser session or file:// access.
pub fn run(entry: &Path, parent: u64, width: u32, height: u32) -> Result<(), String> {
    let parent = c_ulong::try_from(parent)
        .ok()
        .filter(|id| *id != 0)
        .ok_or("invalid X11 parent window")?;
    let width = i32::try_from(width).map_err(|_| "invalid wallpaper width")?;
    let height = i32::try_from(height).map_err(|_| "invalid wallpaper height")?;
    if width < 1 || height < 1 {
        return Err("invalid wallpaper geometry".into());
    }
    run_at(
        entry,
        Placement::X11 {
            parent,
            width,
            height,
        },
    )
}

/// Experimental: place a trusted local WebKit view on the compositor's
/// background layer. The default remains the independent X11 embedding path.
pub fn run_wayland(entry: &Path, output: Option<&str>) -> Result<(), String> {
    wayland::check_output(output)?;
    run_at(entry, Placement::Wayland)
}

/// A normal application window. Preview does not create a desktop layer,
/// consume an output, or relax the renderer's existing file/network policies.
pub fn preview(entry: &Path, session: crate::session::Session, json: bool) -> Result<(), String> {
    let wayland = match session {
        crate::session::Session::X11(name) => {
            std::env::set_var("DISPLAY", name);
            false
        }
        crate::session::Session::Wayland => true,
        crate::session::Session::Headless => {
            return Err("A preview needs a graphical desktop.".into())
        }
    };
    run_at(entry, Placement::Preview { wayland, json })
}

#[derive(Clone, Copy)]
enum Placement {
    Preview {
        wayland: bool,
        json: bool,
    },
    X11 {
        parent: c_ulong,
        width: c_int,
        height: c_int,
    },
    Wayland,
}

fn run_at(entry: &Path, placement: Placement) -> Result<(), String> {
    if std::env::var_os("WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS").is_some() {
        return Err("refusing a web run with WebKit sandbox disabling in the environment".into());
    }
    let path = entry
        .canonicalize()
        .map_err(|err| format!("web entry: {err}"))?;
    let root = path
        .parent()
        .ok_or("the HTML entry has no parent directory")?;
    let filename = path.file_name().ok_or("web entry has no filename")?;
    let root = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(root)
        .map_err(|err| format!("could not open the web wallpaper directory: {err}"))?;
    open_relative(&root, &[filename.as_bytes().to_vec()])
        .map_err(|err| format!("web entry is not a readable regular file: {err}"))?;
    let uri = CString::new(format!("{ORIGIN}{}", encode_component(filename.as_bytes())))
        .map_err(|_| "invalid web entry URI")?;
    let state = Renderer {
        api: Api::load()?,
        root,
        failure: RefCell::new(None),
        window_destroyed: Cell::new(false),
        ready: Cell::new(false),
        preview_status: match placement {
            Placement::Preview { wayland, json } => Some(if json {
                serde_json::json!({"state":"playing","backend":"webkitgtk-preview","preview":true,
                    "session":if wayland {"wayland"} else {"x11"},"file":path.to_string_lossy(),
                    "readiness":"webkit-load","window":null})
                .to_string()
            } else {
                "LiveWall: web preview is open.".into()
            }),
            _ => None,
        },
    };
    // GTK's API and these callbacks are confined to the child process main thread.
    unsafe { render(&state, &uri, placement) }?;
    let failure = state.failure.into_inner();
    failure.map_or(Ok(()), Err)
}

unsafe fn render(state: &Renderer, uri: &CStr, placement: Placement) -> Result<(), String> {
    let api = &state.api;
    let data = (state as *const Renderer).cast_mut().cast();
    let (backend, display_error) = match placement {
        Placement::X11 { .. } | Placement::Preview { wayland: false, .. } => {
            (c(b"x11\0"), "GTK could not connect to the X11 display")
        }
        Placement::Wayland | Placement::Preview { wayland: true, .. } => (
            c(b"wayland\0"),
            "GTK could not connect to the Wayland compositor",
        ),
    };
    (api.gdk_set_allowed_backends)(backend);
    if (api.gtk_init_check)(ptr::null_mut(), ptr::null_mut()) == 0 {
        return Err(display_error.into());
    }
    let layer = match placement {
        Placement::Wayland => Some(wayland::LayerShell::load(api)?),
        Placement::X11 { .. } | Placement::Preview { .. } => None,
    };

    let context = (api.webkit_web_context_new_ephemeral)();
    (api.webkit_web_context_set_sandbox_enabled)(context, 1);
    if (api.webkit_web_context_get_sandbox_enabled)(context) == 0 {
        (api.g_object_unref)(context);
        return Err("the installed WebKitGTK runtime does not have its sandbox enabled".into());
    }
    let manager = (api.webkit_web_context_get_security_manager)(context);
    (api.webkit_security_manager_register_uri_scheme_as_cors_enabled)(manager, c(b"livewall\0"));
    (api.webkit_web_context_register_uri_scheme)(
        context,
        c(b"livewall\0"),
        scheme_request,
        data,
        ptr::null(),
    );

    let window = (api.gtk_window_new)(0);
    let view = (api.webkit_web_view_new_with_context)(context);
    let settings = (api.webkit_web_view_get_settings)(view);
    (api.webkit_settings_set_enable_webrtc)(settings, 0);
    (api.webkit_settings_set_enable_media_stream)(settings, 0);
    (api.webkit_settings_set_enable_dns_prefetching)(settings, 0);
    (api.webkit_settings_set_default_charset)(settings, c(b"UTF-8\0"));
    (api.webkit_settings_set_allow_modal_dialogs)(settings, 0);
    (api.webkit_web_view_set_is_muted)(view, 1);
    if matches!(placement, Placement::Preview { .. }) {
        (api.gtk_window_set_title)(window, c(b"LiveWall web preview\0"));
        (api.gtk_window_set_default_size)(window, 640, 360);
    } else {
        (api.gtk_window_set_decorated)(window, 0);
    }
    if let Placement::X11 { width, height, .. } = placement {
        (api.gtk_window_set_default_size)(window, width, height);
    }
    (api.gtk_container_add)(window, view);

    (api.g_signal_connect_data)(
        window,
        c(b"destroy\0"),
        window_destroy as *const () as *const c_void,
        data,
        ptr::null(),
        0,
    );
    (api.g_signal_connect_data)(
        view,
        c(b"decide-policy\0"),
        decide_policy as *const () as *const c_void,
        data,
        ptr::null(),
        0,
    );
    (api.g_signal_connect_data)(
        view,
        c(b"permission-request\0"),
        permission as *const () as *const c_void,
        data,
        ptr::null(),
        0,
    );
    (api.g_signal_connect_data)(
        view,
        c(b"load-failed\0"),
        load_failed as *const () as *const c_void,
        data,
        ptr::null(),
        0,
    );
    (api.g_signal_connect_data)(
        view,
        c(b"load-changed\0"),
        load_changed as *const () as *const c_void,
        data,
        ptr::null(),
        0,
    );
    (api.g_signal_connect_data)(
        view,
        c(b"web-process-terminated\0"),
        web_terminated as *const () as *const c_void,
        data,
        ptr::null(),
        0,
    );

    let placed = match placement {
        Placement::Preview { .. } => Ok(()),
        Placement::X11 { parent, .. } => place_x11(api, window, parent),
        Placement::Wayland => layer
            .as_ref()
            .ok_or_else(|| "Wayland placement was not initialized".to_owned())
            .and_then(|layer| layer.place(api, window)),
    };
    if placed.is_ok() {
        (api.gtk_widget_show_all)(window);
        (api.webkit_web_view_load_uri)(view, uri.as_ptr());
        (api.gtk_main)();
    }
    // A GTK destroy signal may have disposed the window before gtk_main returned.
    if !state.window_destroyed.get() {
        (api.gtk_widget_destroy)(window);
    }
    (api.g_object_unref)(context);
    placed
}

unsafe fn place_x11(api: &Api, window: Object, parent: c_ulong) -> Result<(), String> {
    macro_rules! symbol {
        ($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?) => {
            let $name = *api._library
                .get::<unsafe extern "C" fn($($arg),*) $(-> $ret)?>(
                    concat!(stringify!($name), "\0").as_bytes()
                )
                .map_err(|err| format!("X11 WebKitGTK runtime symbol {}: {err}", stringify!($name)))?;
        };
    }
    symbol!(gdk_x11_display_get_xdisplay: fn(Object) -> Object);
    symbol!(gdk_x11_window_get_xid: fn(Object) -> c_ulong);
    symbol!(gdk_x11_display_error_trap_push: fn(Object));
    symbol!(gdk_x11_display_error_trap_pop: fn(Object) -> c_int);
    let x_reparent_window = *api
        ._library
        .get::<unsafe extern "C" fn(Object, c_ulong, c_ulong, c_int, c_int) -> c_int>(
            b"XReparentWindow\0",
        )
        .map_err(|err| format!("X11 WebKitGTK runtime symbol XReparentWindow: {err}"))?;
    // Embed before mapping so the window manager never sees a normal toplevel.
    (api.gtk_widget_realize)(window);
    let display = (api.gtk_widget_get_display)(window);
    let xdisplay = gdk_x11_display_get_xdisplay(display);
    let xid = gdk_x11_window_get_xid((api.gtk_widget_get_window)(window));
    gdk_x11_display_error_trap_push(display);
    x_reparent_window(xdisplay, xid, parent, 0, 0);
    let xerror = gdk_x11_display_error_trap_pop(display);
    if xerror == 0 {
        Ok(())
    } else {
        Err(format!(
            "could not embed WebKitGTK in X11 wallpaper window (X11 error {xerror})"
        ))
    }
}

unsafe extern "C" fn decide_policy(
    _view: Object,
    decision: Object,
    kind: c_int,
    data: Object,
) -> c_int {
    let api = &(*data.cast::<Renderer>()).api;
    let allow = match kind {
        // WEBKIT_POLICY_DECISION_TYPE_NAVIGATION_ACTION.
        0 => {
            let action = (api.webkit_navigation_policy_decision_get_navigation_action)(decision);
            let request = (api.webkit_navigation_action_get_request)(action);
            let uri = (api.webkit_uri_request_get_uri)(request);
            !uri.is_null()
                && CStr::from_ptr(uri)
                    .to_bytes()
                    .starts_with(ORIGIN.as_bytes())
        }
        // WEBKIT_POLICY_DECISION_TYPE_RESPONSE. The URL was already checked.
        2 => return 0,
        _ => false,
    };
    if allow {
        0
    } else {
        (api.webkit_policy_decision_ignore)(decision);
        1
    }
}

unsafe extern "C" fn permission(_view: Object, request: Object, data: Object) -> c_int {
    let api = &(*data.cast::<Renderer>()).api;
    (api.webkit_permission_request_deny)(request);
    1
}

unsafe extern "C" fn window_destroy(_window: Object, data: Object) {
    let state = &*data.cast::<Renderer>();
    state.window_destroyed.set(true);
    quit_main(&state.api);
}

unsafe extern "C" fn web_terminated(_view: Object, reason: c_int, data: Object) {
    let state = &*data.cast::<Renderer>();
    state.failure.replace(Some(format!(
        "WebKitGTK web process terminated (reason {reason})"
    )));
    quit_main(&state.api);
}

unsafe extern "C" fn load_changed(_view: Object, phase: c_int, data: Object) {
    // WEBKIT_LOAD_FINISHED follows WEBKIT_LOAD_FAILED on failed navigation,
    // which must never be reported as ready.
    let state = &*data.cast::<Renderer>();
    if phase == 3 && state.failure.borrow().is_none() && !state.ready.replace(true) {
        let mut out = io::stdout().lock();
        let _ = writeln!(
            out,
            "{}",
            state
                .preview_status
                .as_deref()
                .unwrap_or("LIVEWALL-WEB-READY")
        );
        let _ = out.flush();
    }
}

unsafe extern "C" fn load_failed(
    _view: Object,
    _phase: c_int,
    _uri: *const c_char,
    error: *const GError,
    data: Object,
) -> c_int {
    let state = &*data.cast::<Renderer>();
    let description = if error.is_null() || (*error).message.is_null() {
        "no further detail".into()
    } else {
        CStr::from_ptr((*error).message).to_string_lossy()
    };
    state
        .failure
        .replace(Some(format!("web wallpaper failed to load: {description}")));
    quit_main(&state.api);
    1
}

unsafe fn quit_main(api: &Api) {
    if (api.gtk_main_level)() != 0 {
        (api.gtk_main_quit)();
    }
}

unsafe extern "C" fn scheme_request(request: Object, data: Object) {
    let state = &*data.cast::<Renderer>();
    let api = &state.api;
    let uri = (api.webkit_uri_scheme_request_get_uri)(request);
    let asset = (!uri.is_null())
        .then(|| CStr::from_ptr(uri).to_str().ok())
        .flatten()
        .and_then(asset_components)
        .and_then(|parts| {
            let mime = content_type(parts.last()?);
            let file = open_relative(&state.root, &parts).ok()?;
            let size = i64::try_from(file.metadata().ok()?.len()).ok()?;
            Some((file, size, mime))
        });
    let Some((file, size, mime)) = asset else {
        // G_IO_ERROR_NOT_FOUND. Do not expose the desktop filesystem in errors.
        let error = (api.g_error_new_literal)(
            (api.g_io_error_quark)(),
            1,
            c(b"Wallpaper asset is unavailable\0"),
        );
        (api.webkit_uri_scheme_request_finish_error)(request, error);
        (api.g_error_free)(error);
        return;
    };

    let stream = (api.g_unix_input_stream_new)(file.into_raw_fd(), 1);
    let response = (api.webkit_uri_scheme_response_new)(stream, size);
    (api.g_object_unref)(stream);
    (api.webkit_uri_scheme_response_set_status)(response, 200, ptr::null());
    (api.webkit_uri_scheme_response_set_content_type)(response, c(mime));
    let headers = (api.soup_message_headers_new)(1); // SOUP_MESSAGE_HEADERS_RESPONSE.
                                                     // WebKit uses both response MIME type and HTTP Content-Type for script/css checks.
    (api.soup_message_headers_append)(headers, c(b"Content-Type\0"), c(mime));
    (api.soup_message_headers_append)(headers, c(b"Content-Security-Policy\0"), c(POLICY));
    (api.soup_message_headers_append)(headers, c(b"X-Content-Type-Options\0"), c(b"nosniff\0"));
    (api.soup_message_headers_append)(headers, c(b"Referrer-Policy\0"), c(b"no-referrer\0"));
    // set_http_headers takes ownership of headers.
    (api.webkit_uri_scheme_response_set_http_headers)(response, headers);
    (api.webkit_uri_scheme_request_finish_with_response)(request, response);
    (api.g_object_unref)(response);
}

fn content_type(filename: &[u8]) -> &'static [u8] {
    let ext = Path::new(OsStr::from_bytes(filename))
        .extension()
        .map(|ext| ext.as_bytes().to_ascii_lowercase());
    match ext.as_deref() {
        Some(b"html" | b"htm") => b"text/html\0",
        Some(b"css") => b"text/css\0",
        Some(b"js" | b"mjs") => b"text/javascript\0",
        Some(b"json") => b"application/json\0",
        Some(b"txt") => b"text/plain\0",
        Some(b"wasm") => b"application/wasm\0",
        Some(b"png") => b"image/png\0",
        Some(b"jpg" | b"jpeg") => b"image/jpeg\0",
        Some(b"gif") => b"image/gif\0",
        Some(b"webp") => b"image/webp\0",
        Some(b"avif") => b"image/avif\0",
        Some(b"svg") => b"image/svg+xml\0",
        Some(b"ico") => b"image/x-icon\0",
        Some(b"woff2") => b"font/woff2\0",
        Some(b"woff") => b"font/woff\0",
        Some(b"ttf") => b"font/ttf\0",
        Some(b"otf") => b"font/otf\0",
        Some(b"mp4") => b"video/mp4\0",
        Some(b"webm") => b"video/webm\0",
        Some(b"mp3") => b"audio/mpeg\0",
        Some(b"ogg") => b"audio/ogg\0",
        Some(b"wav") => b"audio/wav\0",
        Some(b"glb") => b"model/gltf-binary\0",
        Some(b"gltf") => b"model/gltf+json\0",
        _ => b"application/octet-stream\0",
    }
}

fn hex(ch: u8) -> Option<u8> {
    match ch {
        b'0'..=b'9' => Some(ch - b'0'),
        b'a'..=b'f' => Some(ch - b'a' + 10),
        b'A'..=b'F' => Some(ch - b'A' + 10),
        _ => None,
    }
}

fn decode_component(part: &str) -> Option<Vec<u8>> {
    let mut output = Vec::with_capacity(part.len());
    let mut input = part.bytes();
    while let Some(mut ch) = input.next() {
        if ch == b'%' {
            ch = (hex(input.next()?)? << 4) | hex(input.next()?)?;
        }
        if matches!(ch, 0 | b'/' | b'\\') {
            return None;
        }
        output.push(ch);
    }
    if output.is_empty() || output == b"." || output == b".." {
        None
    } else {
        Some(output)
    }
}

fn asset_components(uri: &str) -> Option<Vec<Vec<u8>>> {
    let local = uri.strip_prefix(ORIGIN)?.split(['?', '#']).next()?;
    local.split('/').map(decode_component).collect()
}

fn encode_component(bytes: &[u8]) -> String {
    const HEX: &[u8] = b"0123456789ABCDEF";
    let mut result = String::new();
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            result.push(char::from(byte));
        } else {
            result.push('%');
            result.push(char::from(HEX[(byte >> 4) as usize]));
            result.push(char::from(HEX[(byte & 15) as usize]));
        }
    }
    result
}

fn open_relative(root: &File, parts: &[Vec<u8>]) -> io::Result<File> {
    // Pin each directory by FD; no symlink races or opening FIFOs by accident.
    let mut directory = root.try_clone()?;
    let (last, parents) = parts.split_last().ok_or(io::ErrorKind::InvalidInput)?;
    for part in parents {
        directory = open_component(&directory, part, libc::O_DIRECTORY)?;
    }
    let file = open_component(&directory, last, libc::O_NONBLOCK)?;
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(io::ErrorKind::InvalidInput.into())
    }
}

fn open_component(directory: &File, part: &[u8], flags: c_int) -> io::Result<File> {
    // The handler decoded each component individually. Never pass absolute paths,
    // embedded separators, or parent components to openat.
    if part.is_empty()
        || part == b"."
        || part == b".."
        || part.contains(&b'/')
        || part.contains(&b'\\')
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let name = CString::new(part)?;
    let fd = unsafe {
        libc::openat(
            directory.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_CLOEXEC | libc::O_NOFOLLOW,
        )
    };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_assets_accept_encoded_filenames_and_cache_keys() {
        assert_eq!(
            asset_components("livewall://wallpaper/images/30%25%20%23.png?rev=1#icon").unwrap(),
            [b"images".to_vec(), b"30% #.png".to_vec()]
        );
        let name = "雲 layer & #.html".as_bytes();
        assert_eq!(decode_component(&encode_component(name)).unwrap(), name);
        assert_eq!(content_type(b"wall.MJS"), b"text/javascript\0");
    }

    #[test]
    fn asset_requests_reject_other_origins_and_escape_sequences() {
        for uri in [
            "https://wallpaper/asset.js",
            "livewall://wallpaper.example/asset.js",
            "livewall://wallpaper//etc/passwd",
            "livewall://wallpaper/%2e%2e/secret",
            "livewall://wallpaper/../secret",
            "livewall://wallpaper/a%2fb",
            "livewall://wallpaper/a%5Cb",
            "livewall://wallpaper/a%00",
            "livewall://wallpaper/a%f",
        ] {
            assert!(asset_components(uri).is_none(), "{uri}");
        }
    }

    #[test]
    fn only_regular_assets_inside_the_pinned_directory_are_read() {
        use std::os::unix::fs::symlink;
        use std::time::{SystemTime, UNIX_EPOCH};

        struct Fixture(std::path::PathBuf);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let fixture = Fixture(std::env::temp_dir().join(format!(
            "livewall-web-assets-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        )));
        std::fs::create_dir(&fixture.0).unwrap();
        let path = fixture.0.join("assets");
        std::fs::create_dir(&path).unwrap();
        std::fs::create_dir(path.join("js")).unwrap();
        std::fs::write(path.join("js/tick.js"), "/* local */").unwrap();
        std::fs::write(fixture.0.join("outside"), "not wallpaper data").unwrap();
        symlink(fixture.0.join("outside"), path.join("not-local.js")).unwrap();
        let directory = File::open(&path).unwrap();
        assert!(open_relative(&directory, &[b"js".to_vec(), b"tick.js".to_vec()]).is_ok());
        assert!(open_relative(&directory, &[b"not-local.js".to_vec()]).is_err());
        assert!(open_relative(&directory, &[b"js".to_vec()]).is_err());
        assert!(open_relative(&directory, &[b"..".to_vec(), b"outside".to_vec()]).is_err());
    }
}
