//! NeWS desktop для N-OSI: рендер графа сцены (L5) в кадр и в PNG.
//!
//! Сцена N-OSI (`nosi-l5-surface::SceneGraph`) — это SoA-граф узлов
//! (id, x, y, привязка, текст). Здесь он становится картинкой: узлы рисуются
//! «окнами» на рабочем столе показательного окружения. Ветка оконного
//! менеджера/DE растёт из этого же рендера: окна = узлы сцены, события ввода =
//! типизированные Event'ы, сеть — только через капсулы L3/L4.
//!
//! Ничего не «прыгает»: рендер — чистая функция (сцена → RGBA), O(узлов),
//! без скрытого состояния; привязка узла к потоку данных L3 рисуется плашкой.

use nosi_l5_surface::SceneGraph;
use nosi_news_core::{card_rect, Camera, Lod};

/// Цвета интерфейса (тёмная тема N-OSI).
pub mod icon;
pub mod plane;
pub mod portal;
pub mod specimen;
pub mod typeface;

pub const BG: [u8; 3] = [0x11, 0x13, 0x14];
pub const CARD: [u8; 3] = [0x1a, 0x1f, 0x22];
pub const LINE: [u8; 3] = [0x26, 0x30, 0x33];
pub const FG: [u8; 3] = [0xeb, 0xd3, 0xa2];
pub const MUT: [u8; 3] = [0xa1, 0xa3, 0x9a];
pub const ACC: [u8; 3] = [0xbb, 0x71, 0x25];
pub const WARN: [u8; 3] = [0xff, 0xef, 0xae];
/// Палитра по Сандзо Ваде (1933): чёрный #111314, слоновая кость, сиена, мята,
/// ржавчина — соотношение 60/30/10, один акцент на экран.
pub const RUST: [u8; 3] = [0xd9, 0x66, 0x29];
pub const AMBER: [u8; 3] = [0xbb, 0x71, 0x25];
pub const MINT: [u8; 3] = [0xb5, 0xde, 0xcc];
pub const TEXT: [u8; 3] = [0xeb, 0xd3, 0xa2];
pub const PANEL: [u8; 3] = [0x1a, 0x1f, 0x22];
pub const PANEL_DARK: [u8; 3] = [0x0d, 0x0f, 0x10];
pub const BORDER: [u8; 3] = [0x34, 0x45, 0x4c];

/// Кадр RGBA (width × height, построчно).
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// Вписать кадр `src` в прямоугольник `dst` (nearest-neighbor) — для
/// мультимониторного вывода: каждый экран рендерится отдельно, потом склеивается.
pub fn blit_scaled(dst: &mut Frame, src: &Frame, dx: i32, dy: i32, dw: i32, dh: i32) {
    if dw <= 0 || dh <= 0 || src.w == 0 || src.h == 0 {
        return;
    }
    for y in 0..dh {
        let sy = (y as u64 * src.h as u64 / dh as u64) as u32;
        for x in 0..dw {
            let sx = (x as u64 * src.w as u64 / dw as u64) as u32;
            let si = ((sy * src.w + sx) * 4) as usize;
            let px = dx + x;
            let py = dy + y;
            if px < 0 || py < 0 || px >= dst.w as i32 || py >= dst.h as i32 {
                continue;
            }
            let di = ((py as u32 * dst.w + px as u32) * 4) as usize;
            dst.rgba[di..di + 4].copy_from_slice(&src.rgba[si..si + 4]);
        }
    }
}

