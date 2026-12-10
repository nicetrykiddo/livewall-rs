//! Experimental Wayland placement for the web renderer. The compositor must
//! actually offer the layer-shell global; a normal window is not a fallback.
use super::{c, c_char, c_int, Api, Library, ManuallyDrop, Object};

pub(super) fn check_output(output: Option<&str>) -> Result<(), String> {
    if output.is_some() {
        return Err(
            "experimental Wayland web playback uses the compositor-selected output; omit --monitor"
                .into(),
        );
    }
    Ok(())
}

pub(super) struct LayerShell {
    init: unsafe extern "C" fn(Object),
    namespace: unsafe extern "C" fn(Object, *const c_char),
    layer: unsafe extern "C" fn(Object, c_int),
    anchor: unsafe extern "C" fn(Object, c_int, c_int),
    zone: unsafe extern "C" fn(Object, c_int),
    keyboard_mode: unsafe extern "C" fn(Object, c_int),
    input_shape: unsafe extern "C" fn(Object, Object, c_int, c_int),
    region_create: unsafe extern "C" fn() -> Object,
    region_destroy: unsafe extern "C" fn(Object),
    _library: ManuallyDrop<Library>,
}

impl LayerShell {
    /// Run after GTK has connected to the selected Wayland display.
    pub(super) unsafe fn load(api: &Api) -> Result<Self, String> {
        let library = Library::new("libgtk-layer-shell.so.0").map_err(|err| {
            format!("experimental Wayland web playback needs GTK3 gtk-layer-shell: {err}")
        })?;
        unsafe fn symbol<T: Copy>(library: &Library, name: &str) -> Result<T, String> {
            let symbol = library
                .get::<T>(name.as_bytes())
                .map_err(|err| format!("Wayland web runtime symbol {name}: {err}"))?;
            Ok(*symbol)
        }
        let is_supported: unsafe extern "C" fn() -> c_int =
            symbol(&library, "gtk_layer_is_supported")?;
        if is_supported() == 0 {
            return Err(
                "this Wayland compositor does not advertise zwlr_layer_shell_v1; no wallpaper was applied"
                    .into(),
            );
        }
        Ok(Self {
            init: symbol(&library, "gtk_layer_init_for_window")?,
            namespace: symbol(&library, "gtk_layer_set_namespace")?,
            layer: symbol(&library, "gtk_layer_set_layer")?,
            anchor: symbol(&library, "gtk_layer_set_anchor")?,
            zone: symbol(&library, "gtk_layer_set_exclusive_zone")?,
            keyboard_mode: symbol(&library, "gtk_layer_set_keyboard_mode")?,
            input_shape: symbol(&api._library, "gdk_window_input_shape_combine_region")?,
            region_create: symbol(&api._library, "cairo_region_create")?,
            region_destroy: symbol(&api._library, "cairo_region_destroy")?,
            // Gtk retains process-global callbacks into libgtk-layer-shell.
            _library: ManuallyDrop::new(library),
        })
    }

    pub(super) unsafe fn place(&self, api: &Api, window: Object) -> Result<(), String> {
        // Set the role before Gtk realizes the window; never map an xdg toplevel.
        // Values are GtkLayerShellLayer/Edge/KeyboardMode from gtk-layer-shell.h.
        (self.init)(window);
        (self.namespace)(window, c(b"livewall\0"));
        (self.layer)(window, 0); // BACKGROUND
        for edge in 0..=3 {
            (self.anchor)(window, edge, 1);
        }
        (self.zone)(window, -1); // Fill the output, including any panel-reserved area.
        (self.keyboard_mode)(window, 0); // NONE

        (api.gtk_widget_realize)(window);
        let surface = (api.gtk_widget_get_window)(window);
        if surface.is_null() {
            return Err("GTK did not realize a Wayland background window".into());
        }

        let region = (self.region_create)();
        // GTK forwards the empty input shape to wl_surface.set_input_region.
        // This lets the desktop receive pointer events through the wallpaper.
        (self.input_shape)(surface, region, 0, 0);
        (self.region_destroy)(region);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn experimental_web_output_selection_never_ignores_an_explicit_output() {
        assert!(check_output(None).is_ok());
        assert!(check_output(Some("DP-1"))
            .unwrap_err()
            .contains("omit --monitor"));
    }
}
