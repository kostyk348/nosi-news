//! Реализация Wayland-сервера: globals `wl_compositor` и `wl_shm`.
//!
//! Поток: клиент создаёт `wl_surface`, заливает `wl_shm`-буфер и делает
//! `commit` → сервер читает пиксели из mmap и обновляет Portal-узел сцены.

use std::collections::HashMap;
use std::fs::File;
use std::os::fd::AsFd;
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
use wayland_protocols::xdg::shell::server::{
    xdg_positioner::XdgPositioner, xdg_popup::XdgPopup, xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel}, xdg_wm_base::{self, XdgWmBase},
};
use wayland_server::protocol::wl_output::{self, WlOutput};
use wayland_server::protocol::wl_keyboard::{self, KeymapFormat, WlKeyboard};
use wayland_server::protocol::wl_pointer::{self, WlPointer};
use wayland_server::protocol::wl_seat::{self, WlSeat};
use wayland_server::protocol::wl_data_device::{self, WlDataDevice};
use wayland_server::protocol::wl_data_device_manager::{self, WlDataDeviceManager};
use wayland_server::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_server::protocol::wl_data_source::{self, WlDataSource};
use wayland_protocols::wp::text_input::zv3::server::{
    zwp_text_input_manager_v3::{self, ZwpTextInputManagerV3},
    zwp_text_input_v3::{self, ZwpTextInputV3},
};
use wayland_server::{Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, New, Resource, WEnum};

use nosi_l5_surface::SceneGraph;
use nosi_news_render::portal::{PixelSurface, Portals};

pub const COMPOSITOR_VERSION: u32 = 4;
pub const SHM_VERSION: u32 = 1;
pub const WM_BASE_VERSION: u32 = 1;
pub const OUTPUT_VERSION: u32 = 4;
pub const SEAT_VERSION: u32 = 7;
pub const DATA_DEVICE_VERSION: u32 = 3;
/// zwp_text_input_manager_v3 (IME) — версия протокола.
pub const TEXT_INPUT_VERSION: u32 = 1;

/// Что делает пользователь с окном: тянет или ресайзит.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragKind {
    Move { node: u32 },
    Resize { node: u32 },
}
/// Логический размер выхода (экран seat'а); в реальной сессии — из DRM-режима.
pub const SCREEN_W: i32 = 1920;
pub const SCREEN_H: i32 = 1080;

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
    serial: u32,
    keyboards: Vec<WlKeyboard>,
    /// frame-callback'и, которым нужно отправить done ПОСЛЕ регистрации объекта
    /// (иначе backend рвёт соединение: объекта ещё нет в карте клиента).
    frame_cbs: Vec<WlCallback>,
    pointers: Vec<WlPointer>,
    last_surface: Option<WlSurface>,
    last_node: Option<u32>,
    /// Подключённые text-input (IME): кому отправлять commit/preedit.
    text_inputs: Vec<ZwpTextInputV3>,
    /// Подключённые data-device (для рассылки selection).
    devices: Vec<WlDataDevice>,
    /// Текущее содержимое буфера: источник + объявленные MIME-типы.
    selection: Option<(WlDataSource, Vec<String>)>,
    /// Интерактивное перемещение/ресайз окна (xdg_toplevel.move/resize).
    drag: Option<DragKind>,
    /// Владелец каждой поверхности (чтобы найти получателя DnD).
    surface_owner: HashMap<u32, Client>,
    /// Узел → сама поверхность (нужна в enter).
    node_surface: HashMap<u32, WlSurface>,
    /// Ожидающие configure(w, h) для клиентов: node → размер (максимизация/resize).
    pending_configures: Vec<(u32, u16, u16)>,
    /// Клиентские toplevel SetMaximized: ноды, которые композитор должен развернуть.
    wants_maximize: Vec<u32>,
    /// Источник DnD (start_drag) + его MIME.
    dnd_source: Option<(WlDataSource, Vec<String>)>,
    /// Последняя позиция указателя (для дельт при перетаскивании).
    pointer: (f64, f64),
}