/// Сохранить произвольный RGBA-буфер в PNG (пиксели чужого окна из портала).
pub fn save_rgba_png(path: &std::path::Path, w: u32, h: u32, rgba: &[u8]) -> std::io::Result<()> {
    let file = std::fs::File::create(path)?;
    let wtr = std::io::BufWriter::new(file);
    let mut enc = png::Encoder::new(wtr, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    writer.write_image_data(rgba)?;
    Ok(())
}

impl Frame {
    pub fn new(w: u32, h: u32) -> Self {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            rgba.extend_from_slice(&[BG[0], BG[1], BG[2], 0xff]);
        }
        Self { w, h, rgba }
    }

    fn put(&mut self, x: i32, y: i32, c: [u8; 3]) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        self.rgba[i] = c[0];
        self.rgba[i + 1] = c[1];
        self.rgba[i + 2] = c[2];
    }

    /// Заливка прямоугольника (публично: нужно приложениям и порталам).
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: [u8; 3]) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.put(xx, yy, c);
            }
        }
    }

    /// Курсор-перекрестие (для seat/окна: понятно, где указатель).
    pub fn cursor(&mut self, x: i32, y: i32) {
        self.rect(x - 6, y, 13, 1, [0xff, 0xff, 0xff]);
        self.rect(x, y - 6, 1, 13, [0xff, 0xff, 0xff]);
        self.rect(x - 1, y - 1, 3, 3, ACC);
    }

    /// Прямоугольник с рамкой (окно/карточка).
    fn card(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.rect(x, y, w, h, CARD);
        self.rect(x, y, w, 1, LINE);
        self.rect(x, y + h - 1, w, 1, LINE);
        self.rect(x, y, 1, h, LINE);
        self.rect(x + w - 1, y, 1, h, LINE);
    }

    /// Текст 5×7 с межбуквенным интервалом 1.
    pub fn text(&mut self, x: i32, y: i32, s: &str, c: [u8; 3]) {
        let mut cx = x;
        for ch in s.chars() {
            let g = glyph(ch);
            for (row, bits) in g.iter().enumerate() {
                for col in 0..5 {
                    if bits & (0x10 >> col) != 0 {
                        self.put(cx + col as i32, y + row as i32, c);
                    }
                }
            }
            cx += 6;
        }
    }

    /// Запись PNG (RGB→RGBA уже в буфере).
    /// Кадр в память (PNG) — для шаринга окна по сети, без временных файлов.
    pub fn to_png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, self.w, self.h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            if let Ok(mut w) = enc.write_header() {
                let _ = w.write_image_data(&self.rgba);
            }
        }
        out
    }

    pub fn save_png(&self, path: &std::path::Path) -> std::io::Result<()> {
        // демо-режимы пишут в docs/ из любого каталога — создаём папку сами
        if let Some(dir) = path.parent() {
            if !dir.as_os_str().is_empty() {
                std::fs::create_dir_all(dir)?;
            }
        }
        let file = std::fs::File::create(path)?;
        let w = std::io::BufWriter::new(file);
        let mut enc = png::Encoder::new(w, self.w, self.h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc
            .write_header()
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        writer
            .write_image_data(&self.rgba)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        Ok(())
    }
}

/// Верхняя панель «рабочего стола»: заголовок, пиры, канал, статус; строка узла.
pub fn draw_desktop_chrome(f: &mut Frame, hud: &Hud) {
    use crate::typeface::{self, TextStyle};
    let w = f.w as i32;

    // верхняя панель: чёрная плита с ржавой линией
    f.rect(0, 0, w, 40, [5, 6, 8]);
    f.rect(0, 37, w, 1, RUST);
    f.rect(0, 39, w, 1, LINE);

    // иконка продукта
    crate::icon::draw(f, 10, 8, 22);

    // бренд
    let brand = TextStyle::display(16.0, TEXT).tracking(1.2);
    typeface::draw(f, 42, 7, "N-OSI // NEWS", &brand);
    let bw = typeface::measure("N-OSI // NEWS", &brand) as i32;
    f.rect(42 + bw + 12, 11, 1, 16, LINE);

    // узел
    typeface::draw(
        f,
        42 + bw + 22,
        14,
        hud.node,
        &TextStyle::mono(9.0, MUT).tracking(0.4),
    );

    // правый блок статуса
    let right = format!("{} КАНАЛ {}  {}", hud.peers, hud.channel, hud.status);
    let rs = TextStyle::mono(10.0, MUT).tracking(0.3);
    let rw = typeface::measure(&right, &rs) as i32;
    let x = (w - rw - 16).max(10);
    f.rect(x - 10, 17, 4, 4, MINT);
    typeface::draw(f, x, 13, &right, &rs);
}

/// Скан-линии CRT: каждая третья строка чуть темнее.
pub fn scanlines(f: &mut Frame) {
    for y in (0..f.h as usize).step_by(3) {
        let row = y * f.w as usize * 4;
        for x in 0..f.w as usize {
            let i = row + x * 4;
            for c in 0..3 {
                f.rgba[i + c] = (f.rgba[i + c] as f32 * 0.88) as u8;
            }
        }
    }
}

/// Виньетка: края кадра темнее центра (объём «трубки»).
pub fn vignette(f: &mut Frame) {
    let (w, h) = (f.w as f32, f.h as f32);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let maxd = (cx * cx + cy * cy).sqrt();
    for y in 0..f.h as usize {
        for x in 0..f.w as usize {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let d = (dx * dx + dy * dy).sqrt() / maxd;
            let k = 1.0 - 0.35 * (d * d);
            let i = (y * f.w as usize + x) * 4;
            for c in 0..3 {
                f.rgba[i + c] = (f.rgba[i + c] as f32 * k) as u8;
            }
        }
    }
}

