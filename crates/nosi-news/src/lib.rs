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

/// Цвета интерфейса (тёмная тема N-OSI).
pub const BG: [u8; 3] = [0x0b, 0x0e, 0x13];
pub const CARD: [u8; 3] = [0x12, 0x16, 0x1f];
pub const LINE: [u8; 3] = [0x1f, 0x26, 0x33];
pub const FG: [u8; 3] = [0xe7, 0xec, 0xf3];
pub const MUT: [u8; 3] = [0x8b, 0x96, 0xa8];
pub const ACC: [u8; 3] = [0x37, 0xe0, 0xb0];
pub const WARN: [u8; 3] = [0xff, 0xb4, 0x54];

/// Кадр RGBA (width × height, построчно).
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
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

    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: [u8; 3]) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.put(xx, yy, c);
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
    pub fn save_png(&self, path: &std::path::Path) -> std::io::Result<()> {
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

/// Верхняя панель «рабочего стола»: заголовок, статус, индикатор N-OSI.
pub fn draw_desktop_chrome(f: &mut Frame, title: &str, status: &str) {
    f.rect(0, 0, f.w as i32, 1, LINE);
    f.text(10, 6, title, FG);
    let tw = (title.chars().count() * 6 + 10) as i32;
    f.rect(tw + 10, 7, 4, 4, ACC); // «живой» индикатор
    let sw = status.chars().count() as i32 * 6;
    f.text((f.w as i32 - sw - 10).max(tw + 26), 6, status, MUT);
    f.rect(0, 20, f.w as i32, 1, LINE);
}

/// Отрисовка сцены как окон: каждый узел — карточка с текстом.
/// Возвращает число нарисованных узлов.
pub fn render_scene(f: &mut Frame, scene: &SceneGraph) -> usize {
    let mut drawn = 0;
    for i in 0..scene.ids.len() {
        let x = scene.x[i].max(0) as i32;
        let y = (scene.y[i].max(0) as i32) + 26; // ниже верхней панели
        let label = &scene.texts[i];
        let w = ((label.chars().count() as i32) * 6 + 18).max(64);
        let h = 22;
        f.card(x, y, w, h);
        // «титлбар»: точка привязки к потоку L3
        let dot = if scene.binding[i] != nosi_l5_surface::BIND_NONE {
            ACC
        } else {
            MUT
        };
        f.rect(x + 5, y + 7, 4, 4, dot);
        f.text(x + 13, y + 8, label, FG);
        drawn += 1;
    }
    drawn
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

    #[test]
    fn renders_scene_to_png() {
        let mut scene = SceneGraph::new();
        scene.add(1, 12, 10, "PUMP 1  START");
        scene.add(2, 12, 44, "PRESSURE 4.2 BAR");
        scene.add(3, 12, 78, "TEMP 61 C");
        scene.add(4, 200, 10, "NODE 3 ONLINE");
        let mut f = Frame::new(420, 160);
        draw_desktop_chrome(&mut f, "NOSI NEWS DESKTOP", "3 NODES  TUNNEL UP");
        assert_eq!(render_scene(&mut f, &scene), 4);
        // пиксель карточки не совпадает с фоном
        let i = ((40 * 420 + 12) * 4) as usize;
        assert_ne!(&f.rgba[i..i + 3], &BG);
        let path = std::env::temp_dir().join("nosi_news_test.png");
        f.save_png(&path).unwrap();
        assert_png(&path);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn glyphs_are_5x7_and_unknown_draws_frame() {
        assert_eq!(glyph('A').len(), 7);
        // 5 бит в ширину: старшие биты (5..7) обязаны быть нулевыми
        assert!(glyph('A').iter().all(|&r| r & 0xE0 == 0));
        assert_eq!(glyph('\u{1F600}'), [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F]);
    }
}