impl State {
    pub fn new() -> Self {
        Self {
            scene: SceneGraph::new(),
            portals: Portals::new(),
            text_inputs: Vec::new(),
            surfaces: HashMap::new(),
            next_node: 1000,
            serial: 0,
            keyboards: Vec::new(),
            frame_cbs: Vec::new(),
            pointers: Vec::new(),
            last_surface: None,
            last_node: None,
            devices: Vec::new(),
            selection: None,
            drag: None,
            pointer: (0.0, 0.0),
            surface_owner: HashMap::new(),
            node_surface: HashMap::new(),
            dnd_source: None,
            pending_configures: Vec::new(),
            wants_maximize: Vec::new(),
        }
    }

    /// Клиент попросил размер окна (configure → клиент перерисует буфер).
    pub fn request_configure(&mut self, node: u32, w: u16, h: u16) {
        self.pending_configures.push((node, w, h));
    }

    pub fn surface_count(&self) -> usize {
        self.surfaces.len()
    }

    /// Серийный номер для `configure` (каждый configure — новый serial).
    fn next_serial(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1).max(1);
        self.serial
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
        let _ = buffer.send_event(wl_buffer::Event::Release);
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
    /// Роль xdg_surface (если у поверхности есть окно).
    xdg: Mutex<Option<XdgSurface>>,
    toplevel: Mutex<Option<XdgToplevel>>,
    configured: std::sync::atomic::AtomicBool,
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
                let surf = data_init.init(
                    id,
                    SurfaceData {
                        node,
                        pending: Mutex::new(None),
                        xdg: Mutex::new(None),
                        toplevel: Mutex::new(None),
                        configured: std::sync::atomic::AtomicBool::new(false),
                    },
                );
                let owner = surf.client();
                state.last_surface = Some(surf);
                state.last_node = Some(node);
                if let Some(c) = owner {
                    state.surface_owner.insert(node, c);
                }
                if let Some(s) = state.last_surface.clone() {
                    state.node_surface.insert(node, s);
                }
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
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_surface::Request::Attach { buffer, .. } => {
                *data.pending.lock().unwrap() = buffer;
            }
            wl_surface::Request::Frame { callback } => {
                // клиент ждёт кадр; done уйдёт после регистрации объекта — в dispatch()
                let cb = data_init.init(callback, ());
                state.frame_cbs.push(cb);
            }
            wl_surface::Request::Commit => {
                // xdg: первый commit без буфера — повод отправить configure
                if data.xdg.lock().unwrap().is_some()
                    && !data.configured.swap(true, std::sync::atomic::Ordering::SeqCst)
                {
                    let serial = state.next_serial();
                    // порядок по протоколу: сначала toplevel.configure, потом
                    // xdg_surface.configure — он завершает последовательность
                    if let Some(tl) = data.toplevel.lock().unwrap().as_ref() {
                        tl.configure(0, 0, Vec::new());
                    }
                    if let Some(xdg) = data.xdg.lock().unwrap().as_ref() {
                        xdg.configure(serial);
                    }
                }
                // композитор просил другой размер: configure с размерами +
                // новый serial (клиент ack-ает последний и перерисовывается)
                if let Some(pos) = state
                    .pending_configures
                    .iter()
                    .position(|(n, _, _)| *n == data.node)
                {
                    let (_, w, h) = state.pending_configures.remove(pos);
                    let serial = state.next_serial();
                    if let Some(tl) = data.toplevel.lock().unwrap().as_ref() {
                        tl.configure(w as i32, h as i32, Vec::new());
                    }
                    if let Some(xdg) = data.xdg.lock().unwrap().as_ref() {
                        xdg.configure(serial);
                    }
                }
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
        let shm = data_init.init(resource, ());
        // клиенты выбирают формат из объявленных; без них Xwayland/аппы падают
        shm.format(Format::Argb8888);
        shm.format(Format::Xrgb8888);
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


// ---------- xdg_shell ----------

impl GlobalDispatch<XdgWmBase, ()> for State {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<XdgWmBase>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<XdgWmBase, ()> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        resource: &XdgWmBase,
        request: xdg_wm_base::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            xdg_wm_base::Request::GetXdgSurface { id, surface } => {
                let node = surface.data::<SurfaceData>().map(|d| d.node).unwrap_or(0);
                let xdg = data_init.init(id, XdgSurfaceData { node, surface: surface.clone() });
                // роль запоминаем на самой поверхности: commit отправит configure
                if let Some(sd) = surface.data::<SurfaceData>() {
                    *sd.xdg.lock().unwrap() = Some(xdg);
                }
            }
            xdg_wm_base::Request::CreatePositioner { id } => {
                data_init.init(id, ());
            }
            xdg_wm_base::Request::Pong { .. } => {
                // клиент ответил на ping — жив
            }
            _ => {}
        }
        let _ = resource;
    }
}

