//! Демо рабочего стола NeWS поверх N-OSI.
//!
//! Собирает сцену (как её отдал бы узел через L5-дельты), применяет дельту
//! «давление выросло» и рендерит кадр в PNG:
//!
//!   cargo run -p nosi-news -- --out news-desktop.png
//!
//! Ветка DE/оконного менеджера: окна — узлы сцены, события ввода — Event,
//! сеть — только капсулы L3/L4 через N-OSI (nosi-daemon).

use nosi_l5_surface::SceneGraph;
use nosi_news::{assert_png, draw_desktop_chrome, render_scene, Frame};

fn main() {
    let mut out = std::path::PathBuf::from("news-desktop.png");
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = it.next().expect("--out путь").into(),
            other => {
                eprintln!("неизвестный аргумент {other}");
                std::process::exit(2);
            }
        }
    }

    // Сцена как её увидит клиент: три «окна» узлов + панель состояния.
    let mut scene = SceneGraph::new();
    scene.add(1, 14, 8, "PUMP 1  RUNNING");
    scene.add(2, 14, 40, "PRESSURE 4.2 BAR");
    scene.add(3, 14, 72, "TEMP 61 C");
    scene.add(4, 230, 8, "NODE 3 ONLINE");
    scene.add(5, 230, 40, "CREDITS 8000000");
    scene.add(6, 230, 72, "LOSS 0%");

    // Дельта от сервера: только цифры давления — остальные «окна» не трогаются.
    let _ = scene.set_text(2, "PRESSURE 4.6 BAR");

    let mut f = Frame::new(460, 150);
    draw_desktop_chrome(&mut f, "NOSI NEWS DESKTOP", "3 NODES  CAPABILITIES OK");
    let n = render_scene(&mut f, &scene);
    f.save_png(&out).expect("PNG записан");
    assert_png(&out);

    println!("кадр: {} ({} узлов сцены) → {}", f.w, n, out.display());
}
