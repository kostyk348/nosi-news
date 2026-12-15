//! Демо NeWS-десктопа N-OSI: бесконечный холст, камера, LOD, WM, PNG-экспорт.
//!
//!   cargo run -p nosi-news -- --out canvas.png
//!   cargo run -p nosi-news -- --out overview.png --zoom 0.12 --pan -20 -40
//!   cargo run -p nosi-news -- --out wm.png --wm-demo
//!
//! Сцена — то, что узел N-OSI отдаёт L5-дельтами; камера, отсечение, LOD и WM —
//! локальная работа клиента (сеть участвует только когда WM отдаёт дельту).

use nosi_l5_surface::SceneGraph;
use nosi_news_core::wm::{Action, Wm};
use nosi_news_core::Camera;
use nosi_news_render::{
    assert_png, draw_desktop_chrome, draw_minimap, render_scene_ordered, Frame, Hud,
};

fn demo_scene() -> SceneGraph {
    let mut s = SceneGraph::new();
    // зона «Насосная» — карточки телеметрии с привязкой к потокам L3
    s.add(1, 20, 60, "PUMP 1  RUNNING");
    s.add(2, 20, 94, "PRESSURE 4.6 BAR");
    s.add(3, 20, 128, "TEMP 61 C");
    s.binding[1] = 7; // поток L3: pressure
    s.add(4, 210, 60, "VALVE 3  OPEN");
    s.add(5, 210, 94, "FLOW 12.4 M3H");
    // зона «Узел-3» — сеть
    s.add(6, 420, 60, "NODE 3 ONLINE");
    s.add(7, 420, 94, "CREDITS 8000000");
    s.add(8, 420, 128, "LOSS 0%");
    s.binding[7] = 8;
    // далёкие зоны (появляются при отдалении; вблизи отсекаются)
    s.add(9, 900, 300, "ZONE REPAIR BAY");
    s.add(10, 1400, -200, "ZONE SPARE PARTS");
    s.add(11, 2500, 900, "ZONE FIELD CREW");
    s
}

/// Усиление указателя: `--pointer-gain` (по умолчанию 1.0 = как отдаёт evdev).
/// Хранится атомарно, потому что парсится в `main`, а используется в циклах сессии.
static POINTER_GAIN_BITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn set_pointer_gain(gain: f64) {
    POINTER_GAIN_BITS.store(gain.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

fn pointer_gain() -> f64 {
    let bits = POINTER_GAIN_BITS.load(std::sync::atomic::Ordering::Relaxed);
    if bits == 0 {
        1.0
    } else {
        f64::from_bits(bits)
    }
}

/// Общая обработка команд клавиатуры для всех живых циклов (`--window`, `--seat`).
/// Возвращает `true`, если пользователь попросил выйти.
/// Запуск приложения лаунчера/автостарта: detached, stdio не наследуется.
/// Среда (WAYLAND_DISPLAY/DISPLAY) наследуется от композитора.
fn spawn_app(cmd: &str) -> bool {
    let mut it = cmd.split_whitespace();
    let Some(prog) = it.next() else {
        return false;
    };
    match std::process::Command::new(prog)
        .args(it)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(_) => true,
        Err(e) => {
            eprintln!("launch: {cmd}: {e}");
            false
        }
    }
}

/// Состояние камеры в одну строку `offset_x offset_y zoom` (текст: деградация
/// безопасна, файл можно править руками). Раскладка окон не сохраняется:
/// клиенты пересоздают свои окна сами, камера — то, что переживает рестарт.
fn camera_state_save(path: &std::path::Path, cam: &Camera) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, format!("{} {} {:.6}", cam.offset_x, cam.offset_y, cam.zoom))
}

fn camera_state_load(path: &std::path::Path) -> Option<Camera> {
    let s = std::fs::read_to_string(path).ok()?;
    let mut it = s.split_whitespace();
    let x: f64 = it.next()?.parse().ok()?;
    let y: f64 = it.next()?.parse().ok()?;
    let z: f64 = it.next()?.parse().ok()?;
    Some(Camera::new(x, y, z))
}

fn apply_keys(
    evs: Vec<nosi_news_core::keys::KeyEvent>,
    wm: &mut Wm,
    scene: &mut SceneGraph,
    cam: &mut Camera,
    kb: &mut nosi_news_core::keys::Keyboard,
    typed: &mut String,
    cursor: (i32, i32),
    screen: (u32, u32),
    launch: &[(String, String)],
    lock_req: &mut bool,
) -> bool {
    use nosi_news_core::keys::{Command as Cmd, KeyEvent};
    for ev in evs {
        match ev {
            KeyEvent::Command(Cmd::Quit) => return true,
            KeyEvent::Command(Cmd::Launch(i)) => {
                // лаунчер: Super+N запускает N-ю команду shell.ron (detached)
                if let Some((_, cmd)) = launch.get(i) {
                    spawn_app(cmd);
                }
            }
            KeyEvent::Command(Cmd::LockScreen) => *lock_req = true,
            KeyEvent::Command(Cmd::ResizeWindow(dx, dy)) => {
                // шаг resize = 4 клетки сетки: заметно рукой, точно по сетке
                let _ = wm.resize_focused(scene, dx, dy, wm.snap_grid.max(1) * 4);
            }
            KeyEvent::Command(Cmd::ToggleMaximize) => {
                let _ = wm.maximize_focused(scene, cam, screen.0, screen.1);
            }
            KeyEvent::Command(Cmd::ResetCamera) => *cam = Camera::default(),
            KeyEvent::Command(Cmd::ToggleLayout) => {
                kb.toggle_layout();
                typed.clear();
            }
            KeyEvent::Command(Cmd::ZoomIn) => {
                let _ = wm.wheel(cam, cursor.0, cursor.1, 1.0);
            }
            KeyEvent::Command(Cmd::ZoomOut) => {
                let _ = wm.wheel(cam, cursor.0, cursor.1, -1.0);
            }
            KeyEvent::Command(Cmd::FocusNext) => {
                let _ = wm.cycle_focus(1);
            }
            KeyEvent::Command(Cmd::FocusPrev) => {
                let _ = wm.cycle_focus(-1);
            }
            KeyEvent::Command(Cmd::CloseWindow) => {
                // Ctrl+Shift+Q / Alt+F4: окно уходит из сцены, фокус — к верхнему
                // из оставшихся. Раньше команда была забинжена, но не обрабатывалась.
                let _ = wm.close_focused(scene);
                typed.clear();
            }
            KeyEvent::Command(Cmd::MoveWindow(dx, dy)) => {
                // Super+Shift+стрелки: окно с фокусом идёт на шаг сетки,
                // пиры получают ту же дельту, что и при перетаскивании
                let _ = wm.nudge_focused(scene, dx, dy, wm.snap_grid.max(1));
            }
            KeyEvent::Command(Cmd::ShowOverview) => {
                // Super+↑: весь мир в кадре (было забинжено и мертво).
                cam.fit(scene, screen.0, screen.1, 0.06);
            }
            KeyEvent::Text(ch)
                if typed.chars().count() < 64 => {
                    typed.push(ch);
                }
            _ => {}
        }
    }
    false
}

