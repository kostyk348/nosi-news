//! Кадр «живой сессии» без дисплея: подсветка наведения, подсказки клавиш,
//! стрелка-указатель. Нужен, чтобы проверять вид глазами и в ревью, не занимая
//! чужой экран: `cargo run -p nosi-news-render --example live_frame -- /tmp/f.png`

use nosi_news_core::wm::Wm;
use nosi_news_core::{card_rect, Camera};
use nosi_l5_surface::SceneGraph;
use nosi_news_render::{
    draw_drag_feedback, draw_hints, draw_hover, draw_minimap, minimap_geometry,
    draw_status_bar, render_scene_ordered, Frame, BG,
};

fn main() {
    let out: std::path::PathBuf = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "live-frame.png".into())
        .into();

    let mut scene = SceneGraph::new();
    scene.add(7, 40, 60, "ТЕРМИНАЛ X11");
    scene.add(2, 40, 320, "ДАВЛЕНИЕ 4.6 БАР");
    scene.add(6, 420, 60, "УЗЕЛ 3 ONLINE");
    let mut cam = Camera::default();

    // Второй аргумент `minimap` — проверить навигацию кликом по карте:
    // камера должна переехать на точку мира, по которой кликнули.
    if std::env::args().nth(2).as_deref() == Some("minimap") {
        let g = minimap_geometry(&scene, &cam, 720, 480).expect("миникарта видна");
        let (mx, my) = g.to_map(420, 60); // узел «УЗЕЛ 3 ONLINE»
        let (wx, wy) = g.from_map(mx, my);
        cam.center_on(wx, wy, 720, 480);
        println!("клик по миникарте ({mx},{my}) → мир ({wx},{wy}), зум {:.2}", cam.zoom);
    }

    let mut wm = Wm::new();
    wm.focused = Some(7);

    let mut f = Frame::new(720, 480);
    f.rect(0, 0, 720, 480, BG);
    let order = wm.render_order(&scene);
    render_scene_ordered(&mut f, &scene, &cam, &order, wm.focused);
    draw_minimap(&mut f, &scene, &cam);

    // Тащим первое окно: должно быть видно тень и штриховой предпросмотр привязки.
    wm.pointer_down(&scene, &cam, 60, 70);
    let _ = wm.pointer_move(&mut scene, &mut cam, 96, 88, 100);
    if let Some(id) = wm.dragged() {
        draw_drag_feedback(&mut f, &scene, &cam, id, wm.snap_grid);
    }

    // Указатель стоит на втором окне: оно и подсвечивается.
    let (wx, wy, ww, _) = card_rect(&scene, 1);
    let (cx, cy) = cam.world_to_screen(wx + ww / 2, wy + 10);
    if let Some(target) = wm.target_under(&scene, &cam, cx, cy) {
        draw_hover(&mut f, &scene, &cam, target);
    }
    draw_status_bar(&mut f, "SEAT:DRM   ·   ZOOM 1.00   ·   УЗЛОВ 3   ·   ФОКУС #0007");
    f.pointer(cx, cy);
    draw_hints(&mut f, "SUPER+TAB  CTRL+-  SUPER+ARROWS");

    f.save_png(&out).expect("png");
    let lit = f.rgba.as_chunks::<4>().0.iter().filter(|p| p[0] > 60).count();
    println!("{}: 720×480, ярких пикселей {}, указатель в ({cx},{cy})", out.display(), lit);
}
