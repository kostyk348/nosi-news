//! E2E буфер обмена изображениями: A объявляет `image/png` и отдаёт настоящий PNG,
//! B получает `selection`, читает байты и разворачивает их в Portal-поверхность.
//!
//! Состояние держим в `App` (по экземпляру на соединение), не в статиках: иначе
//! два клиента в одном процессе перетирают объекты друг друга.

#![cfg(target_os = "linux")]

use std::io::{Read, Write};
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

/// Настоящий PNG 2×2, собранный нашим же рендером: байты не «похожи на PNG», а он и есть.
fn png_bytes() -> &'static Vec<u8> {
    static PNG: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    PNG.get_or_init(|| {
        let mut f = nosi_news_render::Frame::new(2, 2);
        f.rect(0, 0, 1, 1, [255, 0, 0]);
        f.rect(1, 0, 1, 1, [0, 255, 0]);
        f.rect(0, 1, 1, 1, [0, 0, 255]);
        f.rect(1, 1, 1, 1, [255, 255, 255]);
        let path = std::env::temp_dir().join("nosi-image-clip.png");
        f.save_png(&path).expect("png");
        std::fs::read(&path).expect("read png")
    })
}

use nosi_news_wayland::Host;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::{self, WlDataDeviceManager},
    wl_data_offer::{self, WlDataOffer},
    wl_data_source::{self, WlDataSource},
    wl_registry,
    wl_seat::{self, WlSeat},
};
use wayland_client::{Connection, Dispatch, QueueHandle};

#[derive(Default)]
struct App {
    offer: Option<WlDataOffer>,
    mime: Option<String>,
    sent_payload: bool,
}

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

impl Dispatch<WlSeat, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WlSeat,
        _event: wl_seat::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlDataDeviceManager, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WlDataDeviceManager,
        _event: wl_data_device_manager::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlDataSource, ()> for App {
    fn event(
        state: &mut Self,
        _proxy: &WlDataSource,
        event: wl_data_source::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_data_source::Event::Send { mime_type, fd } = event {
            let mut f = std::fs::File::from(fd);
            if mime_type.starts_with("image/") {
                f.write_all(png_bytes()).ok();
            } else {
                f.write_all(mime_type.as_bytes()).ok();
                f.write_all(b":nosi-clipboard-payload").ok();
            }
            f.flush().ok();
            state.sent_payload = true;
        }
    }
}

impl Dispatch<WlDataDevice, ()> for App {
    fn event(
        state: &mut Self,
        _proxy: &WlDataDevice,
        event: wl_data_device::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_data_device::Event::Selection { id } = event {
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
        _proxy: &WlDataOffer,
        event: wl_data_offer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            state.mime = Some(mime_type);
        }
    }
}

fn pipe() -> (OwnedFd, OwnedFd) {
    unsafe {
        let mut fds = [0i32; 2];
        assert_eq!(libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC), 0, "pipe2");
        // read-конец неблокирующий: тест не может висеть на чтении
        let flags = libc::fcntl(fds[0], libc::F_GETFL);
        libc::fcntl(fds[0], libc::F_SETFL, flags | libc::O_NONBLOCK);
        (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1]))
    }
}