/// Показать цепочку ввода целиком: действие WM → сообщение протокола → TCP →
/// состояние портала. Без дисплея, на loopback — чтобы «ввод доходит» было
/// проверяемо, а не обещано.
fn input_demo() {
    use nosi_news_proto::client::PortalState;
    use nosi_news_proto::net::{recv_server, send_server};
    use nosi_news_proto::{ClientMsg, ServerMsg};
    use std::net::{TcpListener, TcpStream};
    use std::thread;

    let scene = demo_scene();
    let mut cam = Camera::default();
    let mut wm = Wm::new();
    wm.z = scene.ids.clone();
    let node = *scene.ids.last().expect("в сцене есть узлы");
    wm.focused = Some(node);

    // 1) композитор решает, что делать с колесом над окном
    let i = scene.index_of(node).expect("узел в сцене");
    let (wx, wy, ww, _) = nosi_news_core::card_rect(&scene, i);
    let (cx, cy) = cam.world_to_screen(wx + ww / 2, wy + 8);
    let actions = wm.wheel_routed(&scene, &mut cam, cx, cy, -2.0, false, true);

    // 2) сообщения для портала
    let mut msgs: Vec<ServerMsg> = Vec::new();
    for a in &actions {
        // адресат (node) уже зашит в сцену; сообщение несёт точку мира
        if let Action::SendScroll { world_x, world_y, notches, .. } = a {
            msgs.push(ServerMsg::Scroll { world_x: *world_x, world_y: *world_y, notches: *notches });
        }
    }
    msgs.push(ServerMsg::Focus { node });
    msgs.push(ServerMsg::Pointer { world_x: wx, world_y: wy, down: false });
    msgs.push(ServerMsg::Key { code: 30, down: true }); // 'A'
    msgs.push(ServerMsg::Close { node });

    // 3) транспорт: настоящий сокет на loopback
    let listener = TcpListener::bind("127.0.0.1:0").expect("слушатель на loopback");
    let addr = listener.local_addr().expect("адрес");
    let count = msgs.len();
    let client = thread::spawn(move || {
        let mut sock = TcpStream::connect(addr).expect("подключение портала");
        // приложение представляется — как положено протоколом
        nosi_news_proto::net::send_client(&mut sock, &ClientMsg::Hello { name: "TERM".into() })
            .expect("hello");
        let mut state = PortalState::new();
        let mut replies = Vec::new();
        for _ in 0..count {
            let msg = recv_server(&mut sock).expect("сообщение композитора");
            if let Some(reply) = state.apply(&msg) {
                replies.push(reply);
            }
        }
        (state, replies)
    });

    let (mut server, _) = listener.accept().expect("портал подключился");
    let hello = nosi_news_proto::net::recv_client(&mut server).expect("hello");
    println!("портал: {hello:?}");
    for m in &msgs {
        send_server(&mut server, m).expect("отправка");
    }
    let (state, replies) = client.join().expect("поток портала");

    println!("=== ЧТО ДОШЛО ДО ПОРТАЛА ===");
    println!("сообщений применено: {}", state.applied);
    println!("фокус:              {:?}", state.focused);
    println!("курсор:             {:?} (кнопка {})", state.cursor, state.down);
    println!("прокрутка, строк:   {}", state.scroll_lines);
    println!("клавиш принято:     {} (последняя {})", state.keys, state.last_key.unwrap_or(0));
    println!("закрытие:           {:?}", state.closed);
    println!("ответы портала:     {replies:?}");
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.iter().any(|a| a == "--help" || a == "-h") {
        help();
        return;
    }
    if argv.iter().any(|a| a == "--version" || a == "-V") {
        println!("nosi-news {} (N-OSI NeWS)", env!("CARGO_PKG_VERSION"));
        return;
    }
    let mut config_path: Option<std::path::PathBuf> = None;
    let mut state_path: Option<std::path::PathBuf> = None;
    // Двойной клик по exe: без аргументов открываем живое окно, а не молчим.
    if argv.is_empty() {
        #[cfg(feature = "window")]
        {
            println!("Открываю живое окно N-OSI NeWS… (Esc — выход, колесо — зум)");
            let shell = load_shell(config_path.as_deref());
            run_window(demo_scene(), &shell, state_path.as_deref());
            return;
        }
        #[cfg(not(feature = "window"))]
        {
            println!("Это сборка без окна. Запусти: nosi-news --demo");
            return;
        }
    }
    let mut out = std::path::PathBuf::from("news-desktop.png");
    let mut zoom = 1.0f64;
    let mut pan = (0.0f64, 0.0f64);
    let mut wm_demo = false;

    let mut seconds: u64 = 10;
    let mut click: Option<(i32, i32)> = None;
    let mut view_target: Option<String> = None;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = it.next().expect("--out путь").into(),
            "--zoom" => zoom = it.next().expect("--zoom число").parse().expect("zoom"),
            "--pan" => {
                pan.0 = it.next().expect("--pan x").parse().expect("pan x");
                pan.1 = it.next().expect("--pan y").parse().expect("pan y");
            }
            "--wm-demo" => wm_demo = true,
            "--input-demo" => {
                input_demo();
                return;
            }
            "--pointer-gain" => {
                let value: f64 = it.next().expect("--pointer-gain число").parse().expect("gain");
                set_pointer_gain(value);
            }
            "--probe" => {
                probe();
                return;
            }
            "--session" => {
                #[cfg(all(feature = "session", target_os = "linux"))]
                {
                    let shell = load_shell(config_path.as_deref());
                    let m = nosi_news_display::SeatMode { width: 0, height: 0 };
                    if let Err(e) = run_seat(m, &shell, state_path.as_deref(), true) {
                        eprintln!("session: {e}");
                        std::process::exit(1);
                    }
                    return;
                }
                #[cfg(not(all(feature = "session", target_os = "linux")))]
                {
                    eprintln!("сессия доступна на Linux: cargo run -p nosi-news --features session -- --session");
                    std::process::exit(2);
                }
            }
            "--capture-demo" => {
                let needle = it.next().unwrap_or_else(|| "Блокнот".to_string());
                capture_demo(&needle);
                return;
            }
            "--config" => {
                config_path = Some(it.next().expect("--config путь").into());
            }
            "--state" => {
                state_path = Some(it.next().expect("--state путь").into());
            }
            "--shell-check" => {
                shell_check(config_path.as_deref());
                return;
            }
            "--shell-demo" => {
                shell_demo(config_path.as_deref());
                return;
            }
            "--serve-scene" => {
                let addr = it.next().expect("--serve-scene 0.0.0.0:7100");
                serve_scene(&addr);
                return;
            }
            "--view" => {
                view_target = Some(it.next().expect("--view 192.168.1.5:7100"));
            }
            "--click" => {
                let v = it.next().expect("--click X,Y");
                let (x, y) = v.split_once(',').expect("--click X,Y");
                click = Some((x.trim().parse().expect("X"), y.trim().parse().expect("Y")));
            }
            "--seconds" => {
                seconds = it.next().and_then(|v| v.parse().ok()).unwrap_or(10);
            }
            "--push-scene" => {
                let addr = it.next().expect("--push-scene 127.0.0.1:7201");
                push_scene(&addr);
                return;
            }
            "--a11y-serve" => {
                a11y_serve();
                return;
            }
            "--doctor" => {
                doctor();
                return;
            }
            "--demo" => {
                demo_all();
                return;
            }
            "--hdr-demo" => {
                hdr_demo();
                return;
            }
            "--gpu-probe" => {
                gpu_probe();
                return;
            }
            "--a11y-dump" => {
                a11y_dump();
                return;
            }
            "--lock-demo" => {
                lock_demo();
                return;
            }
            "--planes-demo" => {
                planes_demo();
                return;
            }
            "--view-demo" => {
                view_demo();
                return;
            }
            "--duo" => {
                duo_demo();
                return;
            }
            "--hero" => {
                hero_frame();
                return;
            }
            "--type-demo" => {
                let out = std::path::PathBuf::from("docs/type-specimen.png");
                if std::fs::create_dir_all("docs").is_err() {
                    let _ = std::fs::create_dir_all("docs");
                }
                match nosi_news_render::specimen::render_specimen(&out) {
                    Ok(()) => println!("образец шрифтов → {}", out.display()),
                    Err(e) => eprintln!("не смог записать образец: {e}"),
                }
                return;
            }
            "--portal-demo" => {
                portal_demo();
                return;
            }
            "--seat" => {
                let m = nosi_news_display::SeatMode { width: 0, height: 0 };
                let shell = load_shell(config_path.as_deref());
                if let Err(e) = run_seat(m, &shell, state_path.as_deref(), false) {
                    eprintln!("seat: {e}");
                    std::process::exit(1);
                }
                return;
            }
            "--window" => {
                #[cfg(feature = "window")]
                {
                    let shell = load_shell(config_path.as_deref());
                    run_window(demo_scene(), &shell, state_path.as_deref());
                    return;
                }
                #[cfg(not(feature = "window"))]
                {
                    eprintln!("эта сборка без feature `window` (cargo run -p nosi-news --features window -- --window)");
                    std::process::exit(2);
                }
            }
            "--version" | "-V" => {
                println!("nosi-news {} (N-OSI NeWS)", env!("CARGO_PKG_VERSION"));
                return;
            }
            other => {
                eprintln!("неизвестный аргумент: {other}
");
                help();
                std::process::exit(2);
            }
        }
    }

    if let Some(host) = view_target {
        view_remote(&host, seconds, click);
        return;
    }

    let mut scene = demo_scene();
    let mut cam = Camera::new(pan.0, pan.1, zoom);
    let mut wm = Wm::new();
    let mut deltas_sent = 0usize;

    if wm_demo {
        // Так реальный ввод превращается в действия WM: клик по окну давления,
        // перетаскивание на новую позицию, отпускание (финальная дельта).
        // Часы идут по 16 мс (60 Гц локального рендера).
        wm.pointer_down(&scene, &cam, 40, 100);
        let mut t = 0u64;
        for (i, (sx, sy)) in [(60, 110), (120, 130), (190, 160), (260, 190)]
            .iter()
            .enumerate()
        {
            t += 16;
            for a in wm.pointer_move(&mut scene, &mut cam, *sx, *sy, t) {
                if matches!(a, Action::SendDelta(_)) {
                    deltas_sent += 1;
                }
            }
            let _ = i;
        }
        for a in wm.pointer_up(&mut scene) {
            if matches!(a, Action::SendDelta(_)) {
                deltas_sent += 1;
            }
        }
        // ещё колесо: приближаем на 2 щелчка вокруг центра области
        wm.wheel(&mut cam, 300, 150, 2.0);
    }

    let mut f = Frame::new(640, 400);
    let hud = Hud {
        title: "NOSI NEWS DESKTOP",
        node: "NODE 3475F98BD59FCFC",
        peers: 3,
        channel: "ETH",
        status: "CAPABILITIES OK",
    };
    draw_desktop_chrome(&mut f, &hud);
    let order = wm.render_order(&scene);
    let (drawn, total) = render_scene_ordered(&mut f, &scene, &cam, &order, wm.focused);
    draw_minimap(&mut f, &scene, &cam);
    nosi_news_render::scanlines(&mut f);
    nosi_news_render::vignette(&mut f);
    f.save_png(&out).expect("PNG записан");
    assert_png(&out);

    println!(
        "кадр {}x{} @ zoom {:.2}: видно {drawn} из {total} узлов, фокус {:?}, дельт к сети: {deltas_sent} → {}",
        f.w, f.h, cam.zoom, wm.focused, out.display()
    );
}

/// Живое окно 60 fps через платформенный `SeatBackend` (Windows/macOS/Linux-X11).
/// Один и тот же цикл обрабатывает ввод, WM и рендер — ОС знает только бэкенд.
#[cfg(feature = "window")]
fn run_window(
    mut scene: SceneGraph,
    shell: &nosi_shell::ShellConfig,
    state: Option<&std::path::Path>,
) {
    let mut typed = String::new();
    // тянем миникарту, а не окно: камера следует за курсором
    let mut minimap_drag = false;
    use nosi_news_display::map::{Btn, RawInput};
    use nosi_news_display::seat::{MinifbSeat, SeatBackend};
    use nosi_news_display::SeatMode;

    let mut seat = match MinifbSeat::open(
        "N-OSI · NeWS desktop",
        SeatMode { width: 960, height: 600 },
    ) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return;
        }
    };
    // камера восстанавливается с прошлого запуска (--state) — раскладка вида
    // переживает рестарт; окна пересоздают клиенты, вид — наш
    let mut cam = state.and_then(camera_state_load).unwrap_or_default();
    // автостарт: команды из shell.ron запускаются при старте живой сессии
    for cmd in &shell.autostart {
        spawn_app(cmd);
    }
    // экранная блокировка: Super+L, PIN из NOSI_NEWS_PIN (4+ цифр).
    // PIN не задан — блокировка мягко отказывает (fail-closed нельзя: человек
    // не должен остаться за экраном без шанса войти).
    let mut lock: Option<nosi_shell::lock::Lock> = None;
    let mut lock_req = false;
    let pin = std::env::var("NOSI_NEWS_PIN")
        .ok()
        .filter(|p| p.len() >= 4 && p.chars().all(|c| c.is_ascii_digit()));
    let mut wm = Wm::new();
    let mut kb = nosi_news_core::keys::Keyboard::new();
    let (mut cx, mut cy) = (480i32, 300i32);
    let mut left = false;
    let t0 = std::time::Instant::now();
    let mut cam_saved = t0;
    let mut first = true;

    while !seat.close_requested() {
        let (w, h) = seat.size();
        for ev in seat.poll() {
            if lock.is_some() && !matches!(ev, RawInput::Key { .. }) {
                continue; // экран заблокирован: указатель и колесо не работают
            }
            match ev {
                RawInput::Rel(r) => {
                    let (nx, ny) = nosi_news_core::pointer::move_pointer(
                        cx,
                        cy,
                        r.dx,
                        r.dy,
                        pointer_gain(),
                        w,
                        h,
                    );
                    cx = nx;
                    cy = ny;
                }
                RawInput::Btn { btn: Btn::Left, down: true } => {
                    // клик по миникарте — навигация, а не клик по сцене
                    if let Some(g) = nosi_news_render::minimap_geometry(&scene, &cam, w, h) {
                        if g.contains(cx, cy) {
                            let (wx, wy) = g.from_map(cx, cy);
                            cam.center_on(wx, wy, w, h);
                            minimap_drag = true;
                        } else {
                            wm.pointer_down(&scene, &cam, cx, cy);
                            left = true;
                        }
                    } else {
                        wm.pointer_down(&scene, &cam, cx, cy);
                        left = true;
                    }
                }
                RawInput::Btn { btn: Btn::Left, down: false } => {
                    let _ = wm.pointer_up(&mut scene);
                    left = false;
                    minimap_drag = false;
                }
                RawInput::Btn { btn: Btn::WheelUp, .. } => {
                    let _ = wm.wheel(&mut cam, cx, cy, 1.0);
                }
                RawInput::Btn { btn: Btn::WheelDown, .. } => {
                    let _ = wm.wheel(&mut cam, cx, cy, -1.0);
                }
                RawInput::Key { code, down } => {
                    if down {
                        if let Some(lk) = lock.as_mut() {
                            // клавиатура уходит в PIN-панель (evdev-коды)
                            match code {
                                2..=10 => lk.press_digit(char::from_u32(49 + (code - 2) as u32).unwrap()),
                                11 => lk.press_digit('0'),
                                14 => lk.backspace(),
                                28 => {
                                    if matches!(lk.submit(), nosi_shell::lock::Unlock::Ok) {
                                        lock = None;
                                    }
                                }
                                _ => {}
                            }
                            continue;
                        }
                    }
                    let evs = kb.feed(code, down, false);
                    let screen = (w, h);
                    if apply_keys(evs, &mut wm, &mut scene, &mut cam, &mut kb, &mut typed, (cx, cy), screen, &shell.launch, &mut lock_req) {
                        if let Some(p) = state {
                            let _ = camera_state_save(p, &cam);
                        }
                        break;
                    }
                    if lock_req {
                        lock_req = false;
                        match &pin {
                            Some(p) => {
                                let mut l = nosi_shell::lock::Lock::new();
                                l.set_pin(p);
                                lock = Some(l);
                            }
                            None => eprintln!("lock: задайте NOSI_NEWS_PIN (4+ цифр), чтобы блокировать экран"),
                        }
                    }
                }
                _ => {}
            }
        }
        if minimap_drag {
            // скраб по миникарте: камера следует за курсором
            if let Some(g) = nosi_news_render::minimap_geometry(&scene, &cam, w, h) {
                let (wx, wy) = g.from_map(cx, cy);
                cam.center_on(wx, wy, w, h);
            }
        } else if left {
            let now = t0.elapsed().as_millis() as u64;
            let _ = wm.pointer_move(&mut scene, &mut cam, cx, cy, now);
        }

        let mut f = Frame::new(w, h);
        let hud = Hud {
            title: "NOSI NEWS DESKTOP",
            node: "NODE 3475F98BD59FCFC",
            peers: 3,
            channel: "SEAT:MINIFB",
            status: "CROSS-PLATFORM",
        };
        draw_desktop_chrome(&mut f, &hud);
        let order = wm.render_order(&scene);
        let _ = render_scene_ordered(&mut f, &scene, &cam, &order, wm.focused);
        draw_minimap(&mut f, &scene, &cam);
        if let Some(id) = wm.dragged() {
            nosi_news_render::draw_drag_feedback(&mut f, &scene, &cam, id, wm.snap_grid);
        }
        if let Some(target) = wm.target_under(&scene, &cam, cx, cy) {
            nosi_news_render::draw_hover(&mut f, &scene, &cam, target);
        }
        f.pointer(cx, cy);
        nosi_news_render::draw_status_bar(
            &mut f,
            &format!(
                "SEAT {}   ·   ZOOM {:.2}   ·   УЗЛОВ {}   ·   ФОКУС {}",
                seat.name(),
                cam.zoom,
                scene.ids.len(),
                wm.focused.map(|n| format!("#{n:04}")).unwrap_or_else(|| "—".into())
            ),
        );
        nosi_news_render::scanlines(&mut f);
        nosi_news_render::vignette(&mut f);
        nosi_news_render::draw_hints(&mut f, "SUPER+TAB  CTRL+-  SUPER+ARROWS");
        if let Some(lk) = &lock {
            nosi_shell::lock::draw_lock(&mut f, lk);
        }
        if let Some(p) = state {
            if cam_saved.elapsed() >= std::time::Duration::from_secs(5) {
                cam_saved = std::time::Instant::now();
                let _ = camera_state_save(p, &cam);
            }
        }
        if let Err(e) = seat.present(&f.rgba) {
            eprintln!("кадр: {e}");
            break;
        }
        if first {
            first = false;
            println!("seat: {} {}x{}, кадр показан", seat.name(), w, h);
        }
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    println!("seat закрыт: {} кадров показано", t0.elapsed().as_secs());
}

