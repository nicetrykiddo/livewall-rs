//! Bounded read-only capability probe of the compositor we actually connect to.
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    env,
    os::unix::net::UnixStream,
    path::{Component, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};
use wayland_client::{
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_output, wl_registry},
    Connection, Dispatch, QueueHandle, WEnum,
};

const LAYER: &str = "zwlr_layer_shell_v1";
const MPVPAPER_CORE_VERSION: u32 = 4;
type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, Default)]
pub struct Output {
    pub protocol_version: u32,
    pub name: Option<String>,
    pub description: Option<String>,
    pub mode: Option<(i32, i32, i32)>,
    pub scale: Option<i32>,
}
impl Output {
    pub fn json(&self) -> Value {
        json!({"name":self.name,"description":self.description,"scale":self.scale,
             "protocol_version":self.protocol_version,
             "current_mode":self.mode.map(|(w,h,r)|json!({"width_px":w,"height_px":h,"refresh_mhz":r}))})
    }
}

#[derive(Debug, Default)]
pub struct Capabilities {
    pub compositor_version: Option<u32>,
    pub layer_shell_version: Option<u32>,
    pub outputs: BTreeMap<u32, Output>,
}
impl Capabilities {
    fn from_globals<'a>(items: impl Iterator<Item = (&'a str, u32)>) -> Self {
        let mut result = Self::default();
        for (interface, version) in items {
            if interface == LAYER && version > 0 {
                result.layer_shell_version = Some(
                    result
                        .layer_shell_version
                        .map_or(version, |v| v.max(version)),
                );
            } else if interface == "wl_compositor" {
                // The helper binds every matching global, not just the highest version.
                result.compositor_version = Some(
                    result
                        .compositor_version
                        .map_or(version, |v| v.min(version)),
                );
            }
        }
        result
    }

    // mpvpaper 1.9 binds every matching global before monitor selection:
    // https://github.com/GhostNaN/mpvpaper/blob/1.9/src/main.c#L953-L968
    pub fn mpvpaper_protocol(&self) -> Result<()> {
        if self.layer_shell_version.is_none() {
            return Err("This compositor does not advertise zwlr_layer_shell_v1.".into());
        }
        match self.compositor_version {
            None => return Err("mpvpaper needs wl_compositor v4; none was advertised.".into()),
            Some(version) if version < MPVPAPER_CORE_VERSION => {
                return Err(format!(
                    "mpvpaper needs wl_compositor v4; the compositor advertised v{version}."
                ));
            }
            Some(_) => {}
        }
        if self.outputs.is_empty() {
            return Err("mpvpaper needs at least one Wayland output; none was advertised.".into());
        }
        if let Some(output) = self
            .outputs
            .values()
            .find(|output| output.protocol_version < MPVPAPER_CORE_VERSION)
        {
            return Err(format!(
                "mpvpaper needs wl_output v4 for every output; the compositor advertised an output at v{}.",
                output.protocol_version
            ));
        }
        Ok(())
    }
}
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Capabilities {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<wl_output::WlOutput, u32> for Capabilities {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let output = state.outputs.entry(*id).or_default();
        match event {
            wl_output::Event::Name { name } => output.name = Some(name),
            wl_output::Event::Description { description } => output.description = Some(description),
            wl_output::Event::Scale { factor } => output.scale = Some(factor),
            wl_output::Event::Mode {
                flags: WEnum::Value(flags),
                width,
                height,
                refresh,
            } if flags.contains(wl_output::Mode::Current) => {
                output.mode = Some((width, height, refresh));
            }
            _ => {}
        }
    }
}