/// Крутить очередь, пока условие не выполнится (с дедлайном).
fn pump_until(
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
        if queue.dispatch_pending(app).is_err() {
            return ok(app);
        }
        // читаем сокет, но неблокирующе (сокет переведён в non-blocking)
        if let Some(guard) = conn.prepare_read() {
            let _ = guard.read();
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    ok(app)
}

#[test]
fn clipboard_image_mime_delivers_png_bytes() {
    let (s1, c1) = UnixStream::pair().expect("pair 1");
    let (s2, c2) = UnixStream::pair().expect("pair 2");
    let mut host = Host::new().expect("display");
    host.insert_client(s1).expect("client 1");
    host.insert_client(s2).expect("client 2");

    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let _ = host.dispatch();
            std::thread::sleep(Duration::from_millis(1));
        }
        host
    });

    // --- клиент B: потребитель ---
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let b = std::thread::spawn(move || {
        c2.set_nonblocking(true).expect("nonblocking b");
        let conn = Connection::from_socket(c2).expect("conn b");
        let (globals, mut queue) = registry_queue_init::<App>(&conn).expect("registry b");
        let qh = queue.handle();
        let mut app = App::default();
        let manager = globals.bind::<WlDataDeviceManager, _, _>(&qh, 1..=3, ()).expect("manager");
        let seat = globals.bind::<WlSeat, _, _>(&qh, 1..=7, ()).expect("seat");
        let _device = manager.get_data_device(&seat, &qh, ());
        queue.roundtrip(&mut app).expect("roundtrip b");
        ready_tx.send(()).unwrap();

        let got = pump_until(&conn, &mut queue, &mut app, 5, |a| a.offer.is_some() && a.mime.is_some());
        assert!(got, "B: selection/mime не пришли");
        let offer = app.offer.clone().unwrap();
        let mime = app.mime.clone().unwrap();
        assert_eq!(mime, "image/png");

        let (read_end, write_end) = pipe();
        offer.receive(mime, write_end.as_fd());
        conn.flush().expect("flush receive");
        drop(write_end);

        // читаем с дедлайном: pipe не должен вешать тест
        let mut data = Vec::new();
        let mut f = std::fs::File::from(read_end);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut buf = [0u8; 256];
        while Instant::now() < deadline {
            match f.read(&mut buf) {
                Ok(0) => break, // EOF: владелец закрыл дескриптор
                Ok(n) => {
                    data.extend_from_slice(&buf[..n]);
                    if data.len() > 4096 {
                        break;
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(2))
                }
                Err(_) => break,
            }
            let _ = pump_until(&conn, &mut queue, &mut app, 0, |_| false);
        }
        done_tx.send(data).unwrap();
        let _ = pump_until(&conn, &mut queue, &mut app, 2, |a| a.sent_payload);
    });

    ready_rx.recv_timeout(Duration::from_secs(3)).expect("B не готов");

    // --- клиент A: владелец ---
    let owner = std::thread::spawn(move || {
        c1.set_nonblocking(true).expect("nonblocking a");
        let conn = Connection::from_socket(c1).expect("conn a");
        let (globals, mut queue) = registry_queue_init::<App>(&conn).expect("registry a");
        let qh = queue.handle();
        let mut app = App::default();
        let manager = globals.bind::<WlDataDeviceManager, _, _>(&qh, 1..=3, ()).expect("manager a");
        let source = manager.create_data_source(&qh, ());
        source.offer("image/png".into());
        let seat = globals.bind::<WlSeat, _, _>(&qh, 1..=7, ()).expect("seat a");
        let device = manager.get_data_device(&seat, &qh, ());
        queue.roundtrip(&mut app).expect("roundtrip a");
        device.set_selection(Some(&source), 1);
        conn.flush().expect("flush selection");

        let got = pump_until(&conn, &mut queue, &mut app, 5, |a| a.sent_payload);
        assert!(got, "A: запрос send не пришёл");
    });

    let got = done_rx.recv_timeout(Duration::from_secs(8)).expect("B не получил изображение");
    assert_eq!(got.as_slice(), png_bytes().as_slice(), "PNG дошёл бит-в-бит");
    // и сразу разворачивается в пиксель-поверхность, как при вставке картинки
    let mut scene = nosi_l5_surface::SceneGraph::new();
    scene.add(1, 0, 0, "IMG");
    let mut portals = nosi_news_render::portal::Portals::default();
    portals
        .attach_png(&scene, 1, &got)
        .expect("received png becomes a portal surface");
    assert_eq!(portals.get(1).map(|p| (p.w, p.h)), Some((2, 2)));

    owner.join().expect("owner thread");
    b.join().expect("b thread");
    let _ = server.join();
}