/// Открыть Wayland-хост сессии: сокет в XDG_RUNTIME_DIR, Xwayland первым клиентом.
/// Среда (WAYLAND_DISPLAY/DISPLAY) выставляется до лаунчера/автостарта — дети
/// наследуют её и открывают окна у нас. Выход из сессии (в гритер) — по Quit.
#[cfg(all(target_os = "linux", feature = "session"))]
fn session_host_open(wayland: bool) -> Option<nosi_news_wayland::Host> {
    if !wayland {
        return None;
    }
    let runtime = std::env::var("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from("/tmp"));
    let sock = runtime.join("nosi-news-0");
    let _ = std::fs::remove_file(&sock);
    let h = match nosi_news_wayland::Host::listen(&sock) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("session: wayland-хост: {e}");
            return None;
        }
    };
    println!("session: WAYLAND_DISPLAY={}", sock.display());
    std::env::set_var("WAYLAND_DISPLAY", sock.display().to_string());
    std::env::set_var("DISPLAY", ":0");
    let mut child = std::process::Command::new("Xwayland")
        .args([":0", "-nolisten", "tcp", "-ac", "-noreset"])
        .env("WAYLAND_DISPLAY", &sock)
        .spawn()
        .ok();
    match &child {
        Some(c) => println!("session: Xwayland pid {}, DISPLAY=:0", c.id()),
        None => eprintln!("session: Xwayland не найден — только Wayland-клиенты"),
    }
    std::mem::forget(child); // Xwayland живёт вместе с сессией
    Some(h)
}

#[cfg(all(target_os = "linux", feature = "session"))]
fn session_pump(h: &mut Option<nosi_news_wayland::Host>) {
    if let Some(hst) = h {
        hst.accept_pending();
        let _ = hst.dispatch();
    }
}

#[cfg(all(target_os = "linux", feature = "session"))]
fn session_drain_maximize(h: &mut Option<nosi_news_wayland::Host>) -> Vec<u32> {
    h.as_mut()
        .map(nosi_news_wayland::Host::take_maximize_requests)
        .unwrap_or_default()
}

/// Сцена и порталы кадра: клиентские (Wayland) или локальные (--seat).
#[cfg(all(target_os = "linux", feature = "session"))]
fn session_frame<'a>(
    h: Option<&'a mut nosi_news_wayland::Host>,
    local: &'a mut SceneGraph,
) -> (&'a mut SceneGraph, Option<&'a nosi_news_render::portal::Portals>) {
    match h {
        Some(hst) => {
            let st = &mut hst.state;
            (&mut st.scene, Some(&st.portals))
        }
        None => (local, None),
    }
}

/// Нода поменяла размер → клиенту configure(w, h): ack-ает и перерисовывает
/// буфер нужного размера; на commit портал обновится.
#[cfg(all(target_os = "linux", feature = "session"))]
fn session_flush_sizes(
    h: &mut Option<nosi_news_wayland::Host>,
    last: &mut std::collections::HashMap<u32, (u16, u16)>,
) {
    let Some(hst) = h else { return };
    for node in hst.state.portals.node_ids() {
        if let Some(i) = hst.state.scene.index_of(node) {
            let (ow, oh) = hst.state.scene.sizes(i);
            if ow > 0 && oh > 0 && last.get(&node) != Some(&(ow, oh)) {
                hst.configure_size(node, ow, oh);
                last.insert(node, (ow, oh));
            }
        }
    }
}