/// Данные верхней панели (Screen Space, HUD не скроллится).
pub struct Hud<'a> {
    pub title: &'a str,
    pub node: &'a str,
    pub peers: usize,
    pub channel: &'a str,
    pub status: &'a str,
}

/// Порядок по умолчанию: как в сцене (для клиента без WM).
pub fn default_order(scene: &SceneGraph) -> Vec<usize> {
    (0..scene.ids.len()).collect()
}

/// Отрисовка сцены через камеру с семантическим LOD и отсечением.
/// Возвращает (отрисовано, всего узлов).
pub fn render_scene(f: &mut Frame, scene: &SceneGraph, cam: &Camera) -> (usize, usize) {
    let order = default_order(scene);
    render_scene_ordered(f, scene, cam, &order, None)
}

/// Отрисовка с учётом z-порядка WM и фокуса (акцентная рамка у активного окна).
pub fn render_scene_ordered(
    f: &mut Frame,
    scene: &SceneGraph,
    cam: &Camera,
    order: &[usize],
    focused: Option<u32>,
) -> (usize, usize) {
    // видимые — из отсечения; порядок — по WM (нижние раньше), остальные как в сцене
    let vis = nosi_news_core::visible_nodes(scene, cam, f.w, f.h);
    let mut draw_list: Vec<usize> = order.iter().copied().filter(|i| vis.contains(i)).collect();
    for i in &vis {
        if !draw_list.contains(i) {
            draw_list.push(*i);
        }
    }
    let lod = cam.lod();
    let mut drawn = 0;
    for &i in &draw_list {
        let (wx, wy, ww, _wh) = card_rect(scene, i);
        let (sx, sy) = cam.world_to_screen(wx, wy);
        let sw = ((ww as f64) * cam.zoom).round().max(8.0) as i32;
        let sh = ((22.0 * cam.zoom).round() as i32).max(6);
        let dot = if scene.binding[i] != nosi_l5_surface::BIND_NONE {
            ACC
        } else {
            MUT
        };
        let is_focused = focused == Some(scene.ids[i]);
        match lod {
            Lod::Full => {
                use crate::typeface::{self, TextStyle};
                let sh2 = ((34.0 * cam.zoom).round() as i32).max(14);
                let title_h = ((13.0 * cam.zoom).round() as i32).max(9);
                // текст масштабируется вместе с камерой, плита — по ширине текста
                let fs = (11.0 * cam.zoom as f32).clamp(8.0, 26.0);
                let full_probe: String = scene.texts[i].to_uppercase();
                let (head_p, rest_p) = match full_probe.split_once(' ') {
                    Some((h, r)) => (h.to_string(), r.to_string()),
                    None => (full_probe.clone(), String::new()),
                };
                let need = {
                    let hw = typeface::measure(
                        &head_p,
                        &TextStyle::mono(fs * 0.9, TEXT)
                            .weight(crate::typeface::Weight::Bold)
                            .tracking(0.6),
                    );
                    let rw = typeface::measure(&rest_p, &TextStyle::mono(fs, MINT));
                    (hw.max(rw).ceil() as i32) + 30
                };
                let sw = sw.max(need).max((132.0 * cam.zoom).round() as i32);
                // плита
                f.rect(sx, sy, sw, sh2, PANEL);
                f.rect(sx, sy, sw, title_h, PANEL_DARK);
                f.rect(sx, sy + title_h, sw, 1, BORDER);
                f.rect(sx, sy + title_h + 1, sw, 1, [30, 38, 47]);
                f.rect(sx, sy, sw, 1, BORDER);
                f.rect(sx, sy + sh2 - 1, sw, 1, BORDER);
                f.rect(sx, sy, 1, sh2, BORDER);
                f.rect(sx + sw - 1, sy, 1, sh2, BORDER);
                // статусная полоса
                f.rect(sx + 1, sy + 1, 2, sh2 - 2, dot);
                // засечки
                let ticks: [(i32, i32, i32, i32); 4] = [
                    (sx, sy, 1, 1),
                    (sx + sw - 1, sy, -1, 1),
                    (sx, sy + sh2 - 1, 1, -1),
                    (sx + sw - 1, sy + sh2 - 1, -1, -1),
                ];
                for (tx, ty, ddx, ddy) in ticks {
                    let c = if is_focused { AMBER } else { BORDER };
                    f.rect(tx, ty, (7 * ddx.abs()).min(sw), 1, c);
                    f.rect(tx, ty, 1, (7 * ddy.abs()).min(sh2), c);
                }
                // заголовок + значение
                let full: String = scene.texts[i].to_uppercase();
                let (head, rest) = match full.split_once(' ') {
                    Some((h, r)) => (h.to_string(), r.to_string()),
                    None => (full.clone(), String::new()),
                };
                if sw >= 46 && title_h >= 10 {
                    typeface::draw(
                        f,
                        sx + 9,
                        sy + (title_h - 8).max(1) / 2 + 1,
                        &head,
                        &TextStyle::mono(fs * 0.9, TEXT)
                            .weight(crate::typeface::Weight::Bold)
                            .tracking(0.6),
                    );
                }
                if sh2 >= 26 && !rest.is_empty() && sw >= 60 {
                    typeface::draw(
                        f,
                        sx + 9,
                        sy + title_h + 4,
                        &rest,
                        &TextStyle::mono(fs, MINT),
                    );
                }
            }
            Lod::Compact => {
                f.rect(sx, sy, sw, sh, PANEL);
                f.rect(sx, sy, sw, 1, LINE);
                f.rect(sx, sy + sh - 1, sw, 1, LINE);
                f.rect(sx + 3, sy + 2, 2, (sh - 4).max(1), dot);
                let short: String = scene.texts[i].chars().take(14).collect();
                if sh >= 13 && sw >= 30 {
                    crate::typeface::draw(
                        f,
                        sx + 9,
                        sy + 2,
                        &short,
                        &crate::typeface::TextStyle::mono(9.0, MUT),
                    );
                }
            }
            Lod::Badge => {
                let side = sh.max(4);
                let color = if scene.binding[i] != nosi_l5_surface::BIND_NONE {
                    ACC
                } else {
                    LINE
                };
                f.rect(sx, sy, sw.max(side), side, color);
            }
        }
        // фокусное кольцо — только в полноценном LOD (иначе каша на обзоре)
        if is_focused && lod == Lod::Full {
            let sh2 = ((34.0 * cam.zoom).round() as i32).max(14);
            f.rect(sx - 2, sy - 2, sw + 4, 1, AMBER);
            f.rect(sx - 2, sy + sh2 + 1, sw + 4, 1, AMBER);
            f.rect(sx - 2, sy - 2, 1, sh2 + 4, AMBER);
            f.rect(sx + sw + 1, sy - 2, 1, sh2 + 4, AMBER);
        }
        drawn += 1;
    }
    (drawn, scene.ids.len())
}

