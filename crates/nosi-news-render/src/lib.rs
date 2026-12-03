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
pub const LINE: [u8; 3] = [0x60, 0x6e, 0x73];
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
pub const BORDER: [u8; 3] = [0x6b, 0x7c, 0x82];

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

    /// Указатель-стрелка с горячей точкой в (x, y) — то, чем работают каждый
    /// день. Перекрестие оставлено для демо-кадров, где нужен ровный прицел.
    ///
    /// Форма 7×11: контур белый, заливка тёмная, чтобы стрелка читалась и на
    /// светлом окне, и на тёмном фоне. Горячая точка — самый кончик.
    pub fn pointer(&mut self, x: i32, y: i32) {
        // строки: 0 — кончик, дальше расширяется влево-вниз
        const SHAPE: [&str; 11] = [
            "X......",
            "XX.....",
            "XWX....",
            "XWWX...",
            "XWWWX..",
            "XWWWWX.",
            "XWWWWWX",
            "XWWWXXX",
            "XWXWX..",
            "XX.XWX.",
            "X...XWX",
        ];
        for (dy, row) in SHAPE.iter().enumerate() {
            for (dx, ch) in row.chars().enumerate() {
                let color = match ch {
                    'X' => [0x0b, 0x0c, 0x0e],
                    'W' => [0xf2, 0xf4, 0xf6],
                    _ => continue,
                };
                self.put(x + dx as i32, y + dy as i32, color);
            }
        }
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
///
/// Три правила, которые чинят прежние баги:
/// 1. В границы входит **и вьюпорт**: иначе при отдалении его рамка уезжала
///    за пределы карты и рисовалась поверх интерфейса.
/// 2. Масштаб квантуется (шаг 1.25×) — карта не дёргается, когда узел сдвинулся
///    на единицу.
/// 3. Всё рисуется только внутри карточки: `put`/`rect` клипаются её рамкой.
pub fn draw_minimap(f: &mut Frame, scene: &SceneGraph, cam: &Camera) {
    let Some(geometry) = minimap_geometry(scene, cam, f.w, f.h) else {
        return;
    };
    let g = geometry;
    f.card(g.x0, g.y0, g.w, g.h);
    let clip = (g.x0 + 1, g.y0 + 1, g.w - 2, g.h - 2);

    let put = |f: &mut Frame, x: i32, y: i32, c: [u8; 3]| {
        if x >= clip.0 && y >= clip.1 && x < clip.0 + clip.2 && y < clip.1 + clip.3 {
            f.put(x, y, c);
        }
    };

    for i in 0..scene.ids.len() {
        let (x, y, _, _) = card_rect(scene, i);
        let (mx, my) = g.to_map(x, y);
        for dy in 0..2 {
            for dx in 0..2 {
                put(f, mx + dx, my + dy, MUT);
            }
        }
    }

    let (vx0, vy0, vx1, vy1) = cam.visible_world(f.w, f.h);
    let (ax, ay) = g.to_map(vx0, vy0);
    let (bx, by) = g.to_map(vx1, vy1);
    let vw = (bx - ax).max(2);
    let vh = (by - ay).max(2);
    for xx in ax..ax + vw {
        put(f, xx, ay, ACC);
        put(f, xx, ay + vh, ACC);
    }
    for yy in ay..ay + vh {
        put(f, ax, yy, ACC);
        put(f, ax + vw, yy, ACC);
    }
}

/// Геометрия миникарты, вынесенная из рисования — её проверяют тесты.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MinimapGeometry {
    pub x0: i32,
    pub y0: i32,
    pub w: i32,
    pub h: i32,
    /// Мировые координаты левого верхнего угла содержимого.
    pub world_x: i64,
    pub world_y: i64,
    /// Пикселей карты на единицу мира (квантованная).
    pub scale: f64,
}

impl MinimapGeometry {
    /// Попадает ли экранная точка в карточку миникарты.
    pub fn contains(&self, sx: i32, sy: i32) -> bool {
        sx >= self.x0 && sy >= self.y0 && sx < self.x0 + self.w && sy < self.y0 + self.h
    }

    /// Обратное преобразование: точка карты → мир. Нужно, чтобы клик по
    /// миникарте переносил камеру, а не считался кликом по сцене.
    pub fn from_map(&self, mx: i32, my: i32) -> (i64, i64) {
        let wx = (mx - self.x0) as f64 / self.scale;
        let wy = (my - self.y0) as f64 / self.scale;
        (self.world_x + wx.round() as i64, self.world_y + wy.round() as i64)
    }

