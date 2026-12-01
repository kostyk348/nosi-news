//! Демо NeWS-десктопа N-OSI: бесконечный холст, камера, LOD, PNG-экспорт.
//!
//!   cargo run -p nosi-news -- --out news-desktop.png
//!   cargo run -p nosi-news -- --out news-overview.png --zoom 0.12 --pan 0 -80
//!
//! Сцена — то, что узел N-OSI отдаёт L5-дельтами; камера, отсечение и LOD —
//! локальная работа клиента (сеть не участвует в навигации).

use nosi_l5_surface::SceneGraph;
use nosi_news_core::Camera;
use nosi_news_render::{assert_png, draw_desktop_chrome, draw_minimap, render_scene, Frame, Hud};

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

fn main() {
    let mut out = std::path::PathBuf::from("news-desktop.png");
    let mut zoom = 1.0f64;
    let mut pan = (0.0f64, 0.0f64);
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = it.next().expect("--out путь").into(),
            "--zoom" => zoom = it.next().expect("--zoom число").parse().expect("zoom"),
            "--pan" => {
                pan.0 = it.next().expect("--pan x").parse().expect("pan x");
                pan.1 = it.next().expect("--pan y").parse().expect("pan y");
            }
            other => {
                eprintln!("неизвестный аргумент {other}");
                std::process::exit(2);
            }
        }
    }

    let scene = demo_scene();
    let cam = Camera::new(pan.0, pan.1, zoom);
    let mut f = Frame::new(640, 400);
    let hud = Hud {
        title: "NOSI NEWS DESKTOP",
        node: "NODE 3475F98BD59FCFC",
        peers: 3,
        channel: "ETH",
        status: "CAPABILITIES OK",
    };
    draw_desktop_chrome(&mut f, &hud);
    let (drawn, total) = render_scene(&mut f, &scene, &cam);
    draw_minimap(&mut f, &scene, &cam);
    f.save_png(&out).expect("PNG записан");
    assert_png(&out);

    println!(
        "кадр {}x{} @ zoom {:.2}: видно {drawn} из {total} узлов → {}",
        f.w,
        f.h,
        cam.zoom,
        out.display()
    );
}