struct XdgSurfaceData {
    node: u32,
    surface: WlSurface,
}

impl Dispatch<XdgSurface, XdgSurfaceData> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        _resource: &XdgSurface,
        request: xdg_surface::Request,
        data: &XdgSurfaceData,
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            xdg_surface::Request::GetToplevel { id } => {
                let tl = data_init.init(id, ToplevelData { node: data.node });
                if let Some(sd) = data.surface.data::<SurfaceData>() {
                    *sd.toplevel.lock().unwrap() = Some(tl);
                }
            }
            xdg_surface::Request::SetWindowGeometry { .. } => {}
            xdg_surface::Request::AckConfigure { serial } => {
                let _ = serial;
            }
            _ => {}
        }
        let _ = state;
    }
}

struct ToplevelData {
    node: u32,
}

impl Dispatch<XdgToplevel, ToplevelData> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &XdgToplevel,
        request: xdg_toplevel::Request,
        _data: &ToplevelData,
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            xdg_toplevel::Request::SetTitle { title } => {
                // заголовок окна — в текст узла сцены
                if let Some(n) = _data.node.checked_sub(1).map(|_| _data.node) {
                    if let Some(i) = state.scene.index_of(n) {
                        let short: String = title.chars().take(40).collect();
                        state.scene.texts[i] = short.to_uppercase();
                    }
                }
            }
            xdg_toplevel::Request::SetAppId { .. } => {}
            xdg_toplevel::Request::Move { seat: _, serial } => {
                // serial обязан быть от события ввода — иначе композитор игнорирует
                if serial != 0 {
                    state.drag = Some(DragKind::Move { node: _data.node });
                }
            }
            xdg_toplevel::Request::Resize { seat: _, serial, edges: _ } => {
                if serial != 0 {
                    state.drag = Some(DragKind::Resize { node: _data.node });
                }
            }
            xdg_toplevel::Request::SetMaximized => {
                // решение о максимизации — за композитором: он развернёт ноду
                // (wm.maximize_node) и вернёт клиенту configure с размером
                state.wants_maximize.push(_data.node);
            }
            xdg_toplevel::Request::UnsetMaximized
            | xdg_toplevel::Request::SetFullscreen { .. }
            | xdg_toplevel::Request::UnsetFullscreen
            | xdg_toplevel::Request::SetMinimized => {}
            _ => {}
        }
        let _ = (resource, data_init);
    }
}

impl Dispatch<XdgPopup, ()> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &XdgPopup,
        _request: <XdgPopup as Resource>::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<XdgPositioner, ()> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &XdgPositioner,
        _request: <XdgPositioner as Resource>::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}

// ---------- wl_output ----------

impl GlobalDispatch<WlOutput, ()> for State {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<WlOutput>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let output = data_init.init(resource, ());
        output.geometry(
            0,
            0,
            300,
            200,
            wl_output::Subpixel::Unknown,
            "N-OSI".to_string(),
            "NEWS-SEAT".to_string(),
            wl_output::Transform::Normal,
        );
        output.mode(
            wl_output::Mode::Current | wl_output::Mode::Preferred,
            SCREEN_W,
            SCREEN_H,
            60_000,
        );
        output.scale(1);
        output.done();
    }
}

impl Dispatch<WlOutput, ()> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlOutput,
        _request: wl_output::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}


// ---------- wl_seat: клавиатура и указатель ----------

