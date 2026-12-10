use super::typeface::Typeface;
use crate::library::{Fit, Preferences};
use libloading::Library;
use std::{
    cell::{Cell, RefCell},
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

#[repr(C)]
struct GSList {
    data: Obj,
    next: *mut GSList,
}

macro_rules! bindings {
    ($(fn $name:ident($($arg:ty),* $(; $v:tt)? ) $(-> $ret:ty)?;)*) => {
        struct Api {
            $($name: unsafe extern "C" fn($($arg),* $(, $v)? ) $(-> $ret)?,)*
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
    fn gtk_widget_get_style_context(Obj)->Obj;
    fn gtk_style_context_add_class(Obj,Str);
    fn gtk_stack_set_visible_child_name(Obj,Str);
    fn g_free(Obj);
    fn g_slist_free(*mut GSList);
    fn gtk_label_new(Str)->Obj;
    fn gtk_label_set_xalign(Obj,f32);
    fn gtk_label_set_ellipsize(Obj,I);
    fn gtk_label_set_max_width_chars(Obj,I);
    fn gtk_list_box_insert(Obj,Obj,I);
    fn gtk_widget_get_parent(Obj)->Obj;
    fn gtk_list_box_select_row(Obj,Obj);
    fn gtk_list_box_get_selected_row(Obj)->Obj;
    fn gtk_list_box_row_get_index(Obj)->I;
    fn gtk_entry_get_text(Obj)->Str;
    fn gtk_entry_set_text(Obj,Str);
    fn gtk_file_chooser_set_select_multiple(Obj,I);
    fn gtk_file_chooser_get_filenames(Obj)->*mut GSList;
    fn gtk_combo_box_get_active(Obj)->I;
    fn gtk_combo_box_set_active(Obj,I);
    fn gtk_combo_box_text_append_text(Obj,Str);
    fn gtk_combo_box_text_remove_all(Obj);
    fn gtk_toggle_button_get_active(Obj)->I;
    fn gtk_toggle_button_set_active(Obj,I);
    fn gtk_spin_button_get_value_as_int(Obj)->I;
    fn gtk_spin_button_set_value(Obj,f64);
    fn gtk_widget_set_visible(Obj,I);
    fn gtk_label_set_mnemonic_widget(Obj,Obj);
    fn g_timeout_add(u32,unsafe extern "C" fn(Obj)->I,Obj)->u32;
    fn g_source_remove(u32)->I;
    fn g_idle_add(unsafe extern "C" fn(Obj)->I,Obj)->u32;
    fn gtk_expander_get_expanded(Obj)->I;
    fn gtk_widget_get_visible(Obj)->I;
    fn gtk_widget_translate_coordinates(Obj,Obj,I,I,*mut I,*mut I)->I;
    fn gtk_scrolled_window_get_vadjustment(Obj)->Obj;
    fn gtk_adjustment_get_page_size(Obj)->f64;
    fn gtk_adjustment_get_value(Obj)->f64;
    fn gtk_adjustment_set_value(Obj,f64);
    fn g_main_context_iteration(Obj,I)->I;
    fn g_signal_connect_data(Obj,Str,*const c_void,Obj,*const c_void,I)->c_ulong;
    fn gtk_widget_set_sensitive(Obj,I);
    fn gtk_widget_set_tooltip_text(Obj,Str);
    fn gtk_widget_show_all(Obj);
    fn gtk_window_set_title(Obj,Str);
    fn gtk_widget_destroy(Obj);
    fn gtk_label_set_text(Obj,Str);
    fn gtk_button_set_label(Obj,Str);
    fn gtk_widget_queue_draw(Obj);
    fn gtk_widget_get_allocated_width(Obj)->I;
    fn gtk_widget_set_size_request(Obj,I,I);
    fn gtk_widget_get_allocated_height(Obj)->I;
    fn gdk_pixbuf_new_from_file(Str,*mut Obj)->Obj;
    fn gdk_pixbuf_get_width(Obj)->I;
    fn gdk_pixbuf_get_height(Obj)->I;
    fn gdk_cairo_set_source_pixbuf(Obj,Obj,f64,f64);
    fn cairo_save(Obj);
    fn cairo_restore(Obj);
    fn cairo_translate(Obj,f64,f64);
    fn cairo_scale(Obj,f64,f64);
    fn cairo_paint(Obj);
    fn gdk_screen_get_primary_monitor(Obj)->I;
    fn gdk_screen_get_monitor_workarea(Obj,I,*mut Geometry);
    fn gtk_window_get_default_size(Obj,*mut I,*mut I);
    fn gtk_window_set_default_size(Obj,I,I);
    fn gtk_image_set_from_icon_name(Obj,Str,I);
    fn gtk_file_chooser_native_new(Str,Obj,I,Str,Str)->Obj;
    fn gtk_native_dialog_set_modal(Obj,I);
    fn gtk_native_dialog_run(Obj)->I;
    fn gtk_file_chooser_set_local_only(Obj,I);
    fn gtk_file_filter_new()->Obj;
    fn gtk_file_filter_set_name(Obj,Str);
    fn gtk_file_filter_add_pattern(Obj,Str);
    fn gtk_file_chooser_add_filter(Obj,Obj);
    fn gtk_message_dialog_new(Obj,I,I,I,Str; ...)->Obj;
    fn gtk_dialog_add_button(Obj,Str,I)->Obj;
    fn gtk_dialog_set_default_response(Obj,I);
    fn gtk_dialog_run(Obj)->I;
}
#[repr(C)]
#[derive(Default)]
struct Geometry {
    x: I,
    y: I,
    width: I,
    height: I,
}

struct CoverArt {
    pixbuf: Cell<Obj>,
    widget_width: unsafe extern "C" fn(Obj) -> I,
    widget_height: unsafe extern "C" fn(Obj) -> I,
    image_width: unsafe extern "C" fn(Obj) -> I,
    image_height: unsafe extern "C" fn(Obj) -> I,
    source: unsafe extern "C" fn(Obj, Obj, f64, f64),
    save: unsafe extern "C" fn(Obj),
    restore: unsafe extern "C" fn(Obj),
    translate: unsafe extern "C" fn(Obj, f64, f64),
    scale: unsafe extern "C" fn(Obj, f64, f64),
    paint: unsafe extern "C" fn(Obj),
}
impl CoverArt {
    fn new(api: &Api) -> Self {
        Self {
            pixbuf: Cell::new(ptr::null_mut()),
            widget_width: api.gtk_widget_get_allocated_width,
            widget_height: api.gtk_widget_get_allocated_height,
            image_width: api.gdk_pixbuf_get_width,
            image_height: api.gdk_pixbuf_get_height,
            source: api.gdk_cairo_set_source_pixbuf,
            save: api.cairo_save,
            restore: api.cairo_restore,
            translate: api.cairo_translate,
            scale: api.cairo_scale,
            paint: api.cairo_paint,
        }
    }
}
unsafe extern "C" fn draw_cover(widget: Obj, cr: Obj, data: Obj) -> I {
    let art = &*data.cast::<CoverArt>();
    let image = art.pixbuf.get();
    if image.is_null() {
        return 0;
    }
    let (w, h) = (
        f64::from((art.widget_width)(widget)),
        f64::from((art.widget_height)(widget)),
    );
    let (iw, ih) = (
        f64::from((art.image_width)(image)),
        f64::from((art.image_height)(image)),
    );
    let scale = (w / iw).min(h / ih).min(1.0);
    (art.save)(cr);
    (art.translate)(cr, (w - iw * scale) / 2.0, (h - ih * scale) / 2.0);
    (art.scale)(cr, scale, scale);
    (art.source)(cr, image, 0.0, 0.0);
    (art.paint)(cr);
    (art.restore)(cr);
    0
}
unsafe fn clamp_initial_size(api: &Api, window: Obj, cover: Obj) {
    let screen = (api.gdk_screen_get_default)();
    let mut bounds = Geometry::default();
    (api.gdk_screen_get_monitor_workarea)(
        screen,
        (api.gdk_screen_get_primary_monitor)(screen).max(0),
        &mut bounds,
    );
    if (300..550).contains(&bounds.height) {
        (api.gtk_widget_set_size_request)(cover, -1, bounds.height / 3);
    }
    if bounds.width > 40 && bounds.height > 70 {
        let (mut width, mut height) = (0, 0);
        (api.gtk_window_get_default_size)(window, &mut width, &mut height);
        (api.gtk_window_set_default_size)(
            window,
            width.min(bounds.width - 16),
            height.min(bounds.height - 56),
        );
    }
}

fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "�")).unwrap()
}