/// Нижний статус-бар: тонкая строка телеметрии с ржавой линией.
pub fn draw_status_bar(f: &mut Frame, text: &str) {
    use crate::typeface::{self, TextStyle};
    let h = 22;
    let y = f.h as i32 - h;
    f.rect(0, y, f.w as i32, h, [5, 6, 8]);
    f.rect(0, y, f.w as i32, 1, RUST);
    typeface::draw(f, 14, y + 5, text, &TextStyle::mono(9.0, MUT).tracking(0.5));
}

/// Миникарта холста (Screen Space): все узлы мира + прямоугольник вьюпорта.
pub fn draw_minimap(f: &mut Frame, scene: &SceneGraph, cam: &Camera) {
    const MW: i32 = 140;
    const MH: i32 = 90;
    let x0 = (f.w as i32 - MW - 8).max(0);
    // 30px снизу — место под статус-бар, иначе карта уезжает под него
    let y0 = (f.h as i32 - MH - 34).max(0);
    f.card(x0, y0, MW, MH);
    let mut minx = i64::MAX;
    let mut miny = i64::MAX;
    let mut maxx = i64::MIN;
    let mut maxy = i64::MIN;
    for i in 0..scene.ids.len() {
        let (x, y, w, h) = card_rect(scene, i);
        minx = minx.min(x);
        miny = miny.min(y);
        maxx = maxx.max(x + w);
        maxy = maxy.max(y + h);
    }
    if minx == i64::MAX {
        return;
    }
    let pad = 6;
    let spanx = (maxx - minx).max(1) as f64;
    let spany = (maxy - miny).max(1) as f64;
    let sc = ((MW - pad * 2) as f64 / spanx).min((MH - pad * 2) as f64 / spany);
    let to_map = |x: i64, y: i64| -> (i32, i32) {
        (
            x0 + pad + ((x - minx) as f64 * sc) as i32,
            y0 + pad + ((y - miny) as f64 * sc) as i32,
        )
    };
    for i in 0..scene.ids.len() {
        let (x, y, _, _) = card_rect(scene, i);
        let (mx, my) = to_map(x, y);
        f.rect(mx, my, 2, 2, MUT);
    }
    let (vx0, vy0, vx1, vy1) = cam.visible_world(f.w, f.h);
    let (ax, ay) = to_map(vx0, vy0);
    let (bx, by) = to_map(vx1, vy1);
    let vw = (bx - ax).max(2);
    let vh = (by - ay).max(2);
    for xx in ax..ax + vw {
        f.put(xx, ay, ACC);
        f.put(xx, ay + vh, ACC);
    }
    for yy in ay..ay + vh {
        f.put(ax, yy, ACC);
        f.put(ax + vw, yy, ACC);
    }
}