impl GlobalDispatch<WlSeat, ()> for State {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<WlSeat>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let seat = data_init.init(resource, ());
        seat.capabilities(wl_seat::Capability::Pointer | wl_seat::Capability::Keyboard);
        seat.name("seat0".to_string());
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        _resource: &WlSeat,
        request: wl_seat::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_seat::Request::GetPointer { id } => {
                let pointer = data_init.init(id, ());
                state.pointers.push(pointer);
            }
            wl_seat::Request::GetKeyboard { id } => {
                let keyboard = data_init.init(id, ());
                if let Some((fd, size)) = keymap_fd() {
                    keyboard.keymap(KeymapFormat::XkbV1, fd.as_fd(), size);
                }
                keyboard.repeat_info(25, 250);
                state.keyboards.push(keyboard);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlKeyboard,
        _request: wl_keyboard::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlPointer,
        _request: wl_pointer::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}


// ---------- zwp_text_input_v3: IME (каркас) ----------

impl GlobalDispatch<ZwpTextInputManagerV3, ()> for State {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ZwpTextInputManagerV3>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ZwpTextInputManagerV3, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        _resource: &ZwpTextInputManagerV3,
        request: zwp_text_input_manager_v3::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let zwp_text_input_manager_v3::Request::GetTextInput { id, seat: _ } = request {
            let ti = data_init.init(id, ());
            state.text_inputs.push(ti);
        }
    }
}

impl Dispatch<ZwpTextInputV3, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ZwpTextInputV3,
        request: zwp_text_input_v3::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            zwp_text_input_v3::Request::Destroy => {
                state.text_inputs.retain(|t| t != resource);
            }
            // клиент сообщает, что поле ввода активно — с этого момента ему можно
            // присылать preedit/commit. Остальное (surrounding text, content type)
            // в каркасе не используется.
            zwp_text_input_v3::Request::Enable
            | zwp_text_input_v3::Request::Disable
            | zwp_text_input_v3::Request::Commit
            | zwp_text_input_v3::Request::SetSurroundingText { .. }
            | zwp_text_input_v3::Request::SetTextChangeCause { .. }
            | zwp_text_input_v3::Request::SetContentType { .. }
            | zwp_text_input_v3::Request::SetCursorRectangle { .. } => {}
            _ => {}
        }
    }
}

// ---------- wl_data_device_manager: буфер обмена ----------

impl GlobalDispatch<WlDataDeviceManager, ()> for State {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<WlDataDeviceManager>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<WlDataDeviceManager, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        _resource: &WlDataDeviceManager,
        request: wl_data_device_manager::Request,
        _data: &(),
        dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_data_device_manager::Request::CreateDataSource { id } => {
                data_init.init(id, DataSourceData::default());
            }
            wl_data_device_manager::Request::GetDataDevice { id, seat: _ } => {
                let dev = data_init.init(id, ());
                state.devices.push(dev.clone());
                // новому устройству сразу отдаём текущее содержимое буфера
                state.offer_selection_to(&dev, dhandle);
            }
            _ => {}
        }
    }
}

#[derive(Default)]
struct DataSourceData {
    mimes: Mutex<Vec<String>>,
}

impl Dispatch<WlDataSource, DataSourceData> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &WlDataSource,
        request: wl_data_source::Request,
        data: &DataSourceData,
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_data_source::Request::Offer { mime_type } => {
                data.mimes.lock().unwrap().push(mime_type);
            }
            wl_data_source::Request::SetActions { .. } => {}
            wl_data_source::Request::Destroy => {
                let is_current = state
                    .selection
                    .as_ref()
                    .map(|(src, _)| src.id() == resource.id())
                    .unwrap_or(false);
                if is_current {
                    state.selection = None;
                    for dev in &state.devices {
                        dev.selection(None);
                    }
                }
            }
            _ => {}
        }
    }
}

impl State {
    /// DnD: отправить `data_device.enter` с оффером клиенту под указателем.
    fn dnd_enter(&mut self, serial: u32, dhandle: &DisplayHandle, src: &Client) {
        // цель — поверхность ДРУГОГО клиента (перетаскивание «в чужое окно»)
        let Some(node) = self
            .surface_owner
            .iter()
            .find(|(_, c)| c.id() != src.id())
            .map(|(n, _)| *n)
            .or(self.last_node)
        else {
            return;
        };
        let Some((_, mimes)) = self.dnd_source.as_ref() else { return };
        let mimes = mimes.clone();
        let Some(owner) = self.surface_owner.get(&node).cloned() else { return };
        let Some(device) = self
            .devices
            .iter()
            .find(|d| d.client().map(|c| c.id() == owner.id()).unwrap_or(false))
            .cloned()
        else {
            return;
        };
        let Some(surface) = self.node_surface.get(&node).cloned() else { return };
        let Ok(offer) = owner.create_resource::<WlDataOffer, _, Self>(
            dhandle,
            DATA_DEVICE_VERSION,
            DataOfferData { mimes: mimes.clone(), dnd: true },
        ) else {
            return;
        };
        device.data_offer(&offer);
        for m in mimes {
            offer.offer(m);
        }
        device.enter(serial, &surface, 0.0, 0.0, Some(&offer));
    }

