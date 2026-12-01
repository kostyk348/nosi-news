//! Реализация Wayland-сервера: globals `wl_compositor` и `wl_shm`.
//!
//! Поток: клиент создаёт `wl_surface`, заливает `wl_shm`-буфер и делает
//! `commit` → сервер читает пиксели из mmap и обновляет Portal-узел сцены.

use std::collections::HashMap;
use std::fs::File;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};

use memmap2::MmapOptions;
use wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use wayland_server::protocol::{
    wl_buffer::{self, WlBuffer},
    wl_callback::WlCallback,
    wl_compositor::{self, WlCompositor},
    wl_region::WlRegion,
    wl_shm::{self, Format, WlShm},
    wl_shm_pool::{self, WlShmPool},
    wl_surface::{self, WlSurface},
};
use wayland_server::{Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, New, Resource, WEnum};

use nosi_l5_surface::SceneGraph;
use nosi_news_render::portal::{PixelSurface, Portals};

pub const COMPOSITOR_VERSION: u32 = 4;
pub const SHM_VERSION: u32 = 1;

#[derive(Debug)]
pub enum HostError {
    Init(String),
    Client(String),
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HostError::Init(s) => write!(f, "wayland init: {s}"),
            HostError::Client(s) => write!(f, "wayland client: {s}"),
        }
    }
}

impl std::error::Error for HostError {}

struct ClientMarker;

impl ClientData for ClientMarker {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}

pub struct State {
    pub scene: SceneGraph,
    pub portals: Portals,
    surfaces: HashMap<u32, u32>,
    next_node: u32,
}

impl State {
    pub fn new() -> Self {
        Self { scene: SceneGraph::new(), portals: Portals::new(), surfaces: HashMap::new(), next_node: 1000 }
    }

    pub fn surface_count(&self) -> usize {
        self.surfaces.len()
    }

    fn create_node(&mut self) -> u32 {
        let node = self.next_node;
        self.next_node += 1;
        let n = self.surfaces.len() as i64;
        let x = 40 + (n % 6) * 60;
        let y = 40 + (n / 6) * 50;
        self.scene.add(node, x, y, "CLIENT SURFACE");
        self.surfaces.insert(node, node);
        node
    }

    fn commit_surface(&mut self, node: u32, buffer: &WlBuffer) {
        let Some(b) = buffer.data::<BufferData>() else {
            return;
        };
        let need = b.offset + (b.stride as usize) * (b.h as usize);
        let mmap = match unsafe { MmapOptions::new().len(need).map(&*b.file) } {
            Ok(m) => m,
            Err(_) => return,
        };
        let mut rgba = Vec::with_capacity((b.w * b.h * 4) as usize);
        for y in 0..b.h as usize {
            let row = b.offset + y * b.stride as usize;
            rgba.extend_from_slice(&argb_row_to_rgba(&mmap[row..], b.w as usize, b.argb));
        }
        if let Ok(surf) = PixelSurface::new(b.w, b.h, rgba) {
            let _ = self.portals.attach(&self.scene, node, surf);
        }
        buffer.send_event(wl_buffer::Event::Release);
    }
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug)]
struct SurfaceData {
    node: u32,
    pending: Mutex<Option<WlBuffer>>,
}

struct BufferData {
    file: Arc<File>,
    offset: usize,
    w: u32,
    h: u32,
    stride: u32,
    argb: bool,
}

struct PoolData {
    file: Arc<File>,
}

impl GlobalDispatch<WlCompositor, ()> for State {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<WlCompositor>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<WlCompositor, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        _resource: &WlCompositor,
        request: wl_compositor::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_compositor::Request::CreateSurface { id } => {
                let node = state.create_node();
                data_init.init(id, SurfaceData { node, pending: Mutex::new(None) });
            }
            wl_compositor::Request::CreateRegion { id } => {
                data_init.init(id, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<WlRegion, ()> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlRegion,
        _request: <WlRegion as Resource>::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<WlSurface, SurfaceData> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        _resource: &WlSurface,
        request: wl_surface::Request,
        data: &SurfaceData,
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_surface::Request::Attach { buffer, .. } => {
                *data.pending.lock().unwrap() = buffer;
            }
            wl_surface::Request::Commit => {
                let buf = data.pending.lock().unwrap().take();
                if let Some(buf) = buf {
                    state.commit_surface(data.node, &buf);
                }
            }
            _ => {}
        }
    }
}