#[cfg(all(target_os = "linux", feature = "session"))]
static SESSION_QUIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(all(target_os = "linux", feature = "session"))]
extern "C" fn session_on_signal(_sig: libc::c_int) {
    SESSION_QUIT.store(true, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(all(target_os = "linux", feature = "session"))]
fn session_install_signals() {
    unsafe {
        libc::signal(2, session_on_signal as usize); // SIGINT
        libc::signal(15, session_on_signal as usize); // SIGTERM
    }
}

/// Headless-сессия: DRM недоступен (CI, виртуалки) — Wayland+Xwayland работают,
/// контрольные кадры рендерятся в session-frame.png, выход по сигналу.
#[cfg(all(target_os = "linux", feature = "session"))]
fn run_session_headless() -> Result<(), String> {
    session_install_signals();
    let mut host = session_host_open(true);
    if host.is_none() {
        return Err("wayland-хост недоступен".into());
    }
    let mut frames = 0usize;
    let mut last_frame = std::time::Instant::now() - std::time::Duration::from_secs(10);
    while !SESSION_QUIT.load(std::sync::atomic::Ordering::SeqCst) {
        session_pump(&mut host);
        // раз в 2 с — контрольный кадр: доказательство, что сцена не пустая
        if last_frame.elapsed() >= std::time::Duration::from_secs(2) {
            last_frame = std::time::Instant::now();
            let hst = host.as_ref().unwrap();
            let mut f = Frame::new(1280, 720);
            draw_desktop_chrome(
                &mut f,
                &Hud {
                    title: "NOSI NEWS SESSION",
                    node: "NODE 3475F98BD59FCFC",
                    peers: hst.state.surface_count(),
                    channel: "WAYLAND",
                    status: "HEADLESS",
                },
            );
            let scene = &hst.state.scene;
            let order: Vec<usize> = (0..scene.ids.len()).collect();
            let cam = Camera::new(0.0, 0.0, 1.0);
            let _ = render_scene_ordered(&mut f, scene, &cam, &order, None);
            for node in hst.state.portals.node_ids() {
                let _ = nosi_news_render::portal::draw_portal(&mut f, scene, &cam, &hst.state.portals, node);
            }
            let out = std::path::PathBuf::from("session-frame.png");
            if f.save_png(&out).is_ok() {
                frames += 1;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    let hst = host.as_ref().unwrap();
    println!(
        "session: кадров {frames}, поверхностей {}, порталов {}",
        hst.state.surface_count(),
        hst.state.portals.len()
    );
    Ok(())
}

// Не-Linux: null-объекты, чтобы run_seat компилировался без Wayland.
#[cfg(not(all(target_os = "linux", feature = "session")))]
fn session_pump(_: &mut Option<()>) {}
#[cfg(not(all(target_os = "linux", feature = "session")))]
fn session_drain_maximize(_: &mut Option<()>) -> Vec<u32> {
    Vec::new()
}
#[cfg(not(all(target_os = "linux", feature = "session")))]
fn session_frame<'a>(
    _: Option<&'a mut ()>,
    local: &'a mut SceneGraph,
) -> (&'a mut SceneGraph, Option<&'a nosi_news_render::portal::Portals>) {
    (local, None)
}
#[cfg(not(all(target_os = "linux", feature = "session")))]
fn session_flush_sizes(_: &mut Option<()>, _: &mut std::collections::HashMap<u32, (u16, u16)>) {}

/// Замер горячего пути: отсечение + LOD + растеризация в 1920x1080.
/// Печатает p50/p95/max кадра — числа для решения «хватает ли CPU вместо GPU».
fn probe() {
    let mut scene = SceneGraph::new();
    // 1000 узлов сеткой 40x25 по 200x120 мира, «окно» каждого — карточка
    let mut id = 1u32;
    for gy in 0..25i64 {
        for gx in 0..40i64 {
            scene.add(id, gx * 220 + 20, gy * 140 + 40, "TELEMETRY NODE ONLINE");
            if id.is_multiple_of(7) {
                scene.binding[(id - 1) as usize] = id;
            }
            id += 1;
        }
    }
    measure(&scene, Camera::new(0.0, 0.0, 1.0), "полный LOD");
    measure(&scene, Camera::new(0.0, 0.0, 0.2), "обзор: все узлы в кадре");
    measure(&scene, Camera::new(0.0, 0.0, 0.1), "LOD Badge");
}

fn measure(scene: &SceneGraph, cam: Camera, label: &str) {
    let (w, h) = (1920u32, 1080u32);
    let mut f = Frame::new(w, h);
    let frames = 240;
    let mut times = Vec::with_capacity(frames);
    let (mut drawn, mut total) = (0usize, 0usize);
    for _ in 0..frames {
        let t = std::time::Instant::now();
        draw_desktop_chrome(&mut f, &Hud {
            title: "PROBE",
            node: "NODE",
            peers: 3,
            channel: "UDP",
            status: "OK",
        });
        let r = render_scene_ordered(
            &mut f,
            scene,
            &cam,
            &(0..scene.ids.len()).collect::<Vec<_>>(),
            None,
        );
        drawn = r.0;
        total = r.1;
        draw_minimap(&mut f, scene, &cam);
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p = |q: f64| times[(q * (times.len() - 1) as f64) as usize];
    println!(
        "probe {label}: видно {drawn}/{total}, p50 {:.2} мс, p95 {:.2} мс, max {:.2} мс, ≈{:.0} fps",
        p(0.5),
        p(0.95),
        times[times.len() - 1],
        1000.0 / p(0.5)
    );
}

/// Реальная сессия: DRM/KMS вывод + evdev ввод. Linux-only (на прочих ОС —
/// честная ошибка из крейта nosi-news-display).
fn run_seat(
    pref: nosi_news_display::SeatMode,
    shell: &nosi_shell::ShellConfig,
    state: Option<&std::path::Path>,
    wayland: bool,
) -> Result<(), String> {
    use nosi_news_display::map::{RawInput, Btn};
    let mut seat = match nosi_news_display::DrmSeat::open(pref) {
        Ok(s) => s,
        // DRM нет (CI, виртуалка, контейнер) — сессия продолжается headless:
        // Wayland-сокет и Xwayland работают, кадры уходят в PNG для проверки
        Err(e) => {
            #[cfg(all(target_os = "linux", feature = "session"))]
            if wayland {
                // Если DRM-устройства в системе ЕСТЬ, а открыть не удалось — это
                // не стенд без экрана, а сломанный seat. Молча уходить в headless
                // нельзя: SDDM стартует сессию на живом VT, пользователь видит
                // чёрный экран и думает, что компьютер умер. Честно падаем.
                let has_drm = std::fs::read_dir("/dev/dri").map(|mut d| d.next().is_some()).unwrap_or(false);
                if has_drm && std::env::var_os("NOSI_NEWS_HEADLESS").is_none() {
                    return Err(format!("DRM-устройство есть, но seat не открылся: {e}"));
                }
                eprintln!("session: DRM недоступен ({e}) — headless-сессия");
                return run_session_headless();
            }
            return Err(e);
        }
    };
    // VT: если прав на /dev/tty0 нет — работаем поверх текущей графики
    let vt = seat.grab_vt().map(|_| ()).map_err(|e| eprintln!("VT не захвачен: {e}"));
    let _ = vt;
    let mut input = nosi_news_display::InputHub::open()?;
    println!(
        "seat: {} | устройств ввода: {} | Esc — выход",
        seat.mode_str(),
        input.device_count()
    );

    // Wayland-хост (только в --session): до автостарта — чтобы дети унаследовали
    // WAYLAND_DISPLAY/DISPLAY (X11-приложения идут через Xwayland)
    #[cfg(all(target_os = "linux", feature = "session"))]
    let mut host = session_host_open(wayland);
    #[cfg(not(all(target_os = "linux", feature = "session")))]
    let mut host: Option<()> = None;
    #[cfg(not(all(target_os = "linux", feature = "session")))]
    let _ = wayland;
    let mut local_scene = demo_scene();
    let mut cam = state.and_then(camera_state_load).unwrap_or_default();
    for cmd in &shell.autostart {
        spawn_app(cmd);
    }
    let mut lock: Option<nosi_shell::lock::Lock> = None;
    let mut lock_req = false;
    let pin = std::env::var("NOSI_NEWS_PIN")
        .ok()
        .filter(|p| p.len() >= 4 && p.chars().all(|c| c.is_ascii_digit()));
    let mut wm = Wm::new();
    let mut cx = (seat.width / 2) as i32;
    let mut cy = (seat.height / 2) as i32;
    let mut left = false;
    let mut minimap_drag = false;
    let mut kb = nosi_news_core::keys::Keyboard::new();
    let mut typed = String::new();
    let t0 = std::time::Instant::now();
    let mut cam_saved = t0;
    let mut last_sizes: std::collections::HashMap<u32, (u16, u16)> = Default::default();
    let mut quit = false;

    loop {
        // Wayland-сессия: принять новых клиентов и разобрать их события
        session_pump(&mut host);
        let maximize_reqs = session_drain_maximize(&mut host);
        // сцена кадра: клиентская (Wayland) или локальная (--seat демо-режим);
        // поля State заимствуются раздельно: scene мутабельно, portals иммутабельно
        let (sc, portals): (&mut SceneGraph, Option<&nosi_news_render::portal::Portals>) =
            session_frame(host.as_mut(), &mut local_scene);
        // клиенты попросили maximize (xdg_toplevel::SetMaximized) — развернуть
        for node in maximize_reqs {
            let _ = wm.maximize_node(sc, node, &cam, seat.width, seat.height);
        }
        for ev in input.poll() {
            if lock.is_some() && !matches!(ev, RawInput::Key { .. }) {
                continue; // экран заблокирован: указатель не работает
            }
            match ev {
                RawInput::Rel(r) => {
                    let (nx, ny) = nosi_news_core::pointer::move_pointer(
                        cx,
                        cy,
                        r.dx,
                        r.dy,
                        pointer_gain(),
                        seat.width,
                        seat.height,
                    );
                    cx = nx;
                    cy = ny;
                }
                RawInput::Btn { btn: Btn::Left, down: true } => {
                    // клик по миникарте — навигация, а не клик по сцене
                    let g = nosi_news_render::minimap_geometry(&*sc, &cam, seat.width, seat.height);
                    match g {
                        Some(g) if g.contains(cx, cy) => {
                            let (wx, wy) = g.from_map(cx, cy);
                            cam.center_on(wx, wy, seat.width, seat.height);
                            minimap_drag = true;
                        }
                        _ => {
                            wm.pointer_down(&*sc, &cam, cx, cy);
                            left = true;
                        }
                    }
                }
                RawInput::Btn { btn: Btn::Left, down: false } => {
                    let _ = wm.pointer_up(&mut *sc);
                    left = false;
                    minimap_drag = false;
                }
                RawInput::Btn { btn: Btn::WheelUp, .. } => {
                    let _ = wm.wheel(&mut cam, cx, cy, 1.0);
                }
                RawInput::Btn { btn: Btn::WheelDown, .. } => {
                    let _ = wm.wheel(&mut cam, cx, cy, -1.0);
                }
                RawInput::Key { code, down } => {
                    if down {
                        if let Some(lk) = lock.as_mut() {
                            match code {
                                2..=10 => lk.press_digit(char::from_u32(49 + (code - 2) as u32).unwrap()),
                                11 => lk.press_digit('0'),
                                14 => lk.backspace(),
                                28 => {
                                    if matches!(lk.submit(), nosi_shell::lock::Unlock::Ok) {
                                        lock = None;
                                    }
                                }
                                _ => {}
                            }
                            continue;
                        }
                    }
                    let evs = kb.feed(code, down, false);
                    let screen = (seat.width, seat.height);
                    if apply_keys(evs, &mut wm, &mut *sc, &mut cam, &mut kb, &mut typed, (cx, cy), screen, &shell.launch, &mut lock_req) {
                        if let Some(p) = state {
                            let _ = camera_state_save(p, &cam);
                        }
                        quit = true;
                    }
                    if lock_req {
                        lock_req = false;
                        match &pin {
                            Some(p) => {
                                let mut l = nosi_shell::lock::Lock::new();
                                l.set_pin(p);
                                lock = Some(l);
                            }
                            None => eprintln!("lock: задайте NOSI_NEWS_PIN (4+ цифр), чтобы блокировать экран"),
                        }
                    }
                }
                _ => {}
            }
        }
        if quit {
            break;
        }
        if minimap_drag {
            if let Some(g) = nosi_news_render::minimap_geometry(&*sc, &cam, seat.width, seat.height) {
                let (wx, wy) = g.from_map(cx, cy);
                cam.center_on(wx, wy, seat.width, seat.height);
            }
        } else if left {
            let now = t0.elapsed().as_millis() as u64;
            let _ = wm.pointer_move(&mut *sc, &mut cam, cx, cy, now);
        }

        let mut f = Frame::new(seat.width, seat.height);
        let layout = match kb.layout {
            nosi_news_core::keys::Layout::En => "EN",
            nosi_news_core::keys::Layout::Ru => "RU",
        };
        let status_buf;
        let status: &str = if typed.is_empty() {
            layout
        } else {
            status_buf = typed.clone();
            &status_buf
        };
        let hud = Hud {
            title: "NOSI NEWS DESKTOP",
            node: "NODE 3475F98BD59FCFC",
            peers: 3,
            channel: "SEAT",
            status,
        };
        draw_desktop_chrome(&mut f, &hud);
        let order = wm.render_order(&*sc);
        let _ = render_scene_ordered(&mut f, &*sc, &cam, &order, wm.focused);
        draw_minimap(&mut f, &*sc, &cam);
        // Пока окно тащат — тень и предпросмотр привязки к сетке.
        if let Some(id) = wm.dragged() {
            nosi_news_render::draw_drag_feedback(&mut f, &*sc, &cam, id, wm.snap_grid);
        }
        // Подсветка наведения: видно, на что сработает клик.
        if let Some(target) = wm.target_under(&*sc, &cam, cx, cy) {
            nosi_news_render::draw_hover(&mut f, &*sc, &cam, target);
        }
        // В живой сессии — обычная стрелка: с ней работают, а не любуются кадром.
        f.pointer(cx, cy);
        nosi_news_render::draw_hints(&mut f, "SUPER+TAB  CTRL+-  SUPER+ARROWS");
        // окна Wayland-клиентов (порталы) поверх сцены
        if let Some(ps) = portals {
            for node in ps.node_ids() {
                let _ = nosi_news_render::portal::draw_portal(&mut f, sc, &cam, ps, node);
            }
        }
        if let Some(lk) = &lock {
            nosi_shell::lock::draw_lock(&mut f, lk);
        }
        if let Some(p) = state {
            if cam_saved.elapsed() >= std::time::Duration::from_secs(5) {
                cam_saved = std::time::Instant::now();
                let _ = camera_state_save(p, &cam);
            }
        }
        // размер ноды поменяли (resize/maximize) — клиенту configure с размером
        session_flush_sizes(&mut host, &mut last_sizes);

        // RGBA -> XRGB8888 (alpha 0xFF игнорируется KMS, но поле должно быть заполнено)
        let mut xrgb = Vec::with_capacity(f.rgba.len());
        for px in f.rgba.as_chunks::<4>().0 {
            xrgb.extend_from_slice(&[px[2], px[1], px[0], 0xFF]);
        }
        seat.present(&xrgb)?;
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    println!("seat закрыт: {} кадров показано", t0.elapsed().as_secs());
    #[cfg(all(target_os = "linux", feature = "session"))]
    if let Some(h) = host {
        println!(
            "session: поверхностей {}, порталов {}",
            h.state.surface_count(),
            h.state.portals.len()
        );
    }
    Ok(())
}

/// Пиксельная поверхность «чужого приложения»: так выглядит буфер, который
/// отдаёт X11-мост или `wl_shm`-клиент. Рисуем его нашим же Frame и затем
/// вставляем в сцену через Portal — проверка, что чужой пиксель живёт в нашем
/// холсте с зумом и LOD.
fn legacy_terminal() -> nosi_news_render::portal::PixelSurface {
    use nosi_news_render::{ACC, BG, FG};
    let (w, h) = (320u32, 190u32);
    let mut f = Frame::new(w, h);
    // Это БУФЕР КЛИЕНТА, а не окно: рамку и заголовок рисует композитор.
    // Раньше здесь была своя шапка — она дублировала заголовок узла, и линия
    // шапки перечёркивала текст заголовка.
    f.rect(0, 0, w as i32, h as i32, BG);
    let lines = [
        "user@nosi:~$ n-osi status",
        "node   3475F98BD59FCFC",
        "peers  3   medium eth",
        "tunnel ready   credits 8000000",
        "scene  deltas 22B   hash 0x9f21c4",
        "",
        "user@nosi:~$ wm --list",
        "  7  TERM             focused",
        "  2  PRESSURE 4.6 BAR",
        "  6  NODE 3 ONLINE",
    ];
    for (i, l) in lines.iter().enumerate() {
        let color = if i == 0 || i == 6 { ACC } else { FG };
        f.text(8, 10 + i as i32 * 14, l, color);
    }
    nosi_news_render::portal::PixelSurface::new(w, h, f.rgba).expect("буфер терминала")
}

fn portal_demo() {
    use nosi_news_render::portal::{draw_portal, Portals};
    let mut scene = demo_scene();
    // «чужое» окно — обычный узел сцены с пиксельным содержимым
    scene.add(42, 210, 160, "LEGACY TERM");
    let mut portals = Portals::new();
    portals.attach(&scene, 42, legacy_terminal()).expect("attach");

    let cam = Camera::new(0.0, 0.0, 1.0);
    let mut f = Frame::new(640, 400);
    draw_desktop_chrome(&mut f, &Hud {
        title: "NOSI NEWS DESKTOP",
        node: "NODE 3475F98BD59FCFC",
        peers: 3,
        channel: "ETH",
        status: "PORTAL: 1 LEGACY APP",
    });
    let order = (0..scene.ids.len()).collect::<Vec<_>>();
    let (drawn, total) = render_scene_ordered(&mut f, &scene, &cam, &order, None);
    let blitted = draw_portal(&mut f, &scene, &cam, &portals, 42);
    draw_minimap(&mut f, &scene, &cam);
    nosi_news_render::scanlines(&mut f);
    nosi_news_render::vignette(&mut f);
    let out = std::path::PathBuf::from("docs/screenshot-portal.png");
    f.save_png(&out).expect("PNG");
    assert_png(&out);
    println!(
        "portal: узлов {drawn}/{total}, поверхность вставлена: {blitted}, версия {} → {}",
        portals.version_of(42),
        out.display()
    );
}

/// Витринный кадр 1280×720: сцена, перетаскивание, чужое окно, CRT-эффекты.
fn hero_frame() {
    use nosi_news_render::portal::{draw_portal, Portals};
    let mut scene = SceneGraph::new();
    // насосная (левая колонка)
    scene.add(1, 40, 60, "НАСОС 1 РАБОТА");
    scene.add(2, 40, 140, "ДАВЛЕНИЕ 4.6 БАР");
    scene.add(3, 40, 220, "ТЕМПЕРАТУРА 61 C");
    scene.binding[1] = 7;
    // арматура
    scene.add(4, 330, 60, "КЛАПАН 3 ОТКРЫТ");
    scene.add(5, 330, 140, "РАСХОД 12.4 М3Ч");
    // сеть
    scene.add(6, 700, 60, "УЗЕЛ 3 В СЕТИ");
    scene.add(7, 700, 140, "КРЕДИТЫ 8 000 000");
    scene.add(8, 700, 220, "ПОТЕРИ 0.0%");
    scene.binding[7] = 8;
    // зоны
    scene.add(9, 960, 60, "ШКАФ 07 / РЕАКТОРНЫЙ ОТСЕК");
    scene.add(10, 40, 430, "ЗОНА РЕМОНТА");
    scene.add(11, 960, 430, "ЗОНА ЗАПЧАСТЕЙ");

    // чужое окно — терминал X11
    scene.add(42, 330, 300, "ТЕРМИНАЛ X11");
    let mut portals = Portals::new();
    portals.attach(&scene, 42, legacy_terminal()).expect("portal");

    let cam = Camera::new(0.0, 0.0, 1.0);
    let mut wm = Wm::new();
    // фокус на окне давления
    wm.pointer_down(&scene, &cam, 80, 160);
    let _ = wm.pointer_up(&mut scene);

    let mut f = Frame::new(1280, 720);
    draw_desktop_chrome(
        &mut f,
        &Hud {
            title: "N-OSI // NEWS",
            node: "NODE 3475F98BD59FCFC",
            peers: 3,
            channel: "ETH",
            status: "СИСТЕМА В НОРМЕ",
        },
    );
    let order = wm.render_order(&scene);
    let (drawn, total) = render_scene_ordered(&mut f, &scene, &cam, &order, wm.focused);
    let _ = draw_portal(&mut f, &scene, &cam, &portals, 42);
    draw_minimap(&mut f, &scene, &cam);
    nosi_news_render::draw_status_bar(
        &mut f,
        "ОХЛАЖДЕНИЕ В НОРМЕ   ·   ДАВЛЕНИЕ 4.6 БАР   ·   РАСХОД 12.4 М3Ч   ·   КРЕДИТЫ 8 000 000   ·   ПОТЕРИ 0.0%   ·   RETX 0",
    );
    nosi_news_render::scanlines(&mut f);
    nosi_news_render::vignette(&mut f);
    let out = std::path::PathBuf::from("docs/hero.png");
    f.save_png(&out).expect("hero");
    println!("hero: узлов {drawn}/{total} → {}", out.display());

}

/// Мост к приложениям ОС: снять чужое окно (Windows, GDI) и положить его
/// Portal-узлом в нашу сцену. Доказательство переносимости «десктоп везде,
/// интеграция — через пиксельный буфер».
fn capture_demo(needle: &str) {
    use nosi_news_render::portal::{draw_portal, Portals, PixelSurface};

    let cap = nosi_news_capture::find_window(needle)
        .or_else(|| nosi_news_capture::find_window("Notepad"))
        .and_then(nosi_news_capture::capture_hwnd);
    let (cap, source) = match cap {
        Some(c) => {
            let t = c.title.clone();
            (c, format!("ОКНО «{t}»"))
        }
        None => match nosi_news_capture::capture_screen() {
            Some(c) => (c, "ВЕСЬ ЭКРАН (окно не найдено)".to_string()),
            None => {
                eprintln!("capture: не удалось снять ни окно «{needle}», ни экран");
                return;
            }
        },
    };

    let mut scene = SceneGraph::new();
    scene.add(90, 40, 40, "WINDOWS WINDOW");
    let mut portals = Portals::new();
    match PixelSurface::new(cap.w, cap.h, cap.rgba) {
        Ok(s) => {
            let _ = portals.attach(&scene, 90, s);
        }
        Err(e) => {
            eprintln!("capture: буфер не принят: {e:?}");
            return;
        }
    }

    // вписываем чужое окно в кадр 1280×720
    let cam = Camera::new(
        20.0,
        10.0,
        (1180.0 / cap.w as f64).min(600.0 / cap.h as f64).min(1.0),
    );
    let mut f = Frame::new(1280, 720);
    draw_desktop_chrome(
        &mut f,
        &Hud {
            title: "N-OSI // NEWS",
            node: "NODE 3475F98BD59FCFC",
            peers: 1,
            channel: "WIN32 GDI",
            status: "МОСТ АКТИВЕН",
        },
    );
    let order: Vec<usize> = (0..scene.ids.len()).collect();
    let _ = render_scene_ordered(&mut f, &scene, &cam, &order, Some(90));
    let _ = draw_portal(&mut f, &scene, &cam, &portals, 90);
    nosi_news_render::draw_status_bar(
        &mut f,
        &format!(
            "{source}   ·   {}×{} px   ·   ЗАХВАТ GDI PrintWindow   ·   ВВОД НЕ ПРОБРАСЫВАЕТСЯ",
            cap.w, cap.h
        ),
    );
    nosi_news_render::scanlines(&mut f);
    nosi_news_render::vignette(&mut f);
    let out = std::path::PathBuf::from("docs/capture-bridge.png");
    f.save_png(&out).expect("capture png");
    println!("мост: {source} {}×{} → {}", cap.w, cap.h, out.display());
}

/// Загрузить конфиг шелла: из файла, иначе встроенный.
fn load_shell(path: Option<&std::path::Path>) -> nosi_shell::ShellConfig {
    match path {
        Some(p) => match std::fs::read_to_string(p) {
            Ok(text) => match nosi_shell::ShellConfig::parse(&text) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("конфиг {}: {e}
беру встроенный", p.display());
                    nosi_shell::ShellConfig::default_config()
                }
            },
            Err(e) => {
                eprintln!("конфиг {}: {e}
беру встроенный", p.display());
                nosi_shell::ShellConfig::default_config()
            }
        },
        None => nosi_shell::ShellConfig::default_config(),
    }
}

/// `--shell-check`: показать, что понял шелл, и предупредить о подозрительном.
fn shell_check(path: Option<&std::path::Path>) {
    use nosi_shell::Widget;
    let cfg = load_shell(path);
    let set = nosi_news_render::typeface::SETS[cfg.font_index()].label;
    println!("конфиг: {} · шрифт: {set}", path.map(|p| p.display().to_string()).unwrap_or_else(|| "встроенный".into()));
    println!("панель: {} px", cfg.bar.height);
    let names = |ws: &[Widget]| {
        ws.iter()
            .map(|w| match w {
                Widget::Label(t) => format!("Label(\"{t}\")"),
                Widget::Clock(f) => format!("Clock({f})"),
                Widget::Hint(t) => format!("Hint(\"{t}\")"),
                other => format!("{other:?}"),
            })
            .collect::<Vec<_>>()
            .join(" · ")
    };
    println!("  слева:  {}", names(&cfg.bar.left));
    println!("  центр:  {}", names(&cfg.bar.center));
    println!("  справа: {}", names(&cfg.bar.right));
    match &cfg.dock {
        Some(d) => println!("док: {} px, разделы: {}", d.height, d.items.join(" / ")),
        None => println!("док: выключен"),
    }
    println!(
        "уведомления: max {}, ttl {} мс, ширина {}",
        cfg.notifications.max, cfg.notifications.ttl_ms, cfg.notifications.width
    );
    // предупреждения — то, что пользователь чаще всего путает
    let all: Vec<&Widget> = cfg.bar.left.iter().chain(&cfg.bar.center).chain(&cfg.bar.right).collect();
    if !all.iter().any(|w| matches!(w, Widget::Clock(_))) {
        println!("⚠ нет Clock — на панели не будет времени");
    }
    if cfg.notifications.max > 8 {
        println!("⚠ max уведомлений > 8 — стопка займёт пол-экрана");
    }
    if cfg.bar.height < 28 || cfg.bar.height > 80 {
        println!("⚠ высота панели {} px вне разумного диапазона 28..80", cfg.bar.height);
    }
    if cfg.installed_font_ok() {
        println!("шрифт найден");
    } else {
        println!("⚠ font_set не найден в наборе — будет активный по умолчанию");
    }
}

/// Витрина шелла: сцена + панель из конфига + уведомления.
fn shell_demo(path: Option<&std::path::Path>) {
    use nosi_news_render::portal::{draw_portal, Portals};
    use nosi_shell::{Level, Notification, NotificationCenter, ShellState};

    let mut scene = demo_scene();
    scene.add(42, 330, 300, "ТЕРМИНАЛ X11");
    let mut portals = Portals::new();
    portals.attach(&scene, 42, legacy_terminal()).expect("portal");
    let cam = Camera::new(0.0, 0.0, 1.0);
    let wm = Wm::new();

    let cfg = load_shell(path);
    let mut notes = NotificationCenter::new(cfg.notifications.max);
    notes.push(Notification::new("Сеть", "появился пир 0x1A2B на eth", Level::Info).at(0));
    notes.push(Notification::new("Давление", "4.6 бар → 5.2 бар, клапан 3", Level::Warn).at(200));
    notes.push(Notification::new("Критично", "насос 1: вибрация 7.9 мм/с", Level::Critical).at(400));

    let st = ShellState {
        node: "NODE 3475F98BD59FCFC".into(),
        peers: 3,
        medium: "eth".into(),
        loss_pct: 0.4,
        clock: "04:20".into(),
        output_id: 0,
        battery: Some(87),
        temp_c: Some(61),
        section: "СЕКТОР 07".into(),
    };

    let mut f = Frame::new(1280, 800);
    let order = wm.render_order(&scene);
    let _ = render_scene_ordered(&mut f, &scene, &cam, &order, None);
    let _ = draw_portal(&mut f, &scene, &cam, &portals, 42);
    draw_minimap(&mut f, &scene, &cam);
    let n = nosi_shell::render_shell(&mut f, &cfg, &st, &notes, 1_500);
    nosi_news_render::draw_status_bar(
        &mut f,
        "SHELL: shell.ron · ВВОД: KEYMAP OK · ЗВУК: СИСТЕМНЫЙ · КОНФИГ ПРОВЕРЯЕТСЯ --shell-check",
    );
    nosi_news_render::scanlines(&mut f);
    nosi_news_render::vignette(&mut f);
    let out = std::path::PathBuf::from("docs/shell.png");
    f.save_png(&out).expect("shell png");
    println!("шелл: уведомлений {n} → {}", out.display());
}

/// Мультимонитор: два выхода как прямоугольники мира, каждый со своей камерой.
fn duo_demo() {
    use nosi_news_core::output::{Layout, Output};

    let mut scene = SceneGraph::new();
    scene.add(1, 40, 60, "ЛЕВЫЙ МОНИТОР: НАСОС 1");
    scene.add(2, 40, 140, "ДАВЛЕНИЕ 4.6 БАР");
    scene.add(3, 1400, 60, "ПРАВЫЙ МОНИТОР: УЗЕЛ 3");
    scene.add(4, 1400, 140, "КРЕДИТЫ 8 000 000");
    scene.add(5, 700, 500, "МЕЖДУ ЭКРАНАМИ");

    let mut layout = Layout::single(1280, 720);
    layout.add(Output::new(1, 1280, 0, 1280, 720));
    let base = Camera::new(0.0, 0.0, 1.0);

    let mut screen0 = Frame::new(624, 390);
    let mut screen1 = Frame::new(624, 390);
    if let Some(c0) = layout.camera_for(0, &base) {
        let _ = render_scene_ordered(&mut screen0, &scene, &c0, &[0, 1, 4], None);
        nosi_news_render::draw_status_bar(&mut screen0, "ВЫХОД 0 · 1280×720 · МИР (0,0)");
    }
    if let Some(c1) = layout.camera_for(1, &base) {
        let _ = render_scene_ordered(&mut screen1, &scene, &c1, &[2, 3, 4], None);
        nosi_news_render::draw_status_bar(&mut screen1, "ВЫХОД 1 · 1280×720 · СМЕЩЕНИЕ +1280");
    }

    let mut f = Frame::new(1280, 420);
    f.rect(0, 0, 1280, 420, [4, 5, 7]);
    nosi_news_render::blit_scaled(&mut f, &screen0, 8, 8, 624, 390);
    nosi_news_render::blit_scaled(&mut f, &screen1, 648, 8, 624, 390);
    for (x, w) in [(8i32, 624i32), (648, 624)] {
        f.rect(x - 1, 7, w + 2, 1, [34, 43, 52]);
        f.rect(x - 1, 7 + 391, w + 2, 1, [34, 43, 52]);
        f.rect(x - 1, 7, 1, 392, [34, 43, 52]);
        f.rect(x + w, 7, 1, 392, [34, 43, 52]);
    }
    let out = std::path::PathBuf::from("docs/multimonitor.png");
    f.save_png(&out).expect("duo png");
    println!("мультимонитор → {}", out.display());
}

/// Удалённый экран: хост отдаёт снимок сцены и поток дельт, зритель рисует
/// то же состояние у себя. Обе стороны — в одном процессе, через настоящий UDP.
fn view_demo() {
    use nosi_news_proto::feed;
    use std::net::UdpSocket;

    let host_sock = UdpSocket::bind("127.0.0.1:0").expect("host bind");
    let host_addr = host_sock.local_addr().expect("host addr");
    host_sock
        .set_read_timeout(Some(std::time::Duration::from_millis(500)))
        .ok();

    // ---- хост: держит мир и раздаёт состояние
    let host = std::thread::spawn(move || {
        let mut scene = demo_scene();
        let mut buf = [0u8; 2048];
        // ждём HELLO от зрителя
        let viewer = loop {
            match host_sock.recv_from(&mut buf) {
                Ok((n, from)) if n == 1 && buf[0] == feed::TAG_HELLO => break from,
                Ok(_) => continue,
                Err(_) => continue,
            }
        };
        host_sock
            .send_to(&feed::snapshot(&scene), viewer)
            .expect("snapshot");

        let mut sent = 0usize;
        for step in 0..24i64 {
            // «живой» мир: окно едет по холсту
            let d = scene
                .set_pos(2, 20 + step * 12, 94 + step * 6)
                .expect("delta");
            let pkt = feed::deltas(&[d]);
            host_sock.send_to(&pkt, viewer).expect("delta");
            sent += 1;
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        (scene.state_hash(), sent)
    });

    // ---- зритель: получает снимок + дельты и рисует у себя
    let view_sock = UdpSocket::bind("127.0.0.1:0").expect("view bind");
    view_sock
        .set_read_timeout(Some(std::time::Duration::from_millis(1200)))
        .ok();
    view_sock
        .send_to(&[feed::TAG_HELLO], host_addr)
        .expect("hello");

    let mut local = SceneGraph::new();
    let mut buf = [0u8; 4096];
    let mut msgs = 0usize;
    let mut deltas_applied = 0usize;
    // тишина — хост закончил
    while let Ok((n, _)) = view_sock.recv_from(&mut buf) {
        if let Ok(k) = feed::apply(&mut local, &buf[..n]) {
            msgs += 1;
            if buf[0] == feed::TAG_DELTAS {
                deltas_applied += k;
            }
        }
    }

    let (host_hash, sent) = host.join().expect("host thread");
    assert_eq!(
        local.state_hash(),
        host_hash,
        "зритель и хост в одном состоянии после потока дельт"
    );

    let cam = Camera::new(0.0, 0.0, 1.0);
    let mut f = Frame::new(1280, 720);
    draw_desktop_chrome(
        &mut f,
        &Hud {
            title: "N-OSI // NEWS",
            node: "ЗРИТЕЛЬ (УДАЛЁННЫЙ ЭКРАН)",
            peers: 1,
            channel: "UDP FEED",
            status: "СИНХРОННО",
        },
    );
    let order: Vec<usize> = (0..local.ids.len()).collect();
    let portals = nosi_news_render::portal::Portals::default();
    let _ = render_scene_ordered(&mut f, &local, &cam, &order, None);
    for node in portals.node_ids() {
        let _ = nosi_news_render::portal::draw_portal(&mut f, &local, &cam, &portals, node);
    }
    draw_minimap(&mut f, &local, &cam);
    nosi_news_render::draw_status_bar(
        &mut f,
        &format!(
            "ПРИНЯТО: 1 СНИМОК + {deltas_applied} ДЕЛЬТ (пакетов {msgs}, хост отправил {sent}) · СОСТОЯНИЕ СОВПАЛО",
        ),
    );
    nosi_news_render::scanlines(&mut f);
    nosi_news_render::vignette(&mut f);
    let out = std::path::PathBuf::from("docs/view-remote.png");
    f.save_png(&out).expect("view png");
    println!(
        "удалённый экран: пакетов {msgs}, дельт {deltas_applied}, state_hash совпал ({host_hash:016x}) → {}",
        out.display()
    );
}

/// Хост сцены: один узел держит мир, удалённые экраны рисуют его у себя.
/// Ждёт `HELLO`, отдаёт снимок, дальше шлёт только дельты (22 Б на движение окна).
fn serve_scene(addr: &str) {
    use nosi_news_proto::feed;
    use std::net::UdpSocket;

    let sock = UdpSocket::bind(addr).expect("bind");
    sock.set_read_timeout(Some(std::time::Duration::from_millis(50)))
        .ok();
    println!("хост сцены на {}", sock.local_addr().unwrap());

    let mut scene = demo_scene();
    let mut viewers: Vec<std::net::SocketAddr> = Vec::new();
    let mut buf = [0u8; 2048];
    let mut step = 0i64;
    loop {
        // приём HELLO
        while let Ok((n, from)) = sock.recv_from(&mut buf) {
            if n == 1 && buf[0] == feed::TAG_HELLO {
                if !viewers.contains(&from) {
                    viewers.push(from);
                    println!("зритель {from} (всего {})", viewers.len());
                }
                let _ = sock.send_to(&feed::snapshot(&scene), from);
            }
        }
        // шаг мира: окно едет, зрителям уходит дельта
        step += 1;
        let x = 20 + (step % 40) * 12;
        let y = 94 + ((step / 2) % 20) * 6;
        if let Some(d) = scene.set_pos(2, x, y) {
            let pkt = feed::deltas(&[d]);
            viewers.retain(|v| sock.send_to(&pkt, v).is_ok());
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
}

/// Зритель: подключается к хосту сцены и рисует его мир у себя.
/// Без пакетов 5 с — считает сессию завершённой и сохраняет кадр.
fn view_remote(host: &str, seconds: u64, click: Option<(i32, i32)>) {
    use nosi_news_proto::feed;
    use std::net::UdpSocket;

    let host_addr: std::net::SocketAddr = host.parse().expect("host:port");
    let sock = UdpSocket::bind("0.0.0.0:0").expect("bind");
    sock.set_read_timeout(Some(std::time::Duration::from_millis(2000)))
        .ok();
    sock.send_to(&[feed::TAG_HELLO], host_addr).expect("hello");
    println!("подключаюсь к {host_addr}");
    // ввод с удалённого экрана: нажатие и отпускание в точке мира
    if let Some((x, y)) = click {
        for ev in [feed::Input::Press { x, y }, feed::Input::Release { x, y }] {
            let _ = sock.send_to(&ev.encode(), host_addr);
        }
        println!("ввод отправлен: клик ({x}, {y})");
    }

    let mut local = SceneGraph::new();
    let mut portals = nosi_news_render::portal::Portals::new();
    let mut window_frames = 0usize;
    let mut buf = [0u8; 65535];
    let mut deltas = 0usize;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(seconds.max(1));
    while std::time::Instant::now() < deadline {
        if let Ok((n, from)) = sock.recv_from(&mut buf) {
            let _ = from;
            if let Some((node, w, h, png)) = feed::parse_window(&buf[..n]) {
                // общий кадр окна: кладём пиксели в Portal-узел сцены
                if local.ids.iter().all(|&id| id != node) {
                    local.add(node, 520, 320, &format!("SHARED WINDOW {node}"));
                }
                if portals.attach_png(&local, node, png).is_ok() {
                    window_frames += 1;
                    if window_frames == 1 {
                        println!("окно {node}: {w}×{h}, кадры приняты");
                    }
                }
                continue;
            }
            if let Ok(k) = feed::apply(&mut local, &buf[..n]) {
                if buf[0] == feed::TAG_DELTAS {
                    deltas += k;
                }
            }
        }
    }

    let cam = Camera::new(0.0, 0.0, 1.0);
    let mut f = Frame::new(1280, 720);
    draw_desktop_chrome(
        &mut f,
        &Hud {
            title: "N-OSI // NEWS",
            node: "УДАЛЁННЫЙ ЭКРАН",
            peers: 1,
            channel: "UDP FEED",
            status: "СИНХРОННО",
        },
    );
    let order: Vec<usize> = (0..local.ids.len()).collect();
    let _ = render_scene_ordered(&mut f, &local, &cam, &order, None);
    for node in portals.node_ids() {
        let _ = nosi_news_render::portal::draw_portal(&mut f, &local, &cam, &portals, node);
    }
    draw_minimap(&mut f, &local, &cam);
    nosi_news_render::draw_status_bar(
        &mut f,
        &format!("УДАЛЁННЫЙ МИР: {} ОБЪЕКТОВ · ДЕЛЬТ {deltas} · {host}", local.ids.len()),
    );
    let out = std::path::PathBuf::from("docs/view-live.png");
    f.save_png(&out).expect("view png");
    let pos = local
        .ids
        .iter()
        .position(|&id| id == 2)
        .map(|i| (local.x[i], local.y[i]));
    if let Some((x, y)) = pos {
        println!("узел 2: ({x}, {y})");
    }
    println!(
        "состояние: {} объектов, дельт {deltas}, кадров окна {window_frames} → {}",
        local.ids.len(),
        out.display()
    );
}

/// Хост сцены для удалённого экрана через N-OSI: не слушает порт, а шлёт снимок и
/// дельты в мост узла (`nosi-tund --scene`). Мост заворачивает эти байты в капсулы.
fn push_scene(addr: &str) {
    use nosi_news_proto::feed;
    use std::net::UdpSocket;

    let bridge: std::net::SocketAddr = addr.parse().expect("--push-scene ip:port");
    let sock = UdpSocket::bind("127.0.0.1:0").expect("bind");
    sock.set_nonblocking(true).ok();
    println!("сцена → мост {bridge} (локальный порт {})", sock.local_addr().unwrap());

    let mut scene = demo_scene();
    // Шаринг окна: своя пиксель-поверхность (как Portal-узел), кадры — PNG.
    let (win_w, win_h, win_png) = shared_window_frame();
    scene.add(42, 520, 320, "SHARED WINDOW 42");
    let mut step: i64 = 0;
    // после первого ввода хост перестаёт «играть сцену»: управление у зрителя
    let mut manual = false;
    let mut last_snap = std::time::Instant::now() - std::time::Duration::from_secs(1);
    let mut buf = [0u8; 2048];
    loop {
        // HELLO от зрителя приходит через мост: отвечаем снимком; ввод — двигаем окно
        while let Ok((n, from)) = sock.recv_from(&mut buf) {
            if n == 1 && buf[0] == feed::TAG_HELLO {
                let _ = sock.send_to(&feed::snapshot(&scene), from);
                println!("зритель {from}: отправлен снимок");
                continue;
            }
            if let Some(ev) = feed::Input::decode(&buf[..n]) {
                let (x, y) = match ev {
                    feed::Input::Move { x, y }
                    | feed::Input::Press { x, y }
                    | feed::Input::Release { x, y } => (x, y),
                };
                // примитив удалённого ввода: клик по узлу 2 переносит его в точку мира
                if let Some(d) = scene.set_pos(2, x as i64, y as i64) {
                    let _ = sock.send_to(&feed::deltas(&[d]), bridge);
                    println!("ввод: узел 2 → ({x}, {y})");
                    manual = true;
                }
            }
        }
        // периодический снимок — для тех, кто подключился позже
        if last_snap.elapsed() > std::time::Duration::from_millis(700) {
            let _ = sock.send_to(&feed::snapshot(&scene), bridge);
            // кадр окна: отдельный пакет, у него свой идентификатор узла
            let _ = sock.send_to(
                &feed::window_frame(42, win_w, win_h, &win_png),
                bridge,
            );
            last_snap = std::time::Instant::now();
        }
        if !manual {
            step += 1;
            let x = 20 + (step % 40) * 12;
            let y = 94 + ((step / 2) % 20) * 6;
            if let Some(d) = scene.set_pos(2, x, y) {
                let _ = sock.send_to(&feed::deltas(&[d]), bridge);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
}


/// Небольшое «окно» для шаринга: рамка, заголовок и две строки телеметрии.
fn shared_window_frame() -> (u16, u16, Vec<u8>) {
    use nosi_news_render::typeface::{self, TextStyle};
    let (w, h) = (320u32, 180u32);
    let mut f = Frame::new(w, h);
    f.rect(0, 0, w as i32, h as i32, [0x1a, 0x1f, 0x22]);
    f.rect(0, 0, w as i32, 26, [0x0d, 0x0f, 0x10]);
    f.rect(0, 26, w as i32, 1, [0x34, 0x45, 0x4c]);
    f.rect(0, 0, 3, h as i32, [0xbb, 0x71, 0x25]);
    typeface::draw_in(
        0,
        &mut f,
        12,
        8,
        "SHARED WINDOW // NOSI NEWS",
        &TextStyle::mono(10.0, [0xeb, 0xd3, 0xa2]).tracking(0.5),
    );
    typeface::draw_in(0, &mut f, 12, 48, "NODE 3475F98B", &TextStyle::mono(11.0, [0xb5, 0xde, 0xcc]));
    typeface::draw_in(0, &mut f, 12, 74, "PRESSURE 4.6 BAR", &TextStyle::mono(11.0, [0xeb, 0xd3, 0xa2]));
    typeface::draw_in(0, &mut f, 12, 100, "FLOW 12.4 M3H", &TextStyle::mono(11.0, [0xa1, 0xa3, 0x9a]));
    typeface::draw_in(0, &mut f, 12, 140, "READ-ONLY SHARE", &TextStyle::mono(9.0, [0xbb, 0x71, 0x25]));
    (w as u16, h as u16, f.to_png())
}


/// `--a11y-dump`: семантическое дерево сцены в JSON (база для моста AT-SPI).
fn a11y_dump() {
    use nosi_news_core::a11y;
    let scene = demo_scene();
    let cam = Camera::new(0.0, 0.0, 1.0);
    let nodes = a11y::tree(&scene, &cam, 1280, 800, Some(2), &|_| false);
    println!("{}", a11y::to_json(&nodes));
}

/// `--lock-demo`: оверлей блокировки поверх стола.
fn lock_demo() {
    use nosi_shell::lock::{draw_lock, Lock};
    let scene = demo_scene();
    let cam = Camera::new(0.0, 0.0, 1.0);
    let wm = Wm::new();
    let mut f = Frame::new(1280, 800);
    let order = wm.render_order(&scene);
    let _ = render_scene_ordered(&mut f, &scene, &cam, &order, None);
    let mut lock = Lock::new();
    lock.set_pin("2468");
    for d in "24".chars() {
        lock.press_digit(d);
    }
    draw_lock(&mut f, &lock);
    nosi_news_render::draw_status_bar(&mut f, "LOCK: PIN, 3 ПОПЫТКИ, FAIL-CLOSED · logind-мост впереди");
    let out = std::path::PathBuf::from("docs/lock.png");
    f.save_png(&out).expect("lock png");
    println!("блокировка → {}", out.display());
}

/// `--planes-demo`: сцена + «видео»-плоскость и оверлей — проверка модели плоскостей.
fn planes_demo() {
    use nosi_news_render::plane::{composite, Plane};
    let scene = demo_scene();
    let cam = Camera::new(0.0, 0.0, 1.0);
    let wm = Wm::new();
    let mut f = Frame::new(1280, 800);
    let order = wm.render_order(&scene);
    let _ = render_scene_ordered(&mut f, &scene, &cam, &order, None);

    // «видео»: градиентная плоскость, масштабируется из 64×36 в 480×270
    let (sw, sh) = (64u32, 36u32);
    let mut video = Vec::with_capacity((sw * sh * 4) as usize);
    for y in 0..sh {
        for x in 0..sw {
            let r = (x * 255 / sw) as u8;
            let g = (y * 255 / sh) as u8;
            video.extend_from_slice(&[r, g, 0x40, 255]);
        }
    }
    let video = Plane::new(sw, sh, video).at(60, 520, 480, 270).z(10).with_alpha(230);
    // полупрозрачный оверлей поверх
    let mut badge = Vec::with_capacity(64 * 64 * 4);
    for _ in 0..(64 * 64) {
        badge.extend_from_slice(&[0xbb, 0x71, 0x25, 255]);
    }
    let badge = Plane::new(64, 64, badge).at(560, 560, 160, 160).z(20).with_alpha(140);
    let n = composite(&mut f, &[video, badge]);
    nosi_news_render::draw_status_bar(
        &mut f,
        &format!("PLANES: {n} · МОДЕЛЬ ПЛОСКОСТЕЙ (буфер/масштаб/альфа/z) · EGL/DRM — ДАЛЬШЕ"),
    );
    let out = std::path::PathBuf::from("docs/planes.png");
    f.save_png(&out).expect("planes png");
    println!("плоскости: {n} → {}", out.display());
}


/// `--a11y-serve`: опубликовать дерево сцены на шине D-Bus (блокирует поток).
fn a11y_serve() {
    #[cfg(feature = "a11y")]
    {
        use nosi_news_core::a11y::tree;
        let scene = demo_scene();
        let cam = Camera::new(0.0, 0.0, 1.0);
        let nodes = tree(&scene, &cam, 1280, 800, Some(2), &|_| false);
        let items: Vec<nosi_news_a11y::Item> = nodes.iter().map(Into::into).collect();
        println!(
            "доступность: {} узлов → {} на сессионной шине ({})",
            items.len(),
            nosi_news_a11y::BUS_NAME,
            nosi_news_a11y::ROOT_PATH
        );
        match nosi_news_a11y::serve(items) {
            Ok(_conn) => loop {
                std::thread::sleep(std::time::Duration::from_secs(3600));
            },
            Err(e) => eprintln!("шина недоступна: {e} (нужен запуск в сессии с D-Bus)"),
        }
    }
    #[cfg(not(feature = "a11y"))]
    eprintln!("сборка без feature `a11y`: cargo run --features a11y -- --a11y-serve");
}

/// `--gpu-probe`: поднять EGL, загрузить плоскость текстурой и прочитать обратно.
fn gpu_probe() {
    #[cfg(feature = "egl")]
    {
        use nosi_news_render::plane::Plane;
        match nosi_news_gpu::Gpu::new() {
            Ok(gpu) => {
                println!("EGL: {}", gpu.renderer());
                let (w, h) = (16u32, 16u32);
                let mut px = Vec::with_capacity((w * h * 4) as usize);
                for i in 0..(w * h) {
                    let v = (i % 256) as u8;
                    px.extend_from_slice(&[v, v / 2, 255 - v, 255]);
                }
                let plane = Plane::new(w, h, px);
                match gpu.roundtrip(&plane) {
                    Ok(back) => {
                        let same = back == plane.rgba;
                        println!("плоскость {w}×{h}: round-trip {}", if same { "побитово" } else { "РАСХОЖДЕНИЕ" });
                    }
                    Err(e) => println!("плоскость: ошибка {e}"),
                }
            }
            Err(e) => eprintln!("EGL недоступен: {e}"),
        }
    }
    #[cfg(not(feature = "egl"))]
    eprintln!("сборка без feature `egl`: cargo run --features egl -- --gpu-probe");
}


/// `--hdr-demo`: PQ → тонмаппинг в SDR, политика VRR и раскладка KMS-запроса.
fn hdr_demo() {
    use nosi_news_display::hdr::{pq_eotf, tonemap_srgb, HdrMeta};
    use nosi_news_display::kms::hdr_blob;
    use nosi_news_display::vrr::{pick_refresh, VrrCap};

    let meta = HdrMeta::pq_1000();
    let mut f = Frame::new(1280, 800);
    f.rect(0, 0, 1280, 800, [0x0d, 0x0f, 0x10]);

    // Верхняя полоса: PQ-код, как он пришёл бы от HDR-источника
    // Нижняя: тот же код, ужатый тонмаппингом в SDR (видно, что тени не проваливаются)
    for x in 0..1280i32 {
        let code = x as f32 / 1279.0;
        let nits = pq_eotf(code);
        let mapped = tonemap_srgb(nits, 1000.0);
        let raw = (code * 255.0).round() as u8;
        f.rect(x, 260, 1, 120, [raw, raw, raw]);
        f.rect(x, 420, 1, 120, [mapped, mapped, mapped]);
    }
    let title = nosi_news_render::typeface::TextStyle::display(15.0, [0xeb, 0xd3, 0xa2]).tracking(1.0);
    nosi_news_render::typeface::draw(&mut f, 40, 220, "PQ КОД → СЫРОЙ sRGB (клип)", &title);
    nosi_news_render::typeface::draw(&mut f, 40, 380, "PQ → ТОНМАППИНГ 1000 НИТ → sRGB", &title);

    let cap = VrrCap::new(48.0, 144.0, true);
    let mut lines = vec![
        format!(
            "HDR: bpc {} · eotf PQ · BT2020_RGB · блоб {} Б",
            meta.max_bpc,
            hdr_blob(&meta).len()
        ),
        "VRR: панель 48–144 Гц, LFC включён".to_string(),
    ];
    for hz in [24.0_f32, 30.0, 60.0, 90.0, 144.0, 300.0] {
        let p = pick_refresh(hz, cap);
        lines.push(format!(
            "  контент {:>5.1} Гц → {:>5.2} Гц × {}",
            hz,
            p.refresh_centihz as f32 / 100.0,
            p.repeats
        ));
    }
    let mono = nosi_news_render::typeface::TextStyle::mono(11.0, [0xa1, 0xa3, 0x9a]).tracking(0.2);
    for (i, l) in lines.iter().enumerate() {
        nosi_news_render::typeface::draw(&mut f, 60, 552 + i as i32 * 22, l, &mono);
    }
    nosi_news_render::draw_status_bar(&mut f, "HDR/VRR: МАТЕМАТИКА И KMS-ЗАПРОС · IOCTL DRM — НА НОУТЕ");
    f.save_png(&std::path::PathBuf::from("docs/hdr-vrr.png")).expect("hdr png");
    println!("HDR/VRR → docs/hdr-vrr.png");
    for l in lines {
        println!("{l}");
    }
}

/// `--help`: что умеет бинарь и как это запускать.
fn help() {
    println!(
        "nosi-news {} — десктоп-сервер N-OSI NeWS

Обычное использование:
  nosi-news.exe --window                 живое окно (перетаскивание, зум, фокус)
  nosi-news.exe --demo                   все демо-кадры в ./demo/
  nosi-news.exe --doctor                 проверить окружение и готовность

Кадры (PNG):
  --out <файл>            кадр сцены (по умолчанию news-desktop.png)
  --zoom <x> --pan <x y>  камера
  --hero                  витринный кадр → docs/hero.png
  --shell-demo            панель с уведомлениями
  --duo                   два выхода и камера на каждый
  --lock-demo             экран блокировки
  --planes-demo           плоскости (GPU-модель)
  --hdr-demo              HDR/VRR: PQ, тонмаппинг, частоты

Сеть и приложения:
  --serve-scene <addr>    отдавать сцену по UDP
  --view <addr>           смотреть чужую сцену
  --push-scene <addr>     отдать сцену и окно
  --capture-demo <имя>    захватить окно ОС в Portal-узел (Windows)
  --input-demo            цепочка ввода: протокол → Portal → WM (TCP-кадры)
  --state [файл]          сохранить/восстановить камеру между запусками
  --shell-check [файл]    проверить shell.ron и показать, что в нём
  --session               настоящая сессия: DRM-вывод + Wayland + Xwayland;
                          выбирается в GDM/LightDM/SDDM (см. README «Сессия»)
  --seat                  DRM/KMS на TTY (Linux, нужен root)

Диагностика:
  --a11y-dump             дерево доступности в JSON
  --a11y-serve            дерево на шине D-Bus (feature a11y)
  --gpu-probe             EGL: контекст и round-trip текстуры (feature egl)
  --probe                 замер отсечения на 1000 узлах
  --version, --help
",
        env!("CARGO_PKG_VERSION")
    );
}

/// `--doctor`: что есть в системе и какие режимы заработают.
fn doctor() {
    println!("nosi-news {} · окружение", env!("CARGO_PKG_VERSION"));
    println!("  ос: {} {}", std::env::consts::OS, std::env::consts::ARCH);

    #[cfg(feature = "egl")]
    match nosi_news_gpu::Gpu::new() {
        Ok(g) => println!("  ✓ EGL: {}", g.renderer()),
        Err(e) => println!("  ! EGL: {e} (кадры и сеть работают без него)"),
    }
    #[cfg(not(feature = "egl"))]
    println!("  — EGL: не собрано (feature `egl`)");

    #[cfg(feature = "a11y")]
    match zbus_probe() {
        Ok(name) => println!("  ✓ D-Bus: сессионная шина {name}"),
        Err(e) => println!("  ! D-Bus: {e} (дерево доступности недоступно)"),
    }
    #[cfg(not(feature = "a11y"))]
    println!("  — D-Bus: не собрано (feature `a11y`)");

    #[cfg(all(target_os = "linux", feature = "session"))]
    {
        let drm = std::path::Path::new("/dev/dri").read_dir().map(|d| d.count()).unwrap_or(0);
        if drm > 0 {
            println!("  ✓ DRM: /dev/dri ({drm} узла) — можно пробовать --seat");
            match nosi_news_display::seat_probe() {
                Ok(s) => println!("  ✓ seat: {s}"),
                Err(e) => println!("  ! seat: {e}"),
            }
        } else {
            println!("  ! DRM: /dev/dri пуст — --seat недоступен");
        }
        match std::env::var("WAYLAND_DISPLAY") {
            Ok(v) => println!("  ✓ Wayland: WAYLAND_DISPLAY={v} (можно вести клиентов)"),
            Err(_) => println!("  — Wayland: WAYLAND_DISPLAY не задан (мы можем быть сервером сами)"),
        }
        let xway = which("Xwayland");
        match xway {
            Some(p) => println!("  ✓ Xwayland: {p}"),
            None => println!("  ! Xwayland не найден — X11-приложения внутрь не попадут"),
        }
    }

    println!("  ✓ шрифты: вшиты в бинарь (OFL)");
    println!("
готовность:");
    println!("  кадры/демо/сеть: можно");
    #[cfg(feature = "window")]
    println!("  живое окно: можно (--window)");
    #[cfg(all(target_os = "linux", feature = "session"))]
    println!("  Wayland-сессия: {}", if which("Xwayland").is_some() { "можно (--session)" } else { "без Xwayland — только Wayland-клиенты" });
    println!("  подсказка: nosi-news --demo — посмотреть всё сразу");
}

#[cfg(feature = "a11y")]
fn zbus_probe() -> Result<String, String> {
    let c = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
    Ok(c.unique_name().map(|n| n.to_string()).unwrap_or_default())
}

#[cfg(all(target_os = "linux", feature = "session"))]
fn which(bin: &str) -> Option<String> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths).find_map(|d| {
            let p = d.join(bin);
            if p.is_file() {
                Some(p.display().to_string())
            } else {
                None
            }
        })
    })
}

/// `--demo`: все кадры за один запуск — чтобы «скачал и увидел».
fn demo_all() {
    let dir = std::path::PathBuf::from("demo");
    let _ = std::fs::create_dir_all(&dir);
    let mut made: Vec<&str> = Vec::new();

    hero_frame();
    shell_demo(None);
    duo_demo();
    lock_demo();
    planes_demo();
    hdr_demo();

    // каждая демо-функция пишет в docs/ — переносим в demo/ под понятными именами
    let pairs = [
        ("docs/hero.png", "demo/1-desktop.png", "стол"),
        ("docs/shell.png", "demo/2-shell.png", "панель и уведомления"),
        ("docs/multimonitor.png", "demo/3-two-screens.png", "два экрана"),
        ("docs/lock.png", "demo/4-lock.png", "блокировка"),
        ("docs/planes.png", "demo/5-planes.png", "плоскости"),
        ("docs/hdr-vrr.png", "demo/6-hdr-vrr.png", "HDR/VRR"),
    ];
    for (src, dst, label) in pairs {
        if std::fs::copy(src, dst).is_ok() {
            made.push(label);
        }
    }
    println!("демо: {} кадров в {}", made.len(), dir.display());
    for m in &made {
        println!("  · {m}");
    }
    let _ = std::fs::copy("docs/hdr-vrr.png", "demo/6-hdr-vrr.png");
    println!("подсказка: --window — живое окно, --doctor — проверка окружения");
}

#[cfg(test)]
mod keys_tests {
    use nosi_news_core::keys::{Command, Keyboard, KeyEvent};
    use nosi_news_core::wm::Wm;
    use nosi_news_core::Camera;

    /// Общий путь клавиатуры: те же команды, что получают `--window` и `--seat`.
    #[test]
    fn quit_command_asks_the_loop_to_exit() {
        let mut wm = Wm::new();
        let mut cam = Camera::default();
        let mut kb = Keyboard::default();
        let mut typed = String::new();
        let mut lock_req = false;
        let mut scene = super::demo_scene();
        let quit = super::apply_keys(
            vec![KeyEvent::Command(Command::Quit)],
            &mut wm,
            &mut scene,
            &mut cam,
            &mut kb,
            &mut typed,
            (0, 0),
            (1280, 720),
            &[],
            &mut lock_req,
        );
        assert!(quit, "Quit обязан завершать цикл");
    }

    #[test]
    fn zoom_and_focus_commands_move_the_state() {
        let mut wm = Wm::new();
        wm.z = vec![1, 2, 3];
        wm.focused = Some(3);
        let mut cam = Camera::default();
        let zoom0 = cam.zoom;
        let mut kb = Keyboard::default();
        let mut typed = String::new();
        let mut lock_req = false;

        let mut scene = super::demo_scene();
        let quit = super::apply_keys(
            vec![
                KeyEvent::Command(Command::ZoomIn),
                KeyEvent::Command(Command::FocusNext),
            ],
            &mut wm,
            &mut scene,
            &mut cam,
            &mut kb,
            &mut typed,
            (10, 10),
            (1280, 720),
            &[],
            &mut lock_req,
        );
        assert!(!quit);
        assert!(cam.zoom > zoom0, "ZoomIn должен приблизить: {} -> {}", zoom0, cam.zoom);
        assert_eq!(wm.focused, Some(1), "FocusNext поднимает нижнее окно");
    }

    #[test]
    fn typed_text_is_collected_but_bounded() {
        let mut wm = Wm::new();
        let mut cam = Camera::default();
        let mut kb = Keyboard::default();
        let mut typed = String::new();
        let evs: Vec<KeyEvent> = (0..200).map(|_| KeyEvent::Text('a')).collect();
        let mut scene = super::demo_scene();
        let mut lock_req = false;
        let _ = super::apply_keys(evs, &mut wm, &mut scene, &mut cam, &mut kb, &mut typed, (0, 0), (1280, 720), &[], &mut lock_req);
        assert_eq!(typed.chars().count(), 64, "ввод ограничен 64 символами");
    }

    /// Лаунчер и блокировка: Super+1..9 → Launch(N), Super+L → LockScreen.
    #[test]
    fn launch_and_lock_bindings_resolve() {
        use nosi_news_core::keys::{Bindings, Key, Mods};
        let b = Bindings::default_set();
        let sup = |shift: bool| Mods { shift, ctrl: false, alt: false, sup: true, caps: false };
        assert_eq!(b.resolve(sup(false), Key::Char(2)), Some(Command::Launch(0)), "Super+1 — первый пункт");
        assert_eq!(b.resolve(sup(false), Key::Char(10)), Some(Command::Launch(8)), "Super+9 — девятый");
        assert_eq!(b.resolve(sup(false), Key::Char(38)), Some(Command::LockScreen), "Super+L");
        assert_eq!(
            b.resolve(Mods { shift: false, ctrl: true, alt: false, sup: true, caps: false }, Key::Left),
            Some(Command::ResizeWindow(-1, 0)),
            "Super+Ctrl+← — resize"
        );
        assert_eq!(b.resolve(sup(false), Key::Char(50)), Some(Command::ToggleMaximize), "Super+M");
        // пунктов меньше, чем клавиш — лишние не ломают Nothing
        assert_eq!(b.resolve(sup(false), Key::Char(2)), Some(Command::Launch(0)));
    }

    /// shell.ron: launch/autostart читаются; у старого конфига без этих полей
    /// поля берутся из serde-default — обратная совместимость.
    #[test]
    fn shell_config_launch_and_autostart() {
        let cfg = nosi_shell::ShellConfig::default_config();
        assert!(!cfg.launch.is_empty(), "дефолтный лаунчер не пуст");
        assert_eq!(cfg.launch[0].1, "xterm", "первый пункт — терминал");
        assert!(cfg.autostart.is_empty(), "автостарт по умолчанию пуст");
    }

    /// Камера переживает рестарт: save → load совпадают; отсутствие файла — None.
    #[test]
    fn camera_state_roundtrip() {
        let dir = std::env::temp_dir().join(format!("nosi_cam_{}", std::process::id()));
        let p = dir.join("state.txt");
        let cam = Camera::new(-120.5, 88.0, 1.75);
        super::camera_state_save(&p, &cam).unwrap();
        let loaded = super::camera_state_load(&p).unwrap();
        assert!((loaded.offset_x - cam.offset_x).abs() < 1e-9);
        assert!((loaded.offset_y - cam.offset_y).abs() < 1e-9);
        assert!((loaded.zoom - cam.zoom).abs() < 1e-6);
        assert!(super::camera_state_load(&dir.join("missing.txt")).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Раньше Ctrl+Shift+Q / Alt+F4 и Super+↑ были забинжены, но ничего не делали.
    #[test]
    fn close_window_really_closes_and_overview_fits_the_world() {
        let mut wm = Wm::new();
        let mut scene = super::demo_scene();
        let ids: Vec<u32> = scene.ids.clone();
        let target = *ids.last().expect("в демо-сцене есть узлы");
        wm.z = ids.clone();
        wm.focused = Some(target);

        let mut cam = Camera::default();
        let mut kb = Keyboard::default();
        let mut typed = String::new();
        let mut lock_req = false;

        let quit = super::apply_keys(
            vec![KeyEvent::Command(Command::CloseWindow)],
            &mut wm,
            &mut scene,
            &mut cam,
            &mut kb,
            &mut typed,
            (0, 0),
            (1280, 720),
            &[],
            &mut lock_req,
        );
        assert!(!quit, "закрытие окна не выходит из приложения");
        assert!(scene.index_of(target).is_none(), "окно {target} осталось в сцене");
        assert!(!wm.z.contains(&target), "окно {target} осталось в z-порядке");

        // обзор: все оставшиеся узлы влезают в кадр
        let _ = super::apply_keys(
            vec![KeyEvent::Command(Command::ShowOverview)],
            &mut wm,
            &mut scene,
            &mut cam,
            &mut kb,
            &mut typed,
            (0, 0),
            (1280, 720),
            &[],
            &mut lock_req,
        );
        let (x0, y0, x1, y1) = cam.visible_world(1280, 720);
        for i in 0..scene.ids.len() {
            let (nx, ny, nw, nh) = nosi_news_core::card_rect(&scene, i);
            assert!(nx >= x0 && nx + nw <= x1, "узел {i} не влез по X после обзора");
            assert!(ny >= y0 && ny + nh <= y1, "узел {i} не влез по Y после обзора");
        }
    }

    /// Super+Shift+стрелки: окно двигается с клавиатуры и остаётся на сетке.
    #[test]
    fn move_window_command_nudges_the_focused_window() {
        let mut wm = Wm::new();
        let mut scene = super::demo_scene();
        let id = scene.ids[0];
        wm.z = scene.ids.clone();
        wm.focused = Some(id);
        let i = scene.index_of(id).unwrap();
        let (x0, y0) = (scene.x[i], scene.y[i]);
        let mut cam = Camera::default();
        let mut kb = Keyboard::default();
        let mut typed = String::new();
        let mut lock_req = false;

        let _ = super::apply_keys(
            vec![KeyEvent::Command(Command::MoveWindow(1, 0))],
            &mut wm,
            &mut scene,
            &mut cam,
            &mut kb,
            &mut typed,
            (0, 0),
            (1280, 720),
            &[],
            &mut lock_req,
        );
        let step = wm.snap_grid.max(1);
        assert_eq!(scene.x[i], x0 + step, "окно не сдвинулось на шаг сетки");
        assert_eq!(scene.y[i], y0, "окно поехало не туда");
        assert_eq!(scene.x[i] % step, x0 % step, "сдвиг обязан сохранять сетку");
    }
}