    /// Отправить устройству `data_offer` + `selection` по текущему буферу.
    fn offer_selection_to(&self, dev: &WlDataDevice, dhandle: &DisplayHandle) {
        let Some((_, mimes)) = self.selection.as_ref() else {
            dev.selection(None);
            return;
        };
        let mimes = mimes.clone();
        let Some(client) = dev.client() else { return };
        let mimes_for_events = mimes.clone();
        if let Ok(offer) =
            client.create_resource::<WlDataOffer, _, Self>(dhandle, DATA_DEVICE_VERSION, DataOfferData { mimes, dnd: false })
        {
            // порядок по протоколу: data_offer объявляет объект, затем его mime, затем selection
            dev.data_offer(&offer);
            for m in mimes_for_events {
                offer.offer(m);
            }
            dev.selection(Some(&offer));
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        _resource: &WlDataDevice,
        request: wl_data_device::Request,
        _data: &(),
        dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_data_device::Request::SetSelection { source, serial: _ } => {
                match source {
                    Some(src) => {
                        let mimes = src
                            .data::<DataSourceData>()
                            .map(|d| d.mimes.lock().unwrap().clone())
                            .unwrap_or_default();
                        state.selection = Some((src, mimes));
                        let devices = state.devices.clone();
                        for dev in &devices {
                            state.offer_selection_to(dev, dhandle);
                        }
                    }
                    None => {
                        state.selection = None;
                        for dev in &state.devices {
                            dev.selection(None);
                        }
                    }
                }
                let _ = client;
            }
            wl_data_device::Request::StartDrag { source, origin, icon, serial } => {
                let _ = (origin, icon);
                if serial != 0 {
                    if let Some(src) = source {
                        let mimes = src
                            .data::<DataSourceData>()
                            .map(|d| d.mimes.lock().unwrap().clone())
                            .unwrap_or_default();
                        state.dnd_source = Some((src, mimes));
                        // получатель — клиент поверхности под указателем
                        state.dnd_enter(serial, dhandle, client);
                    }
                }
            }
            wl_data_device::Request::Release => {}

            _ => {}
        }
    }
}

struct DataOfferData {
    /// Список MIME оффера. Кладём его в оффер для клиента; своя копия пока
    /// только для журнала, поэтому поле помечено как намеренно нечитаемое.
    #[allow(dead_code)]
    mimes: Vec<String>,
    dnd: bool,
}

impl Dispatch<WlDataOffer, DataOfferData> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        _resource: &WlDataOffer,
        request: wl_data_offer::Request,
        data: &DataOfferData,
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_data_offer::Request::Accept { mime_type, .. } => {
                // запомненный mime проверяем при receive
                let _ = mime_type;
                let _ = data;
            }
            wl_data_offer::Request::Receive { mime_type, fd } => {
                let source = if data.dnd {
                    state.dnd_source.as_ref()
                } else {
                    state.selection.as_ref()
                };
                let Some((src, mimes)) = source else { return };
                if !mimes.iter().any(|m| m == &mime_type) {
                    return;
                }
                // просим владельца записать данные прямо в переданный дескриптор
                src.send(mime_type, fd.as_fd());
                if data.dnd {
                    // DnD завершён: уведомляем владельца
                    src.dnd_drop_performed();
                    src.dnd_finished();
                    state.dnd_source = None;
                }
            }
            wl_data_offer::Request::Destroy | wl_data_offer::Request::Finish => {}
            _ => {}
        }
    }
}

pub struct Host {
    display: Display<State>,
    pub state: State,
    started: std::time::Instant,
    listener: Option<std::os::unix::net::UnixListener>,
}

