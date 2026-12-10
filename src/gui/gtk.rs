//! Small GTK 3 runtime boundary. GTK is initialized only for the graphical command.
//! All widget calls and signal callbacks stay on the GTK main thread.
use libloading::Library;
use std::{
    cell::RefCell,
    collections::VecDeque,
    ffi::{c_char, c_int, c_ulong, c_void, CStr, CString, OsString},
    mem::ManuallyDrop,
    os::unix::ffi::OsStringExt,
    path::PathBuf,
    ptr,
};
type Obj = *mut c_void;
type Str = *const c_char;
type I = c_int;
macro_rules! bindings {
    ($(fn $name:ident($($arg:ty),* $(; $v:tt)? ) $(-> $ret:ty)?;)*) => {
        struct Api {
            $($name: unsafe extern "C" fn($($arg),* $(, $v)? ) $(-> $ret)?,)*
            // GTK registers process-lifetime GTypes. Don't dlclose it before exit.
            _lib: ManuallyDrop<Library>,
        }
        impl Api {
            fn load() -> Result<Self,String> {
                let lib = unsafe { Library::new("libgtk-3.so.0") }.map_err(|_|"Install GTK 3 from your software manager to open LiveWall.".to_string())?;
                Ok(unsafe { Self { $($name: *lib.get(concat!(stringify!($name),"\0").as_bytes()).map_err(|e|format!("GTK 3 is missing {}: {e}",stringify!($name)))?,)* _lib: ManuallyDrop::new(lib) } })
            }
        }
    }
}
bindings! {
    fn gtk_init_check(*mut I,*mut *mut *mut c_char)->I;
    fn gtk_builder_new_from_string(Str,isize)->Obj;
    fn gtk_builder_get_object(Obj,Str)->Obj;
    fn g_object_unref(Obj);
    fn g_object_get(Obj,Str; ...);
    fn g_object_set(Obj,Str; ...);
    fn g_error_free(Obj);
    fn gtk_settings_get_default()->Obj;
    fn gdk_screen_get_default()->Obj;
    fn gtk_css_provider_new()->Obj;
    fn gtk_css_provider_load_from_data(Obj,Str,isize,*mut Obj)->I;
    fn gtk_style_context_add_provider_for_screen(Obj,Obj,u32);
    fn gtk_stack_set_visible_child_name(Obj,Str);
    fn g_free(Obj);
    fn g_timeout_add(u32,unsafe extern "C" fn(Obj)->I,Obj)->u32;
    fn g_source_remove(u32)->I;
    fn g_main_context_iteration(Obj,I)->I;
    fn g_signal_connect_data(Obj,Str,*const c_void,Obj,*const c_void,I)->c_ulong;
    fn gtk_widget_set_sensitive(Obj,I);
    fn gtk_widget_set_tooltip_text(Obj,Str);
    fn gtk_widget_show_all(Obj);
    fn gtk_window_set_title(Obj,Str);
    fn gtk_widget_destroy(Obj);
    fn gtk_label_set_text(Obj,Str);
    fn gtk_button_set_label(Obj,Str);
    fn gtk_image_set_from_file(Obj,Str);
    fn gtk_image_set_from_icon_name(Obj,Str,I);
    fn gtk_file_chooser_native_new(Str,Obj,I,Str,Str)->Obj;
    fn gtk_native_dialog_set_modal(Obj,I);
    fn gtk_native_dialog_run(Obj)->I;
    fn gtk_file_chooser_set_local_only(Obj,I);
    fn gtk_file_chooser_get_filename(Obj)->*mut c_char;
    fn gtk_file_filter_new()->Obj;
    fn gtk_file_filter_set_name(Obj,Str);
    fn gtk_file_filter_add_pattern(Obj,Str);
    fn gtk_file_chooser_add_filter(Obj,Obj);
    fn gtk_message_dialog_new(Obj,I,I,I,Str; ...)->Obj;
    fn gtk_dialog_add_button(Obj,Str,I)->Obj;
    fn gtk_dialog_set_default_response(Obj,I);
    fn gtk_dialog_run(Obj)->I;
}
fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "�")).unwrap()
}