    pub fn to_map(&self, x: i64, y: i64) -> (i32, i32) {
        (
            self.x0 + ((x - self.world_x) as f64 * self.scale).round() as i32,
            self.y0 + ((y - self.world_y) as f64 * self.scale).round() as i32,
        )
    }
}

/// Шаг квантования масштаба: 1.25× стабильно и не так грубо, как степени двойки.
const MINIMAP_STEP: f64 = 1.25;

pub fn minimap_geometry(
    scene: &SceneGraph,
    cam: &Camera,
    frame_w: u32,
    frame_h: u32,
) -> Option<MinimapGeometry> {
    const MW: i32 = 140;
    const MH: i32 = 90;
    const PAD: i32 = 6;
    let x0 = (frame_w as i32 - MW - 8).max(0);
    // 30 px снизу — место под статус-бар, иначе карта уезжает под него
    let y0 = (frame_h as i32 - MH - 34).max(0);
    if scene.ids.is_empty() {
        return None;
    }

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
    // Вьюпорт — часть мира, которую видно прямо сейчас: он обязан влезть в карту.
    let (vx0, vy0, vx1, vy1) = cam.visible_world(frame_w, frame_h);
    minx = minx.min(vx0);
    miny = miny.min(vy0);
    maxx = maxx.max(vx1);
    maxy = maxy.max(vy1);

    let inner_w = (MW - PAD * 2).max(1) as f64;
    let inner_h = (MH - PAD * 2).max(1) as f64;
    let span_x = ((maxx - minx) as f64).max(1.0);
    let span_y = ((maxy - miny) as f64).max(1.0);
    let raw = (inner_w / span_x).min(inner_h / span_y);

    // Квантование ВНИЗ по степеням 1.25: масштаб не дрожит от мелких сдвигов
    // и содержимое гарантированно остаётся внутри карточки.
    let steps = (raw.max(1e-9).ln() / MINIMAP_STEP.ln()).floor();
    let scale = MINIMAP_STEP.powf(steps);

    // Центрируем содержимое в карточке вместо прижатия к левому верхнему углу.
    let used_w = span_x * scale;
    let used_h = span_y * scale;
    let off_x = (MW as f64 - used_w) / 2.0;
    let off_y = (MH as f64 - used_h) / 2.0;

    Some(MinimapGeometry {
        x0,
        y0,
        w: MW,
        h: MH,
        // сдвиг центра учитываем через мировую точку начала: рисуем от x0+off_x
        world_x: minx - (off_x / scale).round() as i64,
        world_y: miny - (off_y / scale).round() as i64,
        scale,
    })
}

/// Привязка к сетке — одна реализация в core (её же использует WM при отпускании).
pub use nosi_news_core::snap_to_grid;

/// Обратная связь при перетаскивании: мягкая тень снаружи окна и сетка
/// привязки. Предпросмотр «куда встанет» при шаге сетки 8 px бесполезен —
/// окно почти всегда уже рядом с узлом, поэтому показываем саму сетку.
pub fn draw_drag_feedback(f: &mut Frame, scene: &SceneGraph, cam: &Camera, id: u32, grid: i64) {
    let Some(idx) = scene.index_of(id) else {
        return;
    };
    let (wx, wy, ww, wh) = card_rect(scene, idx);
    let (sx, sy) = cam.world_to_screen(wx, wy);
    let sw = ((ww as f64) * cam.zoom).round().max(1.0) as i32;
    let sh = ((wh as f64) * cam.zoom).round().max(1.0) as i32;

    if grid > 1 {
        draw_grid(f, cam, grid);
    }
    // тень рисуем только ВНЕ окна: иначе она затемняет само содержимое
    shadow_outside(f, sx + 3, sy + 5, sw, sh, 70, (sx, sy, sw, sh));
    shadow_outside(f, sx + 7, sy + 9, sw, sh, 35, (sx, sy, sw, sh));
}

/// Сетка привязки: точки каждые `step` мировых пикселей, только в видимой части.
fn draw_grid(f: &mut Frame, cam: &Camera, step: i64) {
    let (x0, y0, x1, y1) = cam.visible_world(f.w, f.h);
    let color = [0x2a, 0x31, 0x34];
    let mut wy = (y0 / step) * step;
    while wy <= y1 {
        let mut wx = (x0 / step) * step;
        while wx <= x1 {
            let (px, py) = cam.world_to_screen(wx, wy);
            f.put(px, py, color);
            wx += step;
        }
        wy += step;
    }
}