pub fn socket_path() -> Result<PathBuf> {
    // Don't consume the inherited WAYLAND_SOCKET fd during a probe. The
    // separate renderer needs to establish its own compositor connection.
    let display = env::var_os("WAYLAND_DISPLAY").filter(|s| !s.is_empty());
    if display.is_none() && env::var_os("WAYLAND_SOCKET").is_some() {
        return Err("Set WAYLAND_DISPLAY to a reconnectable compositor socket; an inherited socket FD alone cannot start a separate renderer.".into());
    }
    let path = PathBuf::from(display.unwrap_or_else(|| "wayland-0".into()));
    if path.is_absolute() {
        return Ok(path);
    }
    if !path.components().all(|p| matches!(p, Component::Normal(_))) {
        return Err("Invalid relative WAYLAND_DISPLAY.".into());
    }
    let runtime = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or("XDG_RUNTIME_DIR must be an absolute path for a relative WAYLAND_DISPLAY.")?;
    Ok(runtime.join(path))
}

fn registry() -> Result<Capabilities> {
    let path = socket_path()?;
    let socket = UnixStream::connect(&path).map_err(|e| {
        format!(
            "Could not open native Wayland socket {}: {e}",
            path.display()
        )
    })?;
    registry_socket(socket)
}

fn registry_socket(socket: UnixStream) -> Result<Capabilities> {
    let conn = Connection::from_socket(socket)
        .map_err(|err| format!("Could not connect to native Wayland: {err}"))?;
    let (globals, mut events) = registry_queue_init::<Capabilities>(&conn)
        .map_err(|err| format!("Could not read native Wayland globals: {err}"))?;
    let list = globals.contents().clone_list();
    let mut result =
        Capabilities::from_globals(list.iter().map(|g| (g.interface.as_str(), g.version)));
    let queue = events.handle();
    for output in list.iter().filter(|g| g.interface == "wl_output") {
        result.outputs.insert(
            output.name,
            Output {
                protocol_version: output.version,
                ..Output::default()
            },
        );
        if output.version == 0 {
            continue;
        }
        globals.registry().bind::<wl_output::WlOutput, _, _>(
            output.name,
            output.version.min(4),
            &queue,
            output.name,
        );
    }
    if !result.outputs.is_empty() {
        events
            .roundtrip(&mut result)
            .map_err(|e| format!("Could not query Wayland outputs: {e}"))?;
    }
    Ok(result)
}