// User-selected high-contrast themes take precedence over our palette. All
// widgets remain normal GTK controls with their keyboard and screen-reader roles.
unsafe fn appearance(api: &Api) {
    let settings = (api.gtk_settings_get_default)();
    let mut theme: *mut c_char = ptr::null_mut();
    (api.g_object_get)(
        settings,
        c("gtk-theme-name").as_ptr(),
        &mut theme as *mut *mut c_char,
        ptr::null::<c_char>(),
    );
    let high_contrast = (!theme.is_null()
        && CStr::from_ptr(theme)
            .to_string_lossy()
            .to_ascii_lowercase()
            .contains("highcontrast"))
        || std::env::var("GTK_THEME")
            .is_ok_and(|theme| theme.to_ascii_lowercase().contains("highcontrast"));
    if !theme.is_null() {
        (api.g_free)(theme.cast());
    }
    if high_contrast {
        return;
    }
    // Affect only LiveWall's process. Platform-owned file chooser portals can
    // still follow the desktop theme.
    (api.g_object_set)(
        settings,
        c("gtk-application-prefer-dark-theme").as_ptr(),
        1 as I,
        ptr::null::<c_char>(),
    );
    let css = include_str!("window.css");
    let provider = (api.gtk_css_provider_new)();
    let mut error = ptr::null_mut();
    if (api.gtk_css_provider_load_from_data)(
        provider,
        css.as_ptr().cast(),
        css.len() as isize,
        &mut error,
    ) != 0
    {
        // GTK_STYLE_PROVIDER_PRIORITY_APPLICATION; user CSS remains higher.
        (api.gtk_style_context_add_provider_for_screen)(
            (api.gdk_screen_get_default)(),
            provider,
            600,
        );
    }
    if !error.is_null() {
        (api.g_error_free)(error);
    }
    (api.g_object_unref)(provider);
}

