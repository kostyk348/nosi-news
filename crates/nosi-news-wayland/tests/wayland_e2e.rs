//! E2E: настоящий `wayland-client` в процессе подключается к нашему серверу,
//! создаёт `wl_surface`, заливает `wl_shm`-буфер и делает `commit`.
//! Ожидание: в сцене появляется Portal-узел с нашими пикселями.
//!
//! Тест Linux-only: Wayland работает через unix-сокеты.

#![cfg(target_os = "linux")]

use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use nosi_news_wayland::Host;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle};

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
impl Dispatch<wl_buffer::WlBuffer, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        // сервер вернул буфер — единственное ожидаемое событие
        if let wl_buffer::Event::Release = event {
            RELEASED.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

static RELEASED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
delegate_noop!(App: wl_surface::WlSurface);

fn memfd(size: usize) -> (std::fs::File, OwnedFd) {
    unsafe {
        let name = b"nosi-shm\0";
        let fd = libc::memfd_create(name.as_ptr() as *const libc::c_char, libc::MFD_CLOEXEC);
        assert!(fd >= 0, "memfd_create");
        assert_eq!(libc::ftruncate(fd, size as libc::off_t), 0, "ftruncate");
        let owned = OwnedFd::from_raw_fd(fd);
        let dup = OwnedFd::from_raw_fd(libc::dup(fd));
        (std::fs::File::from(owned), dup)
    }
}

#[test]
fn wl_shm_commit_becomes_portal_node() {
    const W: u32 = 64;
    const H: u32 = 48;
    const STRIDE: u32 = W * 4;
    const SIZE: usize = (STRIDE * H) as usize;

    let (server_side, client_side) = UnixStream::pair().expect("socketpair");
    let mut host = Host::new().expect("wayland display");
    host.insert_client(server_side).expect("insert client");

    // сервер крутится в фоне, пока клиент блокируется на roundtrip
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let _ = host.dispatch();
            std::thread::sleep(Duration::from_millis(1));
            if host.state.portals.len() > 0 {
                // ещё чуть-чуть, чтобы клиент получил release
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

    let surface = compositor.create_surface(&qh, ());
    let (file, dup) = memfd(SIZE);
    // заливка: ARGB8888 little-endian → B,G,R,A; пишем чистый синий (R=0,G=0,B=255)
    {
        let mut map = unsafe {
            memmap2::MmapOptions::new().len(SIZE).map_mut(&file).expect("mmap shm")
        };
        for px in map.chunks_exact_mut(4) {
            px[0] = 255; // B
            px[1] = 0; // G
            px[2] = 0; // R
            px[3] = 255; // A
        }
    }
    let pool = shm.create_pool(dup.as_fd(), SIZE as i32, &qh, ());
    let buffer = pool.create_buffer(0, W as i32, H as i32, STRIDE as i32, wl_shm::Format::Argb8888, &qh, ());

    surface.attach(Some(&buffer), 0, 0);
    surface.commit();
    conn.flush().expect("flush");

    // клиент ждёт release: сервер прочитал буфер и вернул его нам
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !RELEASED.load(std::sync::atomic::Ordering::SeqCst) {
        queue.blocking_dispatch(&mut app).ok();
    }
    assert!(
        RELEASED.load(std::sync::atomic::Ordering::SeqCst),
        "сервер обязан вернуть wl_buffer.release"
    );

    let host = server.join().expect("server thread");
    assert_eq!(host.state.portals.len(), 1, "один Portal-узел на поверхность");
    let node = host.state.portals.node_ids()[0];
    let surf = host.state.portals.get(node).expect("пиксели");
    assert_eq!((surf.w, surf.h), (W, H));
    // пиксель в RGBA после конвертации ARGB→RGBA: синий
    let p = &surf.rgba[0..4];
    assert_eq!(p, &[0u8, 0, 255, 255], "цвет буфера доехал до портала");

    let _ = file;
}
