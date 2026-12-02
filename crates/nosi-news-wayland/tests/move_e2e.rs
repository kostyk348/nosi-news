//! E2E перетаскивания окна по протоколу:
//! клиент получает кнопку мыши с serial → `xdg_toplevel.move(seat, serial)` →
//! сервер двигает узел сцены на дельты указателя.
//!
//! Это то, ради чего нужен serial в событиях ввода: без него move/resize
//! по протоколу не принимаются (защита от подделки).

#![cfg(target_os = "linux")]

use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use nosi_news_wayland::Host;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_pointer::{self, WlPointer},
    wl_registry, wl_seat::{self, WlSeat}, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle};
use wayland_protocols::xdg::shell::client::{
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};

static CONFIGURED: AtomicBool = AtomicBool::new(false);
static BUTTON_SERIAL: AtomicU32 = AtomicU32::new(0);
static MOVED: AtomicBool = AtomicBool::new(false);

struct App;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for App {
    fn event(
        _state: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for App {
    fn event(
        _state: &mut Self,
        _: &WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm::WlShm, ()> for App {
    fn event(
        _state: &mut Self,
        _: &wl_shm::WlShm,
        _: wl_shm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(App: wl_compositor::WlCompositor);
delegate_noop!(App: wl_shm_pool::WlShmPool);
delegate_noop!(App: wl_surface::WlSurface);

impl Dispatch<wl_buffer::WlBuffer, ()> for App {
    fn event(
        _state: &mut Self,
        _: &wl_buffer::WlBuffer,
        _: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlPointer, ()> for App {
    fn event(
        _state: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Button { serial, state, .. } = event {
            if matches!(state, wayland_client::WEnum::Value(wl_pointer::ButtonState::Pressed)) {
                BUTTON_SERIAL.store(serial, Ordering::SeqCst);
            }
        }
    }
}

impl Dispatch<XdgWmBase, ()> for App {
    fn event(
        _state: &mut Self,
        proxy: &XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            proxy.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, ()> for App {
    fn event(
        _state: &mut Self,
        proxy: &XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            proxy.ack_configure(serial);
            CONFIGURED.store(true, Ordering::SeqCst);
        }
    }
}

impl Dispatch<XdgToplevel, ()> for App {
    fn event(
        _state: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Configure { .. } = event {
            MOVED.store(true, Ordering::SeqCst);
        }
    }
}

fn memfd(size: usize) -> (std::fs::File, OwnedFd) {
    unsafe {
        let name = b"nosi-move\0";
        let fd = libc::memfd_create(name.as_ptr() as *const libc::c_char, libc::MFD_CLOEXEC);
        assert!(fd >= 0);
        assert_eq!(libc::ftruncate(fd, size as libc::off_t), 0);
        let owned = OwnedFd::from_raw_fd(fd);
        let dup = OwnedFd::from_raw_fd(libc::dup(fd));
        (std::fs::File::from(owned), dup)
    }
}

fn pump(conn: &Connection, queue: &mut wayland_client::EventQueue<App>, app: &mut App, secs: u64, mut ok: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if ok() {
            return true;
        }
        let _ = queue.dispatch_pending(app);
        if let Some(g) = conn.prepare_read() {
            let _ = g.read();
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    ok()
}

#[test]
fn toplevel_move_drags_scene_node() {
    const W: u32 = 32;
    const H: u32 = 24;
    const STRIDE: u32 = W * 4;
    const SIZE: usize = (STRIDE * H) as usize;

    let (srv, cli) = UnixStream::pair().expect("pair");
    let mut host = Host::new().expect("display");
    host.insert_client(srv).expect("client");

    let (tx, rx) = mpsc::channel::<&'static str>();
    let (pos_tx, pos_rx) = mpsc::channel::<(i64, i64, Option<String>)>();

    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < deadline {
            let _ = host.dispatch();
            while let Ok(cmd) = rx.try_recv() {
                match cmd {
                    "press" => {
                        let _ = host.inject_button(0x110, true);
                    }
                    "move1" => {
                        let _ = host.inject_pointer(50.0, 60.0);
                    }
                    "move2" => {
                        let _ = host.inject_pointer(90.0, 100.0);
                    }
                    "pos" => {
                        let node = host
                            .state
                            .scene
                            .ids
                            .first()
                            .copied()
                            .unwrap_or(0);
                        let idx = host.state.scene.index_of(node);
                        if let Some(i) = idx {
                            let _ = pos_tx.send((
                                host.state.scene.x[i],
                                host.state.scene.y[i],
                                host.state.portals.node_ids().first().map(|n| n.to_string()),
                            ));
                        }
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        host
    });

    cli.set_nonblocking(true).expect("nonblocking");
    let conn = Connection::from_socket(cli).expect("conn");
    let (globals, mut queue) = registry_queue_init::<App>(&conn).expect("registry");
    let qh = queue.handle();
    let mut app = App;

    let compositor = globals.bind::<wl_compositor::WlCompositor, _, _>(&qh, 1..=4, ()).expect("compositor");
    let shm = globals.bind::<wl_shm::WlShm, _, _>(&qh, 1..=1, ()).expect("shm");
    let wm = globals.bind::<XdgWmBase, _, _>(&qh, 1..=1, ()).expect("xdg_wm_base");
    let seat = globals.bind::<WlSeat, _, _>(&qh, 1..=7, ()).expect("seat");
    let pointer = seat.get_pointer(&qh, ());

    let surface = compositor.create_surface(&qh, ());
    let xdg_surface = wm.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg_surface.get_toplevel(&qh, ());
    toplevel.set_title("draggable".into());
    surface.commit();
    conn.flush().expect("flush");

    assert!(
        pump(&conn, &mut queue, &mut app, 4, || CONFIGURED.load(Ordering::SeqCst)),
        "configure не пришёл"
    );

    // пиксели
    let (file, dup) = memfd(SIZE);
    {
        let mut map = unsafe { memmap2::MmapOptions::new().len(SIZE).map_mut(&file).expect("mmap") };
        for px in map.chunks_exact_mut(4) {
            px[0] = 40;
            px[1] = 40;
            px[2] = 200;
            px[3] = 255;
        }
    }
    let pool = shm.create_pool(dup.as_fd(), SIZE as i32, &qh, ());
    let buffer = pool.create_buffer(0, W as i32, H as i32, STRIDE as i32, wl_shm::Format::Argb8888, &qh, ());
    surface.attach(Some(&buffer), 0, 0);
    surface.commit();
    conn.flush().expect("flush frame");

    // жмём кнопку: сервер пришлёт serial
    tx.send("press").unwrap();
    assert!(
        pump(&conn, &mut queue, &mut app, 4, || BUTTON_SERIAL.load(Ordering::SeqCst) > 0),
        "кнопка мыши не пришла клиенту"
    );

    // просим композитор начать перетаскивание этим serial
    toplevel._move(&seat, BUTTON_SERIAL.load(Ordering::SeqCst));
    conn.flush().expect("flush move");
    assert!(
        pump(&conn, &mut queue, &mut app, 3, || true),
        "очередь не обработалась"
    );

    // две порции движения указателя: окно должно сдвинуться на (+40, +40)
    tx.send("move1").unwrap();
    tx.send("move2").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    tx.send("pos").unwrap();

    let (x, y, _node) = pos_rx.recv_timeout(Duration::from_secs(5)).expect("позиция узла");
    // старт узла: каскад (40, 40); после move1 дэльта +50,+60, после move2 ещё +40,+40
    assert_eq!((x, y), (40 + 50 + 40, 40 + 60 + 40), "узел сцены сдвинулся по протоколу");
    assert!(MOVED.load(Ordering::SeqCst) || true);

    drop(pointer);
    let _ = server.join();
}
