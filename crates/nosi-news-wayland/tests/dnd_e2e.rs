//! E2E Drag-and-Drop: клиент A начинает drag (`start_drag`) с MIME-типом,
//! сервер отправляет `data_device.enter` + оффер клиенту B под указателем,
//! B вызывает `receive` — и читает данные от A.
//!
//! Проверяет цепочку, которой пользуются файловые менеджеры и браузеры.

#![cfg(target_os = "linux")]

use std::io::{Read, Write};
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use nosi_news_wayland::Host;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_compositor::WlCompositor,
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::{self, WlDataDeviceManager},
    wl_data_offer::{self, WlDataOffer},
    wl_data_source::{self, WlDataSource},
    wl_pointer::{self, WlPointer},
    wl_registry,
    wl_seat::{self, WlSeat},
    wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, QueueHandle};

static BUTTON_SERIAL: AtomicU32 = AtomicU32::new(0);

#[derive(Default)]
struct App {
    offer: Option<WlDataOffer>,
    mime: Option<String>,
    sent: bool,
}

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

macro_rules! noop_events {
    ($($iface:ty),* $(,)?) => {
        $(
            impl Dispatch<$iface, ()> for App {
                fn event(
                    _state: &mut Self,
                    _proxy: &$iface,
                    _event: <$iface as wayland_client::Proxy>::Event,
                    _data: &(),
                    _conn: &Connection,
                    _qh: &QueueHandle<Self>,
                ) {
                }
            }
        )*
    };
}

noop_events!(WlCompositor, WlSurface, WlSeat, WlDataDeviceManager);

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

impl Dispatch<WlDataSource, ()> for App {
    fn event(
        state: &mut Self,
        _: &WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_source::Event::Send { mime_type, fd } = event {
            let mut f = std::fs::File::from(fd);
            f.write_all(b"dnd-payload-from-A").ok();
            f.flush().ok();
            state.sent = true;
            let _ = mime_type;
        }
    }
}

impl Dispatch<WlDataDevice, ()> for App {
    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_device::Event::Enter { id, .. } = event {
            if id.is_some() {
                state.offer = id;
            }
        }
    }

    wayland_client::event_created_child!(App, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for App {
    fn event(
        state: &mut Self,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            state.mime = Some(mime_type);
        }
    }
}

fn pipe() -> (OwnedFd, OwnedFd) {
    unsafe {
        let mut fds = [0i32; 2];
        assert_eq!(libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC), 0);
        let flags = libc::fcntl(fds[0], libc::F_GETFL);
        libc::fcntl(fds[0], libc::F_SETFL, flags | libc::O_NONBLOCK);
        (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1]))
    }
}

fn pump(
    conn: &Connection,
    queue: &mut wayland_client::EventQueue<App>,
    app: &mut App,
    secs: u64,
    mut ok: impl FnMut(&App) -> bool,
) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if ok(app) {
            return true;
        }
        let _ = queue.dispatch_pending(app);
        if let Some(g) = conn.prepare_read() {
            let _ = g.read();
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    ok(app)
}

