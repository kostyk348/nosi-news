//! E2E xdg_shell: настоящий клиент создаёт toplevel, получает configure,
//! отвечает ack_configure, присылает буфер — и окно появляется в нашей сцене
//! с заголовком из `set_title`.
//!
//! Это путь, которым пойдёт Xwayland: сначала окно как xdg-toplevel,
//! потом пиксели через wl_shm.

#![cfg(target_os = "linux")]

use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use nosi_news_wayland::Host;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle};
use wayland_protocols::xdg::shell::client::{
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};

static CONFIGURED: AtomicBool = AtomicBool::new(false);
static SERIAL: AtomicU32 = AtomicU32::new(0);
static TOPLEVEL_CFG: AtomicBool = AtomicBool::new(false);

struct App;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for App {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(App: wl_compositor::WlCompositor);
impl Dispatch<wl_shm::WlShm, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &wl_shm::WlShm,
        event: wl_shm::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_shm::Event::Format { .. } = event {
            // сервер объявляет поддерживаемые форматы — принимаем
        }
    }
}
delegate_noop!(App: wl_shm_pool::WlShmPool);
delegate_noop!(App: wl_surface::WlSurface);

impl Dispatch<wl_buffer::WlBuffer, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            // клиент может переиспользовать буфер
        }
    }
}

impl Dispatch<XdgWmBase, ()> for App {
    fn event(
        state: &mut Self,
        proxy: &XdgWmBase,
        event: xdg_wm_base::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            proxy.pong(serial);
            let _ = state;
        }
    }
}

impl Dispatch<XdgSurface, ()> for App {
    fn event(
        _state: &mut Self,
        proxy: &XdgSurface,
        event: xdg_surface::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            SERIAL.store(serial, Ordering::SeqCst);
            proxy.ack_configure(serial);
            CONFIGURED.store(true, Ordering::SeqCst);
        }
    }
}

impl Dispatch<XdgToplevel, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &XdgToplevel,
        event: xdg_toplevel::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Configure { .. } = event {
            TOPLEVEL_CFG.store(true, Ordering::SeqCst);
        }
    }
}

fn memfd(size: usize) -> (std::fs::File, OwnedFd) {
    unsafe {
        let name = b"nosi-shm2\0";
        let fd = libc::memfd_create(name.as_ptr() as *const libc::c_char, libc::MFD_CLOEXEC);
        assert!(fd >= 0, "memfd_create");
        assert_eq!(libc::ftruncate(fd, size as libc::off_t), 0, "ftruncate");
        let owned = OwnedFd::from_raw_fd(fd);
        let dup = OwnedFd::from_raw_fd(libc::dup(fd));
        (std::fs::File::from(owned), dup)
    }
}

#[test]
fn xdg_toplevel_gets_configure_ack_and_pixels() {
    const W: u32 = 32;
    const H: u32 = 24;
    const STRIDE: u32 = W * 4;
    const SIZE: usize = (STRIDE * H) as usize;

    let (server_side, client_side) = UnixStream::pair().expect("socketpair");
    let mut host = Host::new().expect("display");
    host.insert_client(server_side).expect("insert client");

    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let _ = host.dispatch();
            std::thread::sleep(Duration::from_millis(1));
            if !host.state.portals.is_empty() {
                std::thread::sleep(Duration::from_millis(50));
                break;
            }
        }
        host
    });

    let conn = Connection::from_socket(client_side).expect("client conn");
    let (globals, mut queue) = registry_queue_init::<App>(&conn).expect("registry");
    let qh = queue.handle();
    let mut app = App;

    let compositor = globals.bind::<wl_compositor::WlCompositor, _, _>(&qh, 1..=4, ()).expect("compositor");
    let shm = globals.bind::<wl_shm::WlShm, _, _>(&qh, 1..=1, ()).expect("shm");
    let wm = globals
        .bind::<XdgWmBase, _, _>(&qh, 1..=1, ())
        .expect("xdg_wm_base обязателен");

    let surface = compositor.create_surface(&qh, ());
    let xdg_surface = wm.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg_surface.get_toplevel(&qh, ());
    toplevel.set_title("hello from wayland".into());
    toplevel.set_app_id("nosi.demo".into());
    surface.commit();
    conn.flush().expect("flush");

    // ждём configure (сервер обязан прислать при первом commit)
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !CONFIGURED.load(Ordering::SeqCst) {
        queue.blocking_dispatch(&mut app).ok();
    }
    assert!(CONFIGURED.load(Ordering::SeqCst), "xdg_surface.configure не пришёл");
    assert!(TOPLEVEL_CFG.load(Ordering::SeqCst), "xdg_toplevel.configure не пришёл");
    assert!(SERIAL.load(Ordering::SeqCst) > 0, "serial configure нулевой");

    // теперь пиксели
    let (file, dup) = memfd(SIZE);
    {
        let mut map = unsafe { memmap2::MmapOptions::new().len(SIZE).map_mut(&file).expect("mmap") };
        for px in map.chunks_exact_mut(4) {
            px[0] = 0; // B
            px[1] = 255; // G — зелёный
            px[2] = 0; // R
            px[3] = 255;
        }
    }
    let pool = shm.create_pool(dup.as_fd(), SIZE as i32, &qh, ());
    let buffer = pool.create_buffer(0, W as i32, H as i32, STRIDE as i32, wl_shm::Format::Argb8888, &qh, ());
    surface.attach(Some(&buffer), 0, 0);
    surface.commit();
    conn.flush().expect("flush frame");

    std::thread::sleep(Duration::from_millis(200));
    let host = server.join().expect("server thread");

    assert_eq!(host.state.portals.len(), 1, "окно доехало до сцены");
    let node = host.state.portals.node_ids()[0];
    let surf = host.state.portals.get(node).expect("пиксели");
    assert_eq!((surf.w, surf.h), (W, H));
    assert_eq!(&surf.rgba[0..4], &[0u8, 255, 0, 255], "зелёный пиксель");

    // заголовок из set_title стал текстом узла (верхний регистр)
    let i = host.state.scene.index_of(node).expect("узел сцены");
    assert!(
        host.state.scene.texts[i].contains("HELLO FROM WAYLAND"),
        "заголовок окна: {:?}",
        host.state.scene.texts[i]
    );
    let _ = file;
}