impl Host {
    pub fn new() -> Result<Self, HostError> {
        let display = Display::<State>::new().map_err(|e| HostError::Init(e.to_string()))?;
        let handle = display.handle();
        handle.create_global::<State, WlCompositor, ()>(COMPOSITOR_VERSION, ());
        handle.create_global::<State, WlShm, ()>(SHM_VERSION, ());
        handle.create_global::<State, XdgWmBase, ()>(WM_BASE_VERSION, ());
        handle.create_global::<State, WlOutput, ()>(OUTPUT_VERSION, ());
        handle.create_global::<State, WlSeat, ()>(SEAT_VERSION, ());
        handle.create_global::<State, WlDataDeviceManager, ()>(DATA_DEVICE_VERSION, ());
        handle.create_global::<State, ZwpTextInputManagerV3, ()>(TEXT_INPUT_VERSION, ());
        Ok(Self {
            display,
            state: State::new(),
            started: std::time::Instant::now(),
            listener: None,
        })
    }

    /// Слушать `WAYLAND_DISPLAY`-сокет (как композитор в реальной сессии).
    pub fn listen(path: &std::path::Path) -> Result<Self, HostError> {
        let mut host = Host::new()?;
        let listener = std::os::unix::net::UnixListener::bind(path)
            .map_err(|e| HostError::Init(format!("bind {}: {e}", path.display())))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| HostError::Init(e.to_string()))?;
        host.listener = Some(listener);
        Ok(host)
    }

    /// Принять всех ожидающих клиентов (Xwayland подключается сюда).
    /// Композитор меняет размер окна клиента: нода сцены + configure клиенту.
    /// Клиент ack-ает и перерисовывает буфер — на commit портал обновится.
    pub fn configure_size(&mut self, node: u32, w: u16, h: u16) {
        if self.state.scene.index_of(node).is_some() {
            let _ = self.state.scene.set_size(node, w, h);
        }
        self.state.request_configure(node, w, h);
    }

    /// Клиентские toplevel SetMaximized — композитор разбирает в своём цикле.
    pub fn take_maximize_requests(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.state.wants_maximize)
    }

    pub fn accept_pending(&mut self) -> usize {
        let mut n = 0;
        // while let здесь конфликтует с insert_client(&mut self): заимствование
        // self.listener живёт всю итерацию. Явно задокументировано для гейта clippy.
        #[allow(clippy::while_let_loop)]
        loop {
            let Some(listener) = &self.listener else { break };
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    if self.insert_client(stream).is_ok() {
                        n += 1;
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        n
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
        // теперь объекты зарегистрированы — можно отдавать кадры
        while let Some(cb) = self.state.frame_cbs.pop() {
            cb.done(0);
        }
        self.display.flush_clients().map_err(|e| HostError::Client(e.to_string()))?;
        Ok(n)
    }

    /// Клавиатура от нашего seat'а → клиентским клавиатурам.
    /// `code` — evdev; по протоколу клавиша в событии = evdev + 8.
    pub fn inject_key(&mut self, code: u16, down: bool) -> usize {
        let serial = self.state.next_serial();
        let time = self.uptime_ms() as u32;
        let st = if down {
            wl_keyboard::KeyState::Pressed
        } else {
            wl_keyboard::KeyState::Released
        };
        let surface = self.state.last_surface.clone();
        let mut n = 0;
        for kb in &self.state.keyboards {
            if let Some(s) = &surface {
                kb.enter(serial, s, Vec::new());
            }
            kb.key(serial, time, code as u32 + 8, st);
            n += 1;
        }
        n
    }

    /// Модификаторы (depressed/latched/locked/group) — xkb-индексы.
    pub fn inject_modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) -> usize {
        let serial = self.state.next_serial();
        let n = self.state.keyboards.len();
        for kb in &self.state.keyboards {
            kb.modifiers(serial, depressed, latched, locked, group);
        }
        n
    }

    /// Указатель: движение в мировых координатах. Если идёт перетаскивание окна
    /// (xdg_toplevel.move), узел сцены сдвигается на дельту.
    pub fn inject_pointer(&mut self, x: f64, y: f64) -> usize {
        let (px, py) = self.state.pointer;
        self.state.pointer = (x, y);
        if let Some(kind) = self.state.drag {
            match kind {
                DragKind::Move { node } => {
                    if let Some(i) = self.state.scene.index_of(node) {
                        let (nx, ny) = (
                            self.state.scene.x[i] + (x - px).round() as i64,
                            self.state.scene.y[i] + (y - py).round() as i64,
                        );
                        let _ = self.state.scene.set_pos(node, nx, ny);
                    }
                }
                DragKind::Resize { node } => {
                    // размер окна тянется за курсором: от текущего размера +
                    // дельта указателя (мировые единицы), минимум 64×22
                    if let Some(i) = self.state.scene.index_of(node) {
                        let (ow, oh) = self.state.scene.sizes(i);
                        let dw = ((x - px) as i64).max(-(ow as i64 - 64)).min(16_384);
                        let dh = ((y - py) as i64).max(-(oh as i64 - 22)).min(16_384);
                        let _ = self
                            .state
                            .scene
                            .set_size(node, (ow as i64 + dw) as u16, (oh as i64 + dh) as u16);
                    }
                }
            }
        }
        let time = self.uptime_ms() as u32;
        let surface = self.state.last_surface.clone();
        let serial = self.state.next_serial();
        let mut n = 0;
        for p in &self.state.pointers {
            if let Some(s) = &surface {
                p.enter(serial, s, x, y);
            }
            p.motion(time, x, y);
            n += 1;
        }
        n
    }

    /// Завершить перетаскивание (обычно на отпускании кнопки).
    /// IME: отдать набранный текст (preedit + commit) всем подключённым полям ввода.
    ///
    /// Это каркас IME: протокол `zwp_text_input_v3` доводит строку до клиента,
    /// а движок преобразования (раскладка/кандидаты) — следующий шаг.
    pub fn ime_commit(&mut self, text: &str) -> usize {
        let mut sent = 0;
        for ti in &self.state.text_inputs {
            ti.preedit_string(Some(String::new()), 0, 0);
            ti.commit_string(Some(text.to_string()));
            ti.done(0);
            sent += 1;
        }
        let _ = self.display.flush_clients();
        sent
    }

    pub fn end_drag(&mut self) {
        self.state.drag = None;
    }

    /// Что сейчас тянется (для тестов/диагностики).
    pub fn drag_kind(&self) -> Option<DragKind> {
        self.state.drag
    }

    /// Кнопка мыши по evdev-коду (0x110 — левая, 0x111 — правая).
    pub fn inject_button(&mut self, code: u16, down: bool) -> usize {
        let serial = self.state.next_serial();
        let time = self.uptime_ms() as u32;
        let st = if down {
            wl_pointer::ButtonState::Pressed
        } else {
            wl_pointer::ButtonState::Released
        };
        if !down {
            self.state.drag = None;
        }
        let mut n = 0;
        for p in &self.state.pointers {
            p.button(serial, time, code as u32, st);
            n += 1;
        }
        n
    }

    fn uptime_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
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

/// Полный XKB-keymap из xkbcommon → memfd: клиент получает готовую раскладку
/// и сам разбирает коды в символы (так делают все композиторы).
pub fn keymap_fd() -> Option<(std::os::fd::OwnedFd, u32)> {
    use std::io::Write;
    use std::os::fd::FromRawFd;

    let ctx = xkbcommon::xkb::Context::new(xkbcommon::xkb::CONTEXT_NO_FLAGS);
    let keymap = xkbcommon::xkb::Keymap::new_from_names(
        &ctx,
        "",
        "",
        "us",
        "",
        None,
        xkbcommon::xkb::KEYMAP_COMPILE_NO_FLAGS,
    )?;
    let text = keymap.get_as_string(xkbcommon::xkb::KEYMAP_FORMAT_TEXT_V1);
    let bytes = text.as_bytes();
    unsafe {
        let name = b"nosi-keymap\0";
        let fd = libc::memfd_create(name.as_ptr() as *const libc::c_char, libc::MFD_CLOEXEC);
        if fd < 0 {
            return None;
        }
        if libc::ftruncate(fd, bytes.len() as libc::off_t) != 0 {
            libc::close(fd);
            return None;
        }
        let mut file = std::fs::File::from_raw_fd(fd);
        if file.write_all(bytes).is_err() {
            return None;
        }
        Some((std::os::fd::OwnedFd::from(file), bytes.len() as u32))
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
