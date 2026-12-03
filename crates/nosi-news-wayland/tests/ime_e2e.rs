//! E2E IME: клиент просит text-input, композитор отдаёт строку `commit_string`.
//!
//! Проверяем именно путь протокола `zwp_text_input_v3` — от вызова `Host::ime_commit`
//! до события у клиента. Движок преобразования (раскладки, кандидаты) — отдельный слой,
//! и в этом тесте его нет.

#![cfg(target_os = "linux")]

use std::time::{Duration, Instant};

use nosi_news_wayland::Host;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_registry;
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3::{self, ZwpTextInputManagerV3},
    zwp_text_input_v3::{self, ZwpTextInputV3},
};
use wayland_client::{Connection, Dispatch, QueueHandle};

#[derive(Default)]
struct App {
    ti: Option<ZwpTextInputV3>,
    committed: Vec<String>,
    preedits: usize,
    done: usize,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for App {
    fn event(
        _s: &mut Self,
        _p: &wl_registry::WlRegistry,
        _e: wl_registry::Event,
        _d: &GlobalListContents,
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for App {
    fn event(
        _s: &mut Self,
        _p: &WlSeat,
        _e: wl_seat::Event,
        _d: &(),
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpTextInputManagerV3, ()> for App {
    fn event(
        _s: &mut Self,
        _p: &ZwpTextInputManagerV3,
        _e: zwp_text_input_manager_v3::Event,
        _d: &(),
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpTextInputV3, ()> for App {
    fn event(
        s: &mut Self,
        _p: &ZwpTextInputV3,
        e: zwp_text_input_v3::Event,
        _d: &(),
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
        match e {
            zwp_text_input_v3::Event::CommitString { text } => {
                if let Some(t) = text {
                    s.committed.push(t);
                }
            }
            zwp_text_input_v3::Event::PreeditString { .. } => s.preedits += 1,
            zwp_text_input_v3::Event::Done { .. } => s.done += 1,
            _ => {}
        }
    }
}

fn pump(
    conn: &Connection,
    queue: &mut wayland_client::EventQueue<App>,
    app: &mut App,
    secs: u64,
    ok: impl Fn(&App) -> bool,
) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if ok(app) {
            return true;
        }
        if queue.dispatch_pending(app).is_err() {
            return ok(app);
        }
        if let Some(guard) = conn.prepare_read() {
            let _ = guard.read();
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    ok(app)
}

#[test]
fn ime_commit_reaches_client() {
    let (srv, cli) = std::os::unix::net::UnixStream::pair().expect("pair");
    let mut host = Host::new().expect("display");
    host.insert_client(srv).expect("client");

    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<String>();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();

    // сервер: крутит цикл и по команде отдаёт строку в IME
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut delivered = 0usize;
        while Instant::now() < deadline {
            let _ = host.dispatch();
            if let Ok(text) = cmd_rx.try_recv() {
                delivered = host.ime_commit(&text);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = ready_tx.send(());
        delivered
    });

    cli.set_nonblocking(true).expect("nonblocking");
    let conn = Connection::from_socket(cli).expect("conn");
    let (globals, mut queue) = registry_queue_init::<App>(&conn).expect("registry");
    let qh = queue.handle();
    let mut app = App::default();
    let manager = globals
        .bind::<ZwpTextInputManagerV3, _, _>(&qh, 1..=1, ())
        .expect("text input manager");
    let seat = globals.bind::<WlSeat, _, _>(&qh, 1..=7, ()).expect("seat");
    let ti = manager.get_text_input(&seat, &qh, ());
    // поле ввода активно
    ti.enable();
    ti.commit();
    conn.flush().expect("flush");
    app.ti = Some(ti);

    let got = pump(&conn, &mut queue, &mut app, 5, |_| false);
    let _ = got;

    // просим композитор отдать строку
    cmd_tx.send("привет".to_string()).expect("cmd");
    let ok = pump(&conn, &mut queue, &mut app, 5, |a| !a.committed.is_empty());
    assert!(ok, "клиент не получил commit_string");
    assert_eq!(app.committed.first().map(String::as_str), Some("привет"));
    assert!(app.done > 0, "нет done — клиент не применит строку");

    drop(app);
    let _ = server.join();
    let _ = ready_rx.recv_timeout(Duration::from_secs(1));
}