pub fn probe() -> Result<Capabilities> {
    // Round trips use an event queue and never alter the desktop. A broken
    // compositor cannot make doctor/play hang indefinitely at discovery.
    let (tx, rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("livewall-wayland-probe".into())
        .spawn(move || {
            let _ = tx.send(registry());
        })
        .map_err(|e| format!("Could not start the Wayland probe: {e}"))?;
    rx.recv_timeout(Duration::from_secs(3))
        .map_err(|e| format!("Native Wayland probe did not respond: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_layer_shell_global_is_required() {
        assert_eq!(
            Capabilities::from_globals([("wl_output", 4), ("xdg_wm_base", 6)].into_iter())
                .layer_shell_version,
            None
        );
        assert_eq!(
            Capabilities::from_globals(
                [("zwlr_layer_shell_v1", 0), ("zwlr_layer_shell_v1", 4)].into_iter()
            )
            .layer_shell_version,
            Some(4)
        );
    }
}

#[cfg(test)]
mod wire_tests {
    use super::*;
    use std::io::{Read, Write};

    fn packet(socket: &mut UnixStream, id: u32, op: u16, body: &[u8]) {
        let header = ((8 + body.len() as u32) << 16) | u32::from(op);
        socket.write_all(&id.to_ne_bytes()).unwrap();
        socket.write_all(&header.to_ne_bytes()).unwrap();
        socket.write_all(body).unwrap();
    }
    fn word(n: u32) -> [u8; 4] {
        n.to_ne_bytes()
    }
    fn string(text: &str) -> Vec<u8> {
        let mut blob = word(text.len() as u32 + 1).to_vec();
        blob.extend_from_slice(text.as_bytes());
        blob.push(0);
        while blob.len() % 4 != 0 {
            blob.push(0);
        }
        blob
    }
    fn global(socket: &mut UnixStream, registry: u32, id: u32, interface: &str, version: u32) {
        let mut data = word(id).to_vec();
        data.extend(string(interface));
        data.extend(word(version));
        packet(socket, registry, 0, &data);
    }
    fn take_u32(buf: &[u8]) -> u32 {
        u32::from_ne_bytes(buf[..4].try_into().unwrap())
    }
    fn mock_registry(
        endpoint: UnixStream,
        with_layer: bool,
        compositor_version: u32,
        output_versions: &[u32],
    ) {
        let mut s = endpoint;
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut known_registry = None;
        loop {
            let mut head = [0; 8];
            let Err(_) = s.read_exact(&mut head) else {
                let id = take_u32(&head);
                let descriptor = take_u32(&head[4..]);
                let len = (descriptor >> 16) as usize;
                let op = descriptor as u16;
                assert!((8..512).contains(&len));
                let mut args = vec![0; len - 8];
                s.read_exact(&mut args).unwrap();
                let object = take_u32(&args);
                if (id, op) == (1, 1) {
                    known_registry = Some(object);
                    global(&mut s, object, 100, "wl_compositor", compositor_version);
                    if with_layer {
                        global(&mut s, object, 99, "zwlr_layer_shell_v1", 4);
                    }
                    for (i, version) in output_versions.iter().enumerate() {
                        global(&mut s, object, 101 + i as u32, "wl_output", *version);
                    }
                } else if (id, op) == (1, 0) {
                    packet(&mut s, object, 0, &word(0));
                    packet(&mut s, 1, 1, &word(object));
                } else if Some(id) == known_registry && op == 0 {
                    let version = output_versions[(object - 101) as usize];
                    let bound = take_u32(&args[args.len() - 8..]);
                    assert_eq!(bound, version.min(4), "bind only the advertised version");
                    let output = take_u32(&args[args.len() - 4..]);
                    packet(
                        &mut s,
                        output,
                        1,
                        &[word(1), word(1920), word(1080), word(60000)].concat(),
                    );
                    if bound >= 4 {
                        packet(&mut s, output, 4, &string("VIRTUAL-1"));
                        packet(&mut s, output, 5, &string("Synthetic output"));
                    }
                    if bound >= 2 {
                        packet(&mut s, output, 3, &word(1));
                        packet(&mut s, output, 2, &[]);
                    }
                } else {
                    panic!("unexpected mock Wayland request: id={id}, opcode={op}");
                }
                continue;
            };
            break;
        }
    }
    #[test]
    fn sockets_supply_protocol_globals_and_native_output_events() {
        for layer in [false, true] {
            let (client, server) = UnixStream::pair().unwrap();
            let task = thread::spawn(move || mock_registry(server, layer, 6, &[4]));
            let caps = registry_socket(client).unwrap();
            task.join().unwrap();
            assert_eq!(caps.layer_shell_version, layer.then_some(4));
            assert_eq!(caps.compositor_version, Some(6));
            assert_eq!(caps.mpvpaper_protocol().is_ok(), layer);
            let out = &caps.outputs[&101];
            assert_eq!(out.name.as_deref(), Some("VIRTUAL-1"));
            assert_eq!(out.protocol_version, 4);
            assert_eq!(out.mode, Some((1920, 1080, 60000)));
            assert_eq!(out.scale, Some(1));
        }
    }

    #[test]
    fn mpvpaper_eligibility_uses_actual_compositor_and_all_output_versions() {
        let cases: &[(u32, &[u32], &str)] = &[
            (3, &[4], "wl_compositor v4"),
            (6, &[3, 4], "wl_output v4"),
            (4, &[4, 1], "wl_output v4"),
            (4, &[], "at least one"),
        ];
        for &(compositor, versions, error) in cases {
            let (client, server) = UnixStream::pair().unwrap();
            let task = thread::spawn(move || mock_registry(server, true, compositor, versions));
            let caps = registry_socket(client).unwrap();
            task.join().unwrap();
            assert_eq!(caps.layer_shell_version, Some(4));
            assert_eq!(caps.compositor_version, Some(compositor));
            assert_eq!(
                caps.outputs
                    .values()
                    .map(|output| output.protocol_version)
                    .collect::<Vec<_>>(),
                versions
            );
            assert!(caps.mpvpaper_protocol().unwrap_err().contains(error));
        }
    }
}