unsafe fn appearance(api: &Api) -> bool {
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
        return false;
    }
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
    true
}

#[derive(Copy, Clone)]
pub enum Action {
    File = 1,
    Folder,
    Preview,
    Apply,
    Stop,
    Remove,
    SaveSettings,
    ResetSettings,
    Search,
    Select,
    Activate,
    SettingsChanged,
    RevealSettings,
    Quit,
}
thread_local! {
    static EVENTS: RefCell<VecDeque<Action>> = const { RefCell::new(VecDeque::new()) };
    static ACTIVATED_ROW: Cell<Obj> = const { Cell::new(ptr::null_mut()) };
}
unsafe extern "C" fn clicked(_: Obj, tag: Obj) {
    let a = match tag as usize {
        1 => Action::File,
        2 => Action::Folder,
        3 => Action::Preview,
        4 => Action::Apply,
        5 => Action::Stop,
        6 => Action::Remove,
        7 => Action::SaveSettings,
        8 => Action::ResetSettings,
        9 => Action::Search,
        _ => return,
    };
    EVENTS.with(|q| q.borrow_mut().push_back(a));
}
unsafe extern "C" fn row_changed(_: Obj, _: Obj, _: Obj) {
    EVENTS.with(|q| q.borrow_mut().push_back(Action::Select));
}
unsafe extern "C" fn row_activated(_: Obj, row: Obj, _: Obj) {
    ACTIVATED_ROW.with(|target| target.set(row));
    EVENTS.with(|q| q.borrow_mut().push_back(Action::Activate));
}
unsafe extern "C" fn settings_changed(_: Obj, _: Obj, _: Obj) {
    EVENTS.with(|events| events.borrow_mut().push_back(Action::SettingsChanged));
}
unsafe extern "C" fn reveal_settings_event(_: Obj) -> I {
    EVENTS.with(|events| events.borrow_mut().push_back(Action::RevealSettings));
    0
}
unsafe extern "C" fn closing(_: Obj, _: Obj, _: Obj) -> I {
    EVENTS.with(|q| q.borrow_mut().push_back(Action::Quit));
    1
}
unsafe extern "C" fn tick(_: Obj) -> I {
    1
}
pub struct Ui {
    api: Api,
    builder: Obj,
    window: Obj,
    timer: u32,
    rows: RefCell<Vec<(Obj, Obj)>>,
    _typeface: Option<Typeface>,
    art: Box<CoverArt>,
    monitor_values: RefCell<Vec<Option<String>>>,
}
impl Ui {
    pub fn new() -> Result<Self, String> {
        let api = Api::load()?;
        unsafe {
            if (api.gtk_init_check)(ptr::null_mut(), ptr::null_mut()) == 0 {
                return Err("Open LiveWall from a graphical desktop session.".into());
            }
            let typeface = appearance(&api).then(Typeface::load).flatten();
            let xml = include_str!("window.ui");
            let builder = (api.gtk_builder_new_from_string)(c(xml).as_ptr(), xml.len() as isize);
            if builder.is_null() {
                return Err("LiveWall could not open its window.".into());
            }
            let window = (api.gtk_builder_get_object)(builder, c("window").as_ptr());
            (api.gtk_window_set_title)(window, c("LiveWall").as_ptr());
            let cover = (api.gtk_builder_get_object)(builder, c("cover").as_ptr());
            clamp_initial_size(&api, window, cover);
            if typeface.as_ref().is_some_and(Typeface::usable) {
                (api.gtk_style_context_add_class)(
                    (api.gtk_widget_get_style_context)(window),
                    c("bundled-type").as_ptr(),
                );
            }
            let ui = Self {
                art: Box::new(CoverArt::new(&api)),
                api,
                builder,
                window,
                timer: 0,
                rows: RefCell::default(),
                _typeface: typeface,
                monitor_values: RefCell::default(),
            };
            (ui.api.g_signal_connect_data)(
                ui.obj("cover"),
                c("draw").as_ptr(),
                draw_cover as *const _,
                (&*ui.art as *const CoverArt).cast_mut().cast(),
                ptr::null(),
                0,
            );
            for (id, action) in [
                ("file", Action::File),
                ("folder", Action::Folder),
                ("preview", Action::Preview),
                ("apply", Action::Apply),
                ("stop", Action::Stop),
                ("remove", Action::Remove),
                ("save-settings", Action::SaveSettings),
                ("reset-settings", Action::ResetSettings),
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
                ui.obj("search"),
                c("search-changed").as_ptr(),
                clicked as *const _,
                Action::Search as usize as Obj,
                ptr::null(),
                0,
            );
            (ui.api.g_signal_connect_data)(
                ui.obj("library"),
                c("row-selected").as_ptr(),
                row_changed as *const _,
                ptr::null_mut(),
                ptr::null(),
                0,
            );
            for (label, control) in [
                ("fit-label", "fit"),
                ("volume-label", "volume"),
                ("speed-label", "speed"),
                ("monitor-label", "monitor"),
            ] {
                (ui.api.gtk_label_set_mnemonic_widget)(ui.obj(label), ui.obj(control));
            }
            (ui.api.g_signal_connect_data)(
                ui.obj("library"),
                c("row-activated").as_ptr(),
                row_activated as *const _,
                ptr::null_mut(),
                ptr::null(),
                0,
            );
            (ui.api.g_signal_connect_data)(
                ui.obj("settings"),
                c("notify::expanded").as_ptr(),
                settings_changed as *const _,
                ptr::null_mut(),
                ptr::null(),
                0,
            );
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
                if self.art.pixbuf.get().is_null() {
                    let pixbuf =
                        (self.api.gdk_pixbuf_new_from_file)(c(image).as_ptr(), ptr::null_mut());
                    self.art.pixbuf.set(pixbuf);
                    (self.api.gtk_widget_queue_draw)(self.obj("cover"));
                }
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
    pub fn library(&self, items: &[String], selected: Option<usize>) {
        ACTIVATED_ROW.with(|target| target.set(ptr::null_mut()));
        unsafe {
            let list = self.obj("library");
            let mut rows = self.rows.borrow_mut();
            for (row, _) in rows.drain(..) {
                (self.api.gtk_widget_destroy)(row);
            }
            for (index, title) in items.iter().enumerate() {
                let label = (self.api.gtk_label_new)(c(title).as_ptr());
                (self.api.gtk_label_set_xalign)(label, 0.0);
                (self.api.gtk_label_set_ellipsize)(label, 3);
                (self.api.gtk_label_set_max_width_chars)(label, 24);
                (self.api.gtk_list_box_insert)(list, label, -1);
                let row = (self.api.gtk_widget_get_parent)(label);
                (self.api.gtk_widget_set_tooltip_text)(row, c(title).as_ptr());
                (self.api.gtk_widget_show_all)(row);
                if Some(index) == selected {
                    (self.api.gtk_list_box_select_row)(list, row);
                }
                rows.push((row, label));
            }
        }
    }
    pub fn library_label(&self, index: usize, name: &str, active: bool) {
        if let Some(&(row, label)) = self.rows.borrow().get(index) {
            let title = if active {
                format!("●  {name}")
            } else {
                name.to_owned()
            };
            let tooltip = if active {
                format!("{name} is the active wallpaper.")
            } else {
                format!("Double-click or press Enter to apply {name}.")
            };
            unsafe {
                (self.api.gtk_label_set_text)(label, c(&title).as_ptr());
                (self.api.gtk_widget_set_tooltip_text)(row, c(&tooltip).as_ptr());
            }
        }
    }
    pub fn activated_row(&self) -> Option<usize> {
        let target = ACTIVATED_ROW.with(|target| target.replace(ptr::null_mut()));
        self.rows
            .borrow()
            .iter()
            .position(|&(row, _)| row == target)
    }
    pub fn selected_row(&self) -> Option<usize> {
        unsafe {
            let row = (self.api.gtk_list_box_get_selected_row)(self.obj("library"));
            (!row.is_null()).then(|| (self.api.gtk_list_box_row_get_index)(row) as usize)
        }
    }
    pub fn search(&self) -> String {
        unsafe {
            CStr::from_ptr((self.api.gtk_entry_get_text)(self.obj("search")))
                .to_string_lossy()
                .into_owned()
        }
    }
    pub fn clear_search(&self) {
        unsafe {
            (self.api.gtk_entry_set_text)(self.obj("search"), c("").as_ptr());
        }
    }
    pub fn populate_settings(
        &self,
        p: &Preferences,
        outputs: &[String],
        video: bool,
        can_target: bool,
    ) {
        unsafe {
            (self.api.gtk_widget_set_visible)(self.obj("video-options"), video.into());
            (self.api.gtk_widget_set_visible)(self.obj("monitor-row"), can_target.into());
            (self.api.gtk_combo_box_set_active)(
                self.obj("fit"),
                if p.fit == Fit::Contain { 1 } else { 0 },
            );
            (self.api.gtk_spin_button_set_value)(self.obj("volume"), f64::from(p.volume));
            (self.api.gtk_spin_button_set_value)(self.obj("speed"), f64::from(p.speed));
            for (id, active) in [
                ("audio", p.audio),
                ("loop", p.loop_video),
                ("software", p.software),
            ] {
                (self.api.gtk_toggle_button_set_active)(self.obj(id), active.into());
            }
            let monitor = self.obj("monitor");
            (self.api.gtk_combo_box_text_remove_all)(monitor);
            let mut choices = self.monitor_values.borrow_mut();
            choices.clear();
            choices.push(None);
            (self.api.gtk_combo_box_text_append_text)(monitor, c("All screens").as_ptr());
            for output in outputs {
                choices.push(Some(output.clone()));
                (self.api.gtk_combo_box_text_append_text)(monitor, c(output).as_ptr());
            }
            let mut index = choices.iter().position(|output| output == &p.monitor);
            if index.is_none() {
                if let Some(name) = p.monitor.as_ref() {
                    index = Some(choices.len());
                    choices.push(Some(name.clone()));
                    let shown: String = name.chars().take(32).collect();
                    let label = format!("{shown} (disconnected)");
                    (self.api.gtk_combo_box_text_append_text)(monitor, c(&label).as_ptr());
                }
            }
            (self.api.gtk_combo_box_set_active)(monitor, index.unwrap_or_default() as I);
        }
    }
    pub fn read_settings(&self, video: bool, can_target: bool) -> Preferences {
        let mut p = Preferences::default();
        unsafe {
            if video {
                p.fit = if (self.api.gtk_combo_box_get_active)(self.obj("fit")) == 1 {
                    Fit::Contain
                } else {
                    Fit::Cover
                };
                p.volume = (self.api.gtk_spin_button_get_value_as_int)(self.obj("volume")) as u8;
                p.speed = (self.api.gtk_spin_button_get_value_as_int)(self.obj("speed")) as u16;
                p.audio = (self.api.gtk_toggle_button_get_active)(self.obj("audio")) != 0;
                p.loop_video = (self.api.gtk_toggle_button_get_active)(self.obj("loop")) != 0;
                p.software = (self.api.gtk_toggle_button_get_active)(self.obj("software")) != 0;
            }
            if can_target {
                let idx = (self.api.gtk_combo_box_get_active)(self.obj("monitor"));
                p.monitor = self
                    .monitor_values
                    .borrow()
                    .get(idx as usize)
                    .cloned()
                    .flatten();
            }
        }
        p
    }
    pub fn queue_settings_reveal(&self) {
        unsafe {
            if (self.api.gtk_expander_get_expanded)(self.obj("settings")) != 0 {
                (self.api.g_idle_add)(reveal_settings_event, ptr::null_mut());
            }
        }
    }
    pub fn reveal_settings(&self) {
        unsafe {
            if (self.api.gtk_expander_get_expanded)(self.obj("settings")) == 0 {
                return;
            }
            let first = self.obj(
                if (self.api.gtk_widget_get_visible)(self.obj("video-options")) != 0 {
                    "fit"
                } else {
                    "monitor"
                },
            );
            let pane = self.obj("detail-scroll");
            let (mut x, mut y) = (0, 0);
            if (self.api.gtk_widget_translate_coordinates)(first, pane, 0, 0, &mut x, &mut y) == 0 {
                return;
            }
            let adjust = (self.api.gtk_scrolled_window_get_vadjustment)(pane);
            let bottom = f64::from(y + (self.api.gtk_widget_get_allocated_height)(first) + 10);
            let extra = bottom - (self.api.gtk_adjustment_get_page_size)(adjust);
            if extra > 0.0 {
                (self.api.gtk_adjustment_set_value)(
                    adjust,
                    (self.api.gtk_adjustment_get_value)(adjust) + extra,
                );
            }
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
    pub fn choose(&self, folder: bool) -> Vec<PathBuf> {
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
                (api.gtk_file_chooser_set_select_multiple)(d, 1);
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
            let mut result = Vec::new();
            if (api.gtk_native_dialog_run)(d) == -3 {
                let list = (api.gtk_file_chooser_get_filenames)(d);
                let mut cursor = list;
                while !cursor.is_null() {
                    let path = (*cursor).data;
                    if !path.is_null() {
                        let name =
                            OsString::from_vec(CStr::from_ptr(path.cast()).to_bytes().to_vec());
                        (api.g_free)(path);
                        result.push(PathBuf::from(name));
                    }
                    cursor = (*cursor).next;
                }
                (api.g_slist_free)(list);
            }
            (api.g_object_unref)(d);
            result
        }
    }
    pub fn confirm(&self, text: &str, cancel: &str, action: &str) -> bool {
        unsafe {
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
            let pixbuf = self.art.pixbuf.get();
            if !pixbuf.is_null() {
                (self.api.g_object_unref)(pixbuf);
            }
        }
    }
}