impl GlobalDispatch<WlShm, ()> for State {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<WlShm>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<WlShm, ()> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlShm,
        request: wl_shm::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wl_shm::Request::CreatePool { id, fd, .. } = request {
            data_init.init(id, PoolData { file: Arc::new(File::from(fd)) });
        }
    }
}

impl Dispatch<WlShmPool, PoolData> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlShmPool,
        request: wl_shm_pool::Request,
        data: &PoolData,
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wl_shm_pool::Request::CreateBuffer { id, offset, width, height, stride, format } = request {
            let argb = matches!(format, WEnum::Value(Format::Argb8888));
            data_init.init(
                id,
                BufferData {
                    file: data.file.clone(),
                    offset: offset as usize,
                    w: width as u32,
                    h: height as u32,
                    stride: stride as u32,
                    argb,
                },
            );
        }
    }
}

impl Dispatch<WlBuffer, BufferData> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlBuffer,
        _request: wl_buffer::Request,
        _data: &BufferData,
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<WlCallback, ()> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlCallback,
        _request: <WlCallback as Resource>::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}

pub struct Host {
    display: Display<State>,
    pub state: State,
}

impl Host {
    pub fn new() -> Result<Self, HostError> {
        let display = Display::<State>::new().map_err(|e| HostError::Init(e.to_string()))?;
        let handle = display.handle();
        handle.create_global::<State, WlCompositor, ()>(COMPOSITOR_VERSION, ());
        handle.create_global::<State, WlShm, ()>(SHM_VERSION, ());
        Ok(Self { display, state: State::new() })
    }

    pub fn insert_client(&mut self, stream: UnixStream) -> Result<(), HostError> {
        self.display
            .handle()
            .insert_client(stream, Arc::new(ClientMarker))
            .map(|_| ())
            .map_err(|e| HostError::Client(e.to_string()))
    }

    pub fn dispatch(&mut self) -> Result<usize, HostError> {
        let n = self
            .display
            .dispatch_clients(&mut self.state)
            .map_err(|e| HostError::Client(e.to_string()))?;
        self.display.flush_clients().map_err(|e| HostError::Client(e.to_string()))?;
        Ok(n)
    }

    pub fn pump_until(&mut self, max_iters: usize, mut done: impl FnMut(&State) -> bool) -> bool {
        for _ in 0..max_iters {
            if done(&self.state) {
                return true;
            }
            let _ = self.dispatch();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        done(&self.state)
    }
}

/// Конвертация строки ARGB8888/XRGB8888 в RGBA (чистая, тестируемая без Wayland).
pub fn argb_row_to_rgba(row: &[u8], width: usize, argb: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(width * 4);
    for x in 0..width {
        let o = x * 4;
        if o + 3 >= row.len() {
            break;
        }
        let a = if argb { row[o + 3] } else { 0xff };
        out.extend_from_slice(&[row[o + 2], row[o + 1], row[o], a]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argb_and_xrgb_rows_convert_to_rgba() {
        let row = [1u8, 2, 3, 255, 10, 20, 30, 128];
        assert_eq!(argb_row_to_rgba(&row, 2, true), vec![3, 2, 1, 255, 30, 20, 10, 128]);
        assert_eq!(argb_row_to_rgba(&row, 2, false), vec![3, 2, 1, 255, 30, 20, 10, 255]);
        assert_eq!(argb_row_to_rgba(&row[..5], 2, true).len(), 4);
    }

    #[test]
    fn host_starts_with_registered_globals() {
        let host = Host::new().expect("display");
        assert_eq!(host.state.surface_count(), 0);
        assert!(host.state.portals.is_empty());
        assert_eq!(host.state.scene.ids.len(), 0);
    }
}