/// Быстрая проверка: PNG-буфер начинается с сигнатуры PNG.
pub fn assert_png(path: &std::path::Path) {
    let b = std::fs::read(path).expect("png прочитан");
    assert_eq!(&b[..8], b"\x89PNG\r\n\x1a\n", "не PNG");
}

fn glyph(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        ' ' => [0, 0, 0, 0, 0, 0, 0],
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '.' => [0, 0, 0, 0, 0, 0x0C, 0x0C],
        ',' => [0, 0, 0, 0, 0x0C, 0x04, 0x08],
        ':' => [0, 0x0C, 0x0C, 0, 0x0C, 0x0C, 0],
        '-' => [0, 0, 0, 0x1F, 0, 0, 0],
        '_' => [0, 0, 0, 0, 0, 0, 0x1F],
        '/' => [0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10],
        '%' => [0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0, 0x04],
        '#' => [0x0A, 0x0A, 0x1F, 0x0A, 0x1F, 0x0A, 0x0A],
        _ => [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F], // рамка для неизвестных
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mnemonic() -> SceneGraph {
        let mut scene = SceneGraph::new();
        scene.add(1, 12, 46, "PUMP 1  START");
        scene.add(2, 12, 80, "PRESSURE 4.2 BAR");
        scene.add(3, 12, 114, "TEMP 61 C");
        scene.add(4, 200, 46, "NODE 3 ONLINE");
        scene
    }

    #[test]
    fn renders_scene_to_png_with_camera() {
        let scene = mnemonic();
        let cam = Camera::new(0.0, 0.0, 1.0);
        let mut f = Frame::new(460, 190);
        let hud = Hud {
            title: "NOSI NEWS DESKTOP",
            node: "NODE 3475F98BD59FCFC",
            peers: 3,
            channel: "ETH",
            status: "CAPABILITIES OK",
        };
        draw_desktop_chrome(&mut f, &hud);
        let (drawn, total) = render_scene(&mut f, &scene, &cam);
        assert_eq!((drawn, total), (4, 4));
        let i = ((60 * 460 + 12) * 4) as usize;
        assert_ne!(&f.rgba[i..i + 3], &BG);
        let path = std::env::temp_dir().join("nosi_news_test.png");
        f.save_png(&path).unwrap();
        assert_png(&path);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn lod_badges_below_threshold_and_culling_report() {
        let mut scene = SceneGraph::new();
        for i in 0..50u32 {
            scene.add(i, (i as i64) * 30, 0, "NODE STATUS OK");
        }
        let cam_far = Camera::new(100000.0, 100000.0, 0.05);
        let mut f = Frame::new(320, 200);
        let (drawn, total) = render_scene(&mut f, &scene, &cam_far);
        assert_eq!(total, 50);
        assert!(drawn < total, "далёкая сцена должна отсекаться");
        let cam_on = Camera::new(0.0, -10.0, 0.1);
        let (drawn2, _) = render_scene(&mut f, &scene, &cam_on);
        assert!(drawn2 > 0);
    }

    #[test]
    fn minimap_draws_frame() {
        let mut scene = SceneGraph::new();
        scene.add(1, 0, 0, "A");
        scene.add(2, 900, 500, "B");
        let cam = Camera::new(0.0, 0.0, 0.5);
        let mut f = Frame::new(300, 200);
        draw_minimap(&mut f, &scene, &cam);
        let i = (((200 - 90 - 8) as u32 * 300 + (300 - 140 - 8) as u32) * 4) as usize;
        assert_eq!(&f.rgba[i..i + 3], &LINE);
    }

    #[test]
    fn glyphs_are_5x7_and_unknown_draws_frame() {
        assert_eq!(glyph('A').len(), 7);
        assert!(glyph('A').iter().all(|&r| r & 0xE0 == 0));
        assert_eq!(glyph('\u{1F600}'), [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F]);
    }
}
