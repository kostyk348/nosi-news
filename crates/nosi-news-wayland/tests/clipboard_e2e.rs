//! E2E буфер обмена: клиент A объявляет `text/plain;charset=utf-8` и отдаёт данные,
//! клиент B получает `selection`, вызывает `receive` — и читает ровно то, что записал A.
//!
//! Это тот же путь, которым пользуются Ctrl+C/Ctrl+V в X11-приложениях через Xwayland.

#![cfg(target_os = "linux")]

use std::io::{Read, Write};
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use nosi_news_wayland::Host;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::WlDataDeviceManager,
    wl_data_offer::{self, WlDataOffer},
    wl_data_source::{self, WlDataSource},
    wl_registry, wl_seat::WlSeat,
};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle};

static OFFER: Mutex<Option<WlDataOffer>> = Mutex::new(None);
static MIME: Mutex<Option<String>> = Mutex::new(None);
static SENT: Mutex<bool> = Mutex::new(false);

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

delegate_noop!(App: WlDataDeviceManager);
impl Dispatch<WlSeat, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WlSeat,
        _event: wayland_client::protocol::wl_seat::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        // capabilities/name нас не интересуют
    }
}

impl Dispatch<WlDataSource, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WlDataSource,
        event: wl_data_source::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_data_source::Event::Send { mime_type, fd } = event {
            // владелец буфера пишет данные в переданный дескриптор
            let mut f = std::fs::File::from(fd);
            f.write_all(mime_type.as_bytes()).ok();
            f.write_all(b":nosi-clipboard-payload").ok();
            f.flush().ok();
            *SENT.lock().unwrap() = true;
        }
    }
}

impl Dispatch<WlDataDevice, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WlDataDevice,
        event: wl_data_device::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        eprintln!("[test] device event: {:?}", std::mem::discriminant(&event));
        if let wl_data_device::Event::Selection { id } = event {
            eprintln!("[test] selection received, offer={}", id.is_some());
            *OFFER.lock().unwrap() = id;
        }
    }

    wayland_client::event_created_child!(App, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WlDataOffer,
        event: wl_data_offer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        eprintln!("[test] offer event");
        if let wl_data_offer::Event::Offer { mime_type } = event {
            eprintln!("[test] offer mime {mime_type}");
            *MIME.lock().unwrap() = Some(mime_type);
        }
    }
}

fn pipe() -> (OwnedFd, OwnedFd) {
    unsafe {
        let mut fds = [0i32; 2];
        assert_eq!(libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC), 0, "pipe2");
        (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1]))
    }
}

#[test]
fn clipboard_selection_is_delivered_between_clients() {
    let (s1, c1) = UnixStream::pair().expect("pair 1");
    let (s2, c2) = UnixStream::pair().expect("pair 2");
    let mut host = Host::new().expect("display");
    host.insert_client(s1).expect("client 1");
    host.insert_client(s2).expect("client 2");

    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            let _ = host.dispatch();
            std::thread::sleep(Duration::from_millis(1));
        }
        host
    });

    // клиент B: потребитель буфера
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<String>();
    let b = std::thread::spawn(move || {
        let conn = Connection::from_socket(c2).expect("conn b");
        let (globals, mut queue) = registry_queue_init::<App>(&conn).expect("registry b");
        let qh = queue.handle();
        let mut app = App;
        let manager = globals
            .bind::<WlDataDeviceManager, _, _>(&qh, 1..=3, ())
            .expect("data_device_manager");
        let seat = globals.bind::<WlSeat, _, _>(&qh, 1..=7, ()).expect("seat");
        let _device = manager.get_data_device(&seat, &qh, ());
        queue.roundtrip(&mut app).expect("roundtrip b");
        eprintln!("[test] B device ready");
        ready_tx.send(()).unwrap();

        // ждём selection + mime
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline
            && (OFFER.lock().unwrap().is_none() || MIME.lock().unwrap().is_none())
        {
            queue.blocking_dispatch(&mut app).ok();
        }
        let offer = OFFER.lock().unwrap().clone().expect("selection не пришёл");
        let mime = MIME.lock().unwrap().clone().expect("mime не пришёл");
        assert_eq!(mime, "text/plain;charset=utf-8");

        let (read_end, write_end) = pipe();
        eprintln!("[test] B calls receive mime={mime}");
        offer.receive(mime, write_end.as_fd());
        conn.flush().expect("flush receive");
        eprintln!("[test] B flushed receive");
        // закрываем нашу копию write-конца: данные придут от владельца
        drop(write_end);

        let mut data = Vec::new();
        let mut f = std::fs::File::from(read_end);
        f.read_to_end(&mut data).expect("read clipboard");
        done_tx.send(String::from_utf8_lossy(&data).to_string()).unwrap();
        // дослать оставшиеся события владельцу
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !*SENT.lock().unwrap() {
            queue.blocking_dispatch(&mut app).ok();
        }
    });

    ready_rx.recv_timeout(Duration::from_secs(3)).expect("B не готов");

    // клиент A: владелец буфера
    let owner = std::thread::spawn(move || {
        let conn = Connection::from_socket(c1).expect("conn a");
        let (globals, mut queue) = registry_queue_init::<App>(&conn).expect("registry a");
        let qh = queue.handle();
        let mut app = App;
        let manager = globals
            .bind::<WlDataDeviceManager, _, _>(&qh, 1..=3, ())
            .expect("manager a");
        let source = manager.create_data_source(&qh, ());
        source.offer("text/plain;charset=utf-8".into());
        let seat = globals.bind::<WlSeat, _, _>(&qh, 1..=7, ()).expect("seat a");
        let device = manager.get_data_device(&seat, &qh, ());
        queue.roundtrip(&mut app).expect("roundtrip a");
        device.set_selection(Some(&source), 1);
        conn.flush().expect("flush selection");
        eprintln!("[test] A set_selection flushed");

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !*SENT.lock().unwrap() {
            queue.blocking_dispatch(&mut app).ok();
        }
        assert!(*SENT.lock().unwrap(), "владельцу не пришёл запрос send");
    });

    let text = done_rx.recv_timeout(Duration::from_secs(6)).expect("B не получил данные");
    assert_eq!(text, "text/plain;charset=utf-8:nosi-clipboard-payload");

    owner.join().expect("owner thread");
    b.join().expect("b thread");
    let _ = server.join();
}