/// Полупрозрачная тень, не задевающая прямоугольник окна.
fn shadow_outside(f: &mut Frame, x: i32, y: i32, w: i32, h: i32, alpha: u8, skip: (i32, i32, i32, i32)) {
    let a = alpha as f64 / 255.0;
    let (skx, sky, skw, skh) = skip;
    for yy in y..y + h {
        for xx in x..x + w {
            if xx < 0 || yy < 0 || xx >= f.w as i32 || yy >= f.h as i32 {
                continue;
            }
            let inside = xx >= skx && xx < skx + skw && yy >= sky && yy < sky + skh;
            if inside {
                continue;
            }
            let i = ((yy as u32 * f.w + xx as u32) * 4) as usize;
            for c in 0..3 {
                let dst = f.rgba[i + c] as f64;
                f.rgba[i + c] = (dst * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Подсветка наведения: тонкая рамка вокруг узла под курсором. Нужна, чтобы
/// было видно, на что сработает клик, — без неё интерфейс «слепой».
pub fn draw_hover(f: &mut Frame, scene: &SceneGraph, cam: &Camera, id: u32) {
    let Some(idx) = scene.index_of(id) else {
        return;
    };
    let (wx, wy, ww, wh) = card_rect(scene, idx);
    let (sx, sy) = cam.world_to_screen(wx, wy);
    let sw = ((ww as f64) * cam.zoom).round().max(1.0) as i32;
    let sh = ((wh as f64) * cam.zoom).round().max(1.0) as i32;
    // Рамка на 2 px снаружи: не перекрывает содержимое окна.
    f.rect(sx - 2, sy - 2, sw + 4, 1, ACC);
    f.rect(sx - 2, sy + sh + 1, sw + 4, 1, ACC);
    f.rect(sx - 2, sy - 2, 1, sh + 4, ACC);
    f.rect(sx + sw + 1, sy - 2, 1, sh + 4, ACC);
}

/// Подсказки клавиш в статус-баре: их видно, а не надо угадывать.
pub fn draw_hints(f: &mut Frame, hints: &str) {
    use crate::typeface::{self, TextStyle};
    let h = 22;
    let y = f.h as i32 - h;
    let style = TextStyle::mono(8.0, MUT).tracking(0.4);
    let width = typeface::measure(hints, &style) as i32;
    let x = (f.w as i32 - width - 14).max(0);
    // подложка, чтобы подсказка не липла к телеметрии слева
    f.rect(x - 6, y + 1, width + 12, h - 2, [5, 6, 8]);
    typeface::draw(f, x, y + 6, hints, &style);
}

/// Быстрая проверка: PNG-буфер начинается с сигнатуры PNG.
pub fn assert_png(path: &std::path::Path) {
    let b = std::fs::read(path).expect("png прочитан");
    assert_eq!(&b[..8], b"\x89PNG\r\n\x1a\n", "не PNG");
}

fn glyph(ch: char) -> [u8; 7] {
    // Строчные — отдельный набор: терминал обязан показывать `user@nosi:~$`
    // как есть, а не капсом.
    match ch {
        'a'..='z' => return glyph_lower(ch),
        _ => {}
    }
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
        // Пунктуация ASCII: без этих ветвей символы рисовались рамкой.
        // Тильда важнее всех — она в приглашении `user@nosi:~$`.
        '~' => [0x00, 0x00, 0x0D, 0x16, 0x00, 0x00, 0x00],
        '@' => [0x0E, 0x11, 0x17, 0x15, 0x17, 0x10, 0x0E],
        '$' => [0x04, 0x0F, 0x14, 0x0E, 0x05, 0x1E, 0x04],
        '=' => [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '*' => [0x00, 0x04, 0x15, 0x0E, 0x15, 0x04, 0x00],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '[' => [0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E],
        ']' => [0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E],
        ';' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x04, 0x08],
        '\'' => [0x04, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00],
        '"' => [0x0A, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00],
        '?' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04],
        '<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        '>' => [0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08],
        '&' => [0x0C, 0x12, 0x14, 0x08, 0x15, 0x12, 0x0D],
        '|' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        '\\' => [0x10, 0x10, 0x08, 0x04, 0x02, 0x01, 0x01],
        '^' => [0x04, 0x0A, 0x11, 0x00, 0x00, 0x00, 0x00],
        _ => [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F], // рамка для неизвестных
    }
}

/// Строчные 5×7: без них терминальные строки читались капсом.
fn glyph_lower(ch: char) -> [u8; 7] {
    match ch {
        'a' => [0x00, 0x00, 0x0E, 0x01, 0x0F, 0x11, 0x0F],
        'b' => [0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x1E],
        'c' => [0x00, 0x00, 0x0E, 0x11, 0x10, 0x11, 0x0E],
        'd' => [0x01, 0x01, 0x0F, 0x11, 0x11, 0x11, 0x0F],
        'e' => [0x00, 0x00, 0x0E, 0x11, 0x1F, 0x10, 0x0E],
        'f' => [0x06, 0x08, 0x1C, 0x08, 0x08, 0x08, 0x08],
        'g' => [0x00, 0x0F, 0x11, 0x11, 0x0F, 0x01, 0x0E],
        'h' => [0x10, 0x10, 0x16, 0x19, 0x11, 0x11, 0x11],
        'i' => [0x04, 0x00, 0x0C, 0x04, 0x04, 0x04, 0x0E],
        'j' => [0x02, 0x00, 0x06, 0x02, 0x02, 0x12, 0x0C],
        'k' => [0x10, 0x10, 0x12, 0x14, 0x18, 0x14, 0x12],
        'l' => [0x0C, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'm' => [0x00, 0x00, 0x1A, 0x15, 0x15, 0x11, 0x11],
        'n' => [0x00, 0x00, 0x16, 0x19, 0x11, 0x11, 0x11],
        'o' => [0x00, 0x00, 0x0E, 0x11, 0x11, 0x11, 0x0E],
        'p' => [0x00, 0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10],
        'q' => [0x00, 0x0F, 0x11, 0x11, 0x0F, 0x01, 0x01],
        'r' => [0x00, 0x00, 0x16, 0x19, 0x10, 0x10, 0x10],
        's' => [0x00, 0x00, 0x0F, 0x10, 0x0E, 0x01, 0x1E],
        't' => [0x08, 0x08, 0x1C, 0x08, 0x08, 0x09, 0x06],
        'u' => [0x00, 0x00, 0x11, 0x11, 0x11, 0x13, 0x0D],
        'v' => [0x00, 0x00, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'w' => [0x00, 0x00, 0x11, 0x11, 0x15, 0x15, 0x0A],
        'x' => [0x00, 0x00, 0x11, 0x0A, 0x04, 0x0A, 0x11],
        'y' => [0x00, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        'z' => [0x00, 0x00, 0x1F, 0x02, 0x04, 0x08, 0x1F],
        _ => [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F],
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
    fn drag_feedback_shadows_outside_and_shows_the_grid() {
        let mut scene = SceneGraph::new();
        scene.add(5, 40, 40, "CARD 5");
        let cam = Camera::default();
        let mut f = Frame::new(320, 220);
        f.rect(0, 0, 320, 220, [40, 40, 40]); // светлее фона: тень заметна
        let before = f.rgba.clone();
        draw_drag_feedback(&mut f, &scene, &cam, 5, 8);

        // тень есть снаружи окна…
        let (wx, wy, ww, wh) = card_rect(&scene, 0);
        let (sx, sy) = cam.world_to_screen(wx, wy);
        let mut outside_dark = 0;
        let mut inside_dark = 0;
        for y in 0..220i32 {
            for x in 0..320i32 {
                let i = ((y as u32 * 320 + x as u32) * 4) as usize;
                if f.rgba[i] >= before[i] || before[i] == 0 {
                    continue;
                }
                let inside = x >= sx && x < sx + ww as i32 && y >= sy && y < sy + wh as i32;
                if inside {
                    inside_dark += 1;
                } else {
                    outside_dark += 1;
                }
            }
        }
        assert!(outside_dark > 100, "тени под окном нет: {outside_dark}");
        assert_eq!(inside_dark, 0, "тень залезла на само окно: {inside_dark} пикселей");

        // …и сетка привязки нарисована
        let grid_px = f
            .rgba
            .chunks_exact(4)
            .filter(|p| &p[..3] == [0x2a, 0x31, 0x34])
            .count();
        assert!(grid_px > 20, "сетки нет: {grid_px} точек");

        // при выключенной привязке сетки нет
        let mut g = Frame::new(320, 220);
        g.rect(0, 0, 320, 220, [40, 40, 40]);
        draw_drag_feedback(&mut g, &scene, &cam, 5, 0);
        let grid_off = g
            .rgba
            .chunks_exact(4)
            .filter(|p| &p[..3] == [0x2a, 0x31, 0x34])
            .count();
        assert_eq!(grid_off, 0, "при выключенной сетке её быть не должно");
    }

    #[test]
    fn hover_outline_sits_around_the_node() {
        let mut scene = SceneGraph::new();
        scene.add(9, 30, 40, "CARD 9");
        let cam = Camera::default();
        let mut f = Frame::new(200, 160);
        let before = f.rgba.clone();
        draw_hover(&mut f, &scene, &cam, 9);
        let changed = f
            .rgba
            .chunks_exact(4)
            .zip(before.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 40, "рамка наведения не нарисована: {changed}");
        // неизвестный узел — ничего не рисуем и не паникуем
        draw_hover(&mut f, &scene, &cam, 999);
    }

    #[test]
    fn minimap_maps_clicks_back_to_the_world() {
        let mut scene = SceneGraph::new();
        scene.add(1, 0, 0, "A");
        scene.add(2, 3000, 2000, "B");
        let cam = Camera::default();
        let g = minimap_geometry(&scene, &cam, 1280, 720).expect("геометрия миникарты");

        // клик внутри карточки — попадание, снаружи — нет
        assert!(g.contains(g.x0 + 2, g.y0 + 2));
        assert!(!g.contains(g.x0 - 1, g.y0 - 1));
        assert!(!g.contains(g.x0 + g.w, g.y0 + 2));

        // мир → карта → мир: один пиксель карты — это 1/scale мира,
        // поэтому допуск равен размеру клетки (масштаб квантован),
        let cell = (1.0 / g.scale).ceil() as i64 + 1;
        for (wx, wy) in [(0i64, 0i64), (3000, 2000), (1500, 1000)] {
            let (mx, my) = g.to_map(wx, wy);
            let (bx, by) = g.from_map(mx, my);
            assert!(
                (bx - wx).abs() <= cell && (by - wy).abs() <= cell,
                "точка ({wx},{wy}) вернулась как ({bx},{by}); клетка карты {cell} мира"
            );
        }
    }

    #[test]
    fn hints_are_drawn_in_the_status_bar() {
        let mut f = Frame::new(640, 400);
        draw_hints(&mut f, "SUPER+TAB · CTRL+/- · SUPER+LEFT/RIGHT");
        let band = (f.h as usize - 22) * f.w as usize;
        let lit = f.rgba[band * 4..]
            .chunks_exact(4)
            .filter(|p| p[0] > 60)
            .count();
        assert!(lit > 30, "подсказки не видны: {lit} ярких пикселей");
    }

    #[test]
    fn pointer_has_its_hot_spot_at_the_tip() {
        let mut f = Frame::new(24, 24);
        f.pointer(5, 5);
        // кончик — ровно в (5,5), и он тёмный контур, а не заливка
        let i = ((5 * 24 + 5) * 4) as usize;
        assert_eq!(&f.rgba[i..i + 3], &[0x0b, 0x0c, 0x0e], "горячая точка не на месте");

        // тело стрелки залито светлым: точка (dx=3, dy=4) — заливка
        let body = (((5 + 4) * 24 + (5 + 3)) * 4) as usize;
        assert_eq!(&f.rgba[body..body + 3], &[0xf2, 0xf4, 0xf6], "заливка не на месте");

        // справа от кончика в первой строке ничего нет — остаётся фон кадра
        let right = ((5 * 24 + 8) * 4) as usize;
        assert_eq!(&f.rgba[right..right + 3], &BG, "лишний пиксель справа");
    }

    #[test]
    fn minimap_keeps_the_viewport_inside_the_card() {
        let mut scene = SceneGraph::new();
        scene.add(1, 0, 0, "A 1");
        // отдалённый вид: вьюпорт в разы больше узлов — раньше рамка уезжала наружу
        for zoom in [0.1f64, 1.0, 8.0] {
            let cam = Camera::new(0.0, 0.0, zoom);
            let g = minimap_geometry(&scene, &cam, 1280, 720).expect("геометрия");
            let (vx0, vy0, vx1, vy1) = cam.visible_world(1280, 720);
            let (ax, ay) = g.to_map(vx0, vy0);
            let (bx, by) = g.to_map(vx1, vy1);
            assert!(ax >= g.x0 && ay >= g.y0, "угол вьюпорта слева сверху вне карты");
            assert!(
                bx <= g.x0 + g.w && by <= g.y0 + g.h,
                "угол вьюпорта справа снизу вне карты: ({bx},{by}) при карте {}×{}",
                g.x0 + g.w,
                g.y0 + g.h
            );
        }
    }

    #[test]
    fn minimap_scale_does_not_jitter_on_small_moves() {
        let mut a = SceneGraph::new();
        a.add(1, 100, 100, "A 1");
        let mut b = SceneGraph::new();
        b.add(1, 101, 100, "A 1"); // сдвиг на единицу мира
        let cam = Camera::default();
        let ga = minimap_geometry(&a, &cam, 1280, 720).expect("геометрия");
        let gb = minimap_geometry(&b, &cam, 1280, 720).expect("геометрия");
        assert_eq!(ga.scale, gb.scale, "масштаб дрогнул от сдвига на 1 единицу");
    }

    #[test]
    fn minimap_draws_only_inside_its_card() {
        let scene = mnemonic();
        let cam = Camera::default();
        let mut f = Frame::new(640, 400);
        let before = f.rgba.clone();
        draw_minimap(&mut f, &scene, &cam);
        let g = minimap_geometry(&scene, &cam, 640, 400).expect("геометрия");
        for y in 0..f.h as i32 {
            for x in 0..f.w as i32 {
                let inside = x >= g.x0 && y >= g.y0 && x < g.x0 + g.w && y < g.y0 + g.h;
                let i = ((y as u32 * f.w + x as u32) * 4) as usize;
                if !inside {
                    assert_eq!(
                        &f.rgba[i..i + 4],
                        &before[i..i + 4],
                        "пиксель ({x},{y}) изменён вне карточки"
                    );
                }
            }
        }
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
    fn every_ascii_symbol_the_shell_uses_has_a_real_glyph() {
        // Символы из приглашения `user@nosi:~$`, биндингов и логов.
        let used = "@~$=+*()[];'\" ?<> &|\\^#,._-/:!%";
        let frame = [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F];
        for ch in used.chars() {
            if ch == ' ' {
                continue;
            }
            assert_ne!(
                glyph(ch),
                frame,
                "`{ch}` рисуется рамкой неизвестного символа"
            );
        }
    }

    #[test]
    fn lowercase_is_a_separate_set_from_uppercase() {
        // Терминал обязан различать регистр: `user@nosi` ≠ `USER@NOSI`.
        for ch in 'a'..='z' {
            assert_ne!(
                glyph(ch),
                glyph(ch.to_ascii_uppercase()),
                "`{ch}` рисуется как заглавная"
            );
        }
        // строчные занимают нижнюю часть строки: верхняя строка пуста
        for ch in ['a', 'c', 'e', 'o', 'n', 's', 'u', 'x', 'z'] {
            assert_eq!(glyph(ch)[0], 0, "у `{ch}` верхняя строка не пуста");
        }
    }

    #[test]
    fn prompt_renders_in_mixed_case() {
        let mut f = Frame::new(120, 12);
        f.text(0, 0, "user@nosi:~$", [0xff, 0xff, 0xff]);
        let lit = f.rgba.chunks_exact(4).filter(|p| p[0] > 0).count();
        assert!(lit > 30, "приглашение не нарисовалось: {lit} пикселей");

        // `u` и `U` дают разные картинки — регистр сохранён
        let mut lower = Frame::new(8, 8);
        lower.text(0, 0, "u", [0xff, 0xff, 0xff]);
        let mut upper = Frame::new(8, 8);
        upper.text(0, 0, "U", [0xff, 0xff, 0xff]);
        assert_ne!(lower.rgba, upper.rgba, "регистр потерян при отрисовке");
    }

    #[test]
    fn tilde_is_a_wave_not_a_frame() {
        // Приоритет 0.1 ТЗ: `~` в приглашении обязан быть тильдой.
        let tilde = glyph('~');
        assert_eq!(tilde.len(), 7);
        assert_ne!(tilde, [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F]);
        // волна занимает две средние строки и не касается нижней
        assert_eq!(tilde[0], 0);
        assert_eq!(tilde[6], 0);
        assert!(tilde[2] != 0 && tilde[3] != 0, "тильда не нарисована: {:?}", tilde);
    }

    #[test]
    fn glyphs_are_5x7_and_unknown_draws_frame() {
        assert_eq!(glyph('A').len(), 7);
        assert!(glyph('A').iter().all(|&r| r & 0xE0 == 0));
        assert_eq!(glyph('\u{1F600}'), [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F]);
    }
}