#[derive(Copy, Clone)]
pub enum Action {
    File = 1,
    Folder,
    Preview,
    Apply,
    Stop,
    Quit,
}
thread_local! { static EVENTS: RefCell<VecDeque<Action>> = const { RefCell::new(VecDeque::new()) }; }
unsafe extern "C" fn clicked(_: Obj, tag: Obj) {
    let a = match tag as usize {
        1 => Action::File,
        2 => Action::Folder,
        3 => Action::Preview,
        4 => Action::Apply,
        5 => Action::Stop,
        _ => return,
    };
    EVENTS.with(|q| q.borrow_mut().push_back(a));
}
unsafe extern "C" fn closing(_: Obj, _: Obj, _: Obj) -> I {
    EVENTS.with(|q| q.borrow_mut().push_back(Action::Quit));
    1 // defer destruction so the user can keep an active wallpaper
}
unsafe extern "C" fn tick(_: Obj) -> I {
    1
}
pub struct Ui {
    api: Api,
    builder: Obj,
    window: Obj,
    timer: u32,
}
impl Ui {
    pub fn new() -> Result<Self, String> {
        let api = Api::load()?;
        unsafe {
            if (api.gtk_init_check)(ptr::null_mut(), ptr::null_mut()) == 0 {
                return Err("Open LiveWall from a graphical desktop session.".into());
            }
            appearance(&api);
            let xml = include_str!("window.ui");
            let builder = (api.gtk_builder_new_from_string)(c(xml).as_ptr(), xml.len() as isize);
            if builder.is_null() {
                return Err("LiveWall could not open its window.".into());
            }
            let window = (api.gtk_builder_get_object)(builder, c("window").as_ptr());
            (api.gtk_window_set_title)(window, c("LiveWall").as_ptr());
            let ui = Self {
                api,
                builder,
                window,
                timer: 0,
            };
            for (id, action) in [
                ("file", Action::File),
                ("folder", Action::Folder),
                ("preview", Action::Preview),
                ("apply", Action::Apply),
                ("stop", Action::Stop),
            ] {
                (ui.api.g_signal_connect_data)(
                    ui.obj(id),
                    c("clicked").as_ptr(),
                    clicked as *const _,
                    action as usize as Obj,
                    ptr::null(),
                    0,
                );
            }
            (ui.api.g_signal_connect_data)(
                window,
                c("delete-event").as_ptr(),
                closing as *const _,
                ptr::null_mut(),
                ptr::null(),
                0,
            );
            Ok(ui)
        }
    }
    fn obj(&self, id: &str) -> Obj {
        let o = unsafe { (self.api.gtk_builder_get_object)(self.builder, c(id).as_ptr()) };
        assert!(!o.is_null(), "unknown GUI widget {id}");
        o
    }
    pub fn show(&self) {
        unsafe { (self.api.gtk_widget_show_all)(self.window) }
    }
    pub fn label(&self, id: &str, text: &str) {
        unsafe { (self.api.gtk_label_set_text)(self.obj(id), c(text).as_ptr()) }
    }
    pub fn button(&self, id: &str, text: &str) {
        unsafe { (self.api.gtk_button_set_label)(self.obj(id), c(text).as_ptr()) }
    }
    pub fn sensitive(&self, id: &str, on: bool) {
        unsafe { (self.api.gtk_widget_set_sensitive)(self.obj(id), on.into()) }
    }
    pub fn tooltip(&self, id: &str, text: &str) {
        unsafe { (self.api.gtk_widget_set_tooltip_text)(self.obj(id), c(text).as_ptr()) }
    }
    pub fn cover(&self, image: &str, demo: bool, web: bool) {
        unsafe {
            let page = if demo {
                (self.api.gtk_image_set_from_file)(self.obj("cover"), c(image).as_ptr());
                "demo"
            } else {
                let icon = if web {
                    "text-html-symbolic"
                } else {
                    "video-x-generic-symbolic"
                };
                (self.api.gtk_image_set_from_icon_name)(
                    self.obj("local-icon"),
                    c(icon).as_ptr(),
                    6,
                );
                "local"
            };
            (self.api.gtk_stack_set_visible_child_name)(self.obj("artwork"), c(page).as_ptr());
        }
    }
    pub fn next(&mut self, busy: bool) -> Option<Action> {
        unsafe {
            if busy && self.timer == 0 {
                self.timer = (self.api.g_timeout_add)(200, tick, ptr::null_mut());
            }
            if !busy && self.timer != 0 {
                (self.api.g_source_remove)(self.timer);
                self.timer = 0;
            }
            if let Some(a) = EVENTS.with(|q| q.borrow_mut().pop_front()) {
                return Some(a);
            }
            (self.api.g_main_context_iteration)(ptr::null_mut(), 1);
            EVENTS.with(|q| q.borrow_mut().pop_front())
        }
    }
    pub fn choose(&self, folder: bool) -> Option<PathBuf> {
        unsafe {
            let api = &self.api;
            let d = (api.gtk_file_chooser_native_new)(
                c(if folder {
                    "Choose a wallpaper folder"
                } else {
                    "Choose a wallpaper file"
                })
                .as_ptr(),
                self.window,
                if folder { 2 } else { 0 },
                c("_Choose").as_ptr(),
                c("_Cancel").as_ptr(),
            );
            (api.gtk_native_dialog_set_modal)(d, 1);
            (api.gtk_file_chooser_set_local_only)(d, 1);
            if !folder {
                // Glob alternatives preserve uppercase extensions in the chooser.
                for (name, patterns) in [
                    (
                        "Wallpapers (video, HTML or project)",
                        vec![
                            "mp4",
                            "m4v",
                            "mov",
                            "webm",
                            "mkv",
                            "avi",
                            "ogv",
                            "gif",
                            "html",
                            "htm",
                            "project.json",
                        ],
                    ),
                    ("All files", vec!["*"]),
                ] {
                    let f = (api.gtk_file_filter_new)();
                    (api.gtk_file_filter_set_name)(f, c(name).as_ptr());
                    for ext in patterns {
                        if ext == "*" || ext == "project.json" {
                            (api.gtk_file_filter_add_pattern)(f, c(ext).as_ptr());
                        } else {
                            for suffix in [ext.to_owned(), ext.to_uppercase()] {
                                (api.gtk_file_filter_add_pattern)(
                                    f,
                                    c(&format!("*.{suffix}")).as_ptr(),
                                );
                            }
                        }
                    }
                    (api.gtk_file_chooser_add_filter)(d, f);
                }
            }
            let result = if (api.gtk_native_dialog_run)(d) == -3 {
                let p = (api.gtk_file_chooser_get_filename)(d);
                if p.is_null() {
                    None
                } else {
                    let s = OsString::from_vec(CStr::from_ptr(p).to_bytes().to_vec());
                    (api.g_free)(p.cast());
                    Some(PathBuf::from(s))
                }
            } else {
                None
            };
            (api.g_object_unref)(d);
            result
        }
    }
    pub fn confirm(&self, text: &str, cancel: &str, action: &str) -> bool {
        unsafe {
            // The format is a literal: titles and filenames may contain '%'.
            let d = (self.api.gtk_message_dialog_new)(
                self.window,
                3,
                2,
                0,
                c("%s").as_ptr(),
                c(text).as_ptr(),
            );
            (self.api.gtk_dialog_add_button)(d, c(cancel).as_ptr(), -6);
            (self.api.gtk_dialog_add_button)(d, c(action).as_ptr(), -3);
            (self.api.gtk_dialog_set_default_response)(d, -6);
            let ok = (self.api.gtk_dialog_run)(d) == -3;
            (self.api.gtk_widget_destroy)(d);
            ok
        }
    }
}
impl Drop for Ui {
    fn drop(&mut self) {
        unsafe {
            if self.timer != 0 {
                (self.api.g_source_remove)(self.timer);
            }
            (self.api.gtk_widget_destroy)(self.window);
            (self.api.g_object_unref)(self.builder);
        }
    }
}