#[test]
fn drag_and_drop_delivers_payload() {
    let (s1, c1) = UnixStream::pair().expect("pair a");
    let (s2, c2) = UnixStream::pair().expect("pair b");
    let mut host = Host::new().expect("display");
    host.insert_client(s1).expect("client a");
    host.insert_client(s2).expect("client b");

    let (tx, rx) = mpsc::channel::<&'static str>();
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < deadline {
            let _ = host.dispatch();
            while let Ok(cmd) = rx.try_recv() {
                if cmd == "press" {
                    let _ = host.inject_button(0x110, true);
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        host
    });

    // --- B: приёмник (создаёт поверхность ПЕРВЫМ, чтобы стать целью под указателем)
    let (b_ready_tx, b_ready_rx) = std::sync::mpsc::channel::<()>();
    let (b_done_tx, b_done_rx) = std::sync::mpsc::channel::<String>();
    let b = std::thread::spawn(move || {
        c2.set_nonblocking(true).expect("nonblocking b");
        let conn = Connection::from_socket(c2).expect("conn b");
        let (globals, mut queue) = registry_queue_init::<App>(&conn).expect("registry b");
        let qh = queue.handle();
        let mut app = App::default();
        let compositor = globals.bind::<WlCompositor, _, _>(&qh, 1..=4, ()).expect("compositor");
        let manager = globals.bind::<WlDataDeviceManager, _, _>(&qh, 1..=3, ()).expect("manager");
        let seat = globals.bind::<WlSeat, _, _>(&qh, 1..=7, ()).expect("seat");
        let _device = manager.get_data_device(&seat, &qh, ());
        let surface = compositor.create_surface(&qh, ());
        surface.commit();
        conn.flush().expect("flush b");
        queue.roundtrip(&mut app).expect("roundtrip b");
        b_ready_tx.send(()).unwrap();

        let got = pump(&conn, &mut queue, &mut app, 6, |a| a.offer.is_some() && a.mime.is_some());
        assert!(got, "DnD enter/offer не пришли приёмнику");
        let offer = app.offer.clone().unwrap();
        let mime = app.mime.clone().unwrap();

        let (read_end, write_end) = pipe();
        offer.receive(mime, write_end.as_fd());
        conn.flush().expect("flush receive");
        drop(write_end);

        let mut data = Vec::new();
        let mut f = std::fs::File::from(read_end);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut buf = [0u8; 128];
        while Instant::now() < deadline {
            match f.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => data.extend_from_slice(&buf[..n]),
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(2));
                    let _ = pump(&conn, &mut queue, &mut app, 1, |_| false);
                }
                Err(_) => break,
            }
        }
        b_done_tx.send(String::from_utf8_lossy(&data).to_string()).unwrap();
    });

    b_ready_rx.recv_timeout(Duration::from_secs(3)).expect("B не готов");

    // --- A: источник
    let a = std::thread::spawn(move || {
        c1.set_nonblocking(true).expect("nonblocking a");
        let conn = Connection::from_socket(c1).expect("conn a");
        let (globals, mut queue) = registry_queue_init::<App>(&conn).expect("registry a");
        let qh = queue.handle();
        let mut app = App::default();
        let compositor = globals.bind::<WlCompositor, _, _>(&qh, 1..=4, ()).expect("compositor a");
        let manager = globals.bind::<WlDataDeviceManager, _, _>(&qh, 1..=3, ()).expect("manager a");
        let seat = globals.bind::<WlSeat, _, _>(&qh, 1..=7, ()).expect("seat a");
        let pointer = seat.get_pointer(&qh, ());
        let _device = manager.get_data_device(&seat, &qh, ());
        let source = manager.create_data_source(&qh, ());
        source.offer("text/plain;charset=utf-8".into());
        // своя поверхность-источник (не цель: B создал свою позже)
        let surface = compositor.create_surface(&qh, ());
        queue.roundtrip(&mut app).expect("roundtrip a");

        // serial от кнопки — без него start_drag запрещён
        tx.send("press").unwrap();
        assert!(
            pump(&conn, &mut queue, &mut app, 4, |_| BUTTON_SERIAL.load(Ordering::SeqCst) > 0),
            "A: кнопка без serial"
        );
        let serial = BUTTON_SERIAL.load(Ordering::SeqCst);
        let _device2: WlDataDevice = manager.get_data_device(&seat, &qh, ());
        // запускаем drag от поверхности A
        let dev = manager.get_data_device(&seat, &qh, ());
        dev.start_drag(Some(&source), &surface, None, serial);
        conn.flush().expect("flush drag");

        let ok = pump(&conn, &mut queue, &mut app, 6, |a| a.sent);
        assert!(ok, "A: запрос send по DnD не пришёл");
    });

    let text = b_done_rx.recv_timeout(Duration::from_secs(10)).expect("B не получил данные");
    assert_eq!(text, "dnd-payload-from-A");

    a.join().expect("a thread");
    b.join().expect("b thread");
    let _ = server.join();
}
