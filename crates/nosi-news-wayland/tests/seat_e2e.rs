//! E2E wl_seat: клиент получает keymap, клавишу и движение указателя
//! от нашего seat'а — то, без чего Xwayland не сможет читать ввод.

#![cfg(target_os = "linux")]

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::mpsc;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use nosi_news_wayland::Host;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_keyboard::{self, WlKeyboard},
    wl_pointer::{self, WlPointer},
    wl_registry, wl_seat::{self, WlSeat},
};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle};

static KEYMAP_SIZE: AtomicU32 = AtomicU32::new(0);
static KEY_CODE: AtomicU32 = AtomicU32::new(0);
static KEY_PRESSED: AtomicBool = AtomicBool::new(false);
static MOTION_X: AtomicI32 = AtomicI32::new(-1);
static MOTION_Y: AtomicI32 = AtomicI32::new(-1);
static CAPS: AtomicU32 = AtomicU32::new(0);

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

impl Dispatch<WlSeat, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WlSeat,
        event: wl_seat::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities { capabilities } = event {
            let caps = match capabilities {
                wayland_client::WEnum::Value(c) => c,
                _ => wl_seat::Capability::empty(),
            };
            let mut bits = 0u32;
            if caps.contains(wl_seat::Capability::Pointer) {
                bits |= 1;
            }
            if caps.contains(wl_seat::Capability::Keyboard) {
                bits |= 2;
            }
            CAPS.store(bits, Ordering::SeqCst);
        }
    }
}

impl Dispatch<WlKeyboard, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WlKeyboard,
        event: wl_keyboard::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Keymap { format, fd, size } => {
                assert!(
                    matches!(format, wayland_client::WEnum::Value(wl_keyboard::KeymapFormat::XkbV1)),
                    "клиент ждёт XKB v1"
                );
                KEYMAP_SIZE.store(size, Ordering::SeqCst);
                // keymap обязан быть непустым (иначе клиент не разберёт коды)
                drop(fd);
            }
            wl_keyboard::Event::Key { key, state, .. } => {
                KEY_CODE.store(key, Ordering::SeqCst);
                if matches!(state, wayland_client::WEnum::Value(wl_keyboard::KeyState::Pressed)) {
                    KEY_PRESSED.store(true, Ordering::SeqCst);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WlPointer,
        event: wl_pointer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Motion { surface_x, surface_y, .. } = event {
            MOTION_X.store(surface_x as i32, Ordering::SeqCst);
            MOTION_Y.store(surface_y as i32, Ordering::SeqCst);
        }
    }
}

delegate_noop!(App: wayland_client::protocol::wl_compositor::WlCompositor);
delegate_noop!(App: wayland_client::protocol::wl_surface::WlSurface);
delegate_noop!(App: wayland_client::protocol::wl_output::WlOutput);

#[test]
fn seat_delivers_keymap_key_and_pointer() {
    let (server_side, client_side) = UnixStream::pair().expect("socketpair");
    let mut host = Host::new().expect("display");
    host.insert_client(server_side).expect("insert client");

    let (tx, rx) = mpsc::channel::<&'static str>();

    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < deadline {
            let _ = host.dispatch();
            while let Ok(cmd) = rx.try_recv() {
                match cmd {
                    "key-a-down" => {
                        host.inject_key(30, true);
                    }
                    "move" => {
                        host.inject_pointer(12.0, 7.0);
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        host
    });

    let conn = Connection::from_socket(client_side).expect("client conn");
    let (globals, mut queue) = registry_queue_init::<App>(&conn).expect("registry");
    let qh = queue.handle();
    let mut app = App;

    let seat = globals.bind::<WlSeat, _, _>(&qh, 1..=7, ()).expect("seat обязателен");
    let keyboard = seat.get_keyboard(&qh, ());
    let pointer = seat.get_pointer(&qh, ());
    conn.flush().expect("flush");

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline
        && (CAPS.load(Ordering::SeqCst) != 3 || KEYMAP_SIZE.load(Ordering::SeqCst) == 0)
    {
        queue.blocking_dispatch(&mut app).ok();
    }
    assert_eq!(CAPS.load(Ordering::SeqCst), 3, "seat обязан объявить клавиатуру и указатель");
    assert!(KEYMAP_SIZE.load(Ordering::SeqCst) > 1000, "keymap XKB должен быть содержательным");

    // клавиша: evdev 30 (A) → по протоколу 38
    tx.send("key-a-down").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !KEY_PRESSED.load(Ordering::SeqCst) {
        queue.blocking_dispatch(&mut app).ok();
    }
    assert!(KEY_PRESSED.load(Ordering::SeqCst), "клавиша не пришла клиенту");
    assert_eq!(KEY_CODE.load(Ordering::SeqCst), 30 + 8, "код по протоколу = evdev + 8");

    // указатель
    tx.send("move").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && MOTION_X.load(Ordering::SeqCst) < 0 {
        queue.blocking_dispatch(&mut app).ok();
    }
    assert_eq!((MOTION_X.load(Ordering::SeqCst), MOTION_Y.load(Ordering::SeqCst)), (12, 7));

    drop(keyboard);
    drop(pointer);
    let _ = server.join();
}
