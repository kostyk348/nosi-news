//! Векторный текст: настоящие TTF, антиалиасинг, метрики.
//!
//! Гарнитуры подобраны под индустриальную эстетику (Signalis / Dead Space):
//! узкий гротеск для заголовков, моно для телеметрии, стенсил — вариант.
//! Все шрифты OFL, лежат в `assets/` и вшиты в бинарь.

use std::sync::OnceLock;

/// Одно начертание.
#[derive(Clone, Copy)]
pub struct Face {
    pub bytes: &'static [u8],
}

const MONO: Face = Face { bytes: include_bytes!("../assets/IBMPlexMono-Regular.ttf") };
const MONO_BOLD: Face = Face { bytes: include_bytes!("../assets/IBMPlexMono-Bold.ttf") };
const COND: Face = Face { bytes: include_bytes!("../assets/IBMPlexSansCondensed-Regular.ttf") };
const COND_BOLD: Face = Face { bytes: include_bytes!("../assets/IBMPlexSansCondensed-Bold.ttf") };
const RUSSO: Face = Face { bytes: include_bytes!("../assets/RussoOne-Regular.ttf") };
const PTN: Face = Face { bytes: include_bytes!("../assets/PT_Sans-Narrow-Web-Regular.ttf") };
const OSWALD: Face = Face { bytes: include_bytes!("../assets/Oswald[wght].ttf") };

/// Набор: тело (моно) + заголовки (display).
pub struct FontSet {
    pub id: &'static str,
    pub label: &'static str,
    pub mono: Face,
    pub mono_bold: Face,
    pub display: Face,
    pub display_bold: Face,
}

pub const SETS: [FontSet; 4] = [
    FontSet {
        id: "plex",
        label: "PLEX MONO + PLEX CONDENSED   инженерный стандарт",
        mono: MONO,
        mono_bold: MONO_BOLD,
        display: COND,
        display_bold: COND_BOLD,
    },
    FontSet {
        id: "russo",
        label: "PLEX MONO + RUSSO ONE   тяжёлый техно, Dead Space",
        mono: MONO,
        mono_bold: MONO_BOLD,
        display: RUSSO,
        display_bold: RUSSO,
    },
    FontSet {
        id: "ptn",
        label: "PT SANS NARROW   русская узкая, тихий терминал",
        mono: PTN,
        mono_bold: PTN,
        display: PTN,
        display_bold: PTN,
    },
    FontSet {
        id: "oswald",
        label: "PLEX MONO + OSWALD   конденсированный HUD",
        mono: MONO,
        mono_bold: MONO_BOLD,
        display: OSWALD,
        display_bold: OSWALD,
    },
];

/// Активный набор (индекс в `SETS`).
pub const ACTIVE: usize = 1; // Plex Mono + Russo One (выбор пользователя)

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Mono,
    Display,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Bold,
}

pub struct Fonts {
    mono: fontdue::Font,
    mono_bold: fontdue::Font,
    display: fontdue::Font,
    display_bold: fontdue::Font,
}

impl Fonts {
    fn load(set: &FontSet) -> Self {
        let mk = |b: &[u8]| fontdue::Font::from_bytes(b, fontdue::FontSettings::default()).ok();
        Self {
            mono: mk(set.mono.bytes).expect("моно-шрифт"),
            mono_bold: mk(set.mono_bold.bytes).expect("моно bold"),
            display: mk(set.display.bytes).expect("display"),
            display_bold: mk(set.display_bold.bytes).expect("display bold"),
        }
    }

    fn face(&self, fam: Family, w: Weight) -> &fontdue::Font {
        match (fam, w) {
            (Family::Mono, Weight::Regular) => &self.mono,
            (Family::Mono, Weight::Bold) => &self.mono_bold,
            (Family::Display, Weight::Regular) => &self.display,
            (Family::Display, Weight::Bold) => &self.display_bold,
        }
    }
}

/// Шрифты набора (кэш по индексу).
pub fn fonts(set: usize) -> &'static Fonts {
    static CELLS: [OnceLock<Fonts>; 4] =
        [OnceLock::new(), OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let idx = set.min(CELLS.len() - 1);
    CELLS[idx].get_or_init(|| Fonts::load(&SETS[idx]))
}

/// Свойства строки.
#[derive(Debug, Clone, Copy)]
pub struct TextStyle {
    pub size: f32,
    pub family: Family,
    pub weight: Weight,
    /// Доп. интервал между буквами (разрядка заголовков).
    pub tracking: f32,
    pub color: [u8; 3],
    pub alpha: f32,
}

impl TextStyle {
    pub fn mono(size: f32, color: [u8; 3]) -> Self {
        Self { size, family: Family::Mono, weight: Weight::Regular, tracking: 0.0, color, alpha: 1.0 }
    }

    pub fn display(size: f32, color: [u8; 3]) -> Self {
        Self { size, family: Family::Display, weight: Weight::Bold, tracking: 0.0, color, alpha: 1.0 }
    }

    pub fn weight(mut self, w: Weight) -> Self {
        self.weight = w;
        self
    }

    pub fn tracking(mut self, t: f32) -> Self {
        self.tracking = t;
        self
    }

    pub fn alpha(mut self, a: f32) -> Self {
        self.alpha = a.clamp(0.0, 1.0);
        self
    }
}

/// Ширина строки в пикселях.
pub fn measure(s: &str, st: &TextStyle) -> f32 {
    measure_in(ACTIVE, s, st)
}

pub fn measure_in(set: usize, s: &str, st: &TextStyle) -> f32 {
    let f = fonts(set);
    let font = f.face(st.family, st.weight);
    let mut w = 0.0;
    for ch in s.chars() {
        let (m, _) = font.rasterize(ch, st.size);
        w += m.advance_width + st.tracking;
    }
    w
}

pub fn line_height(size: f32) -> f32 {
    (size * 1.3).ceil()
}

fn blend(dst: &mut [u8], a: f32, c: [u8; 3]) {
    let ia = 1.0 - a;
    dst[0] = (c[0] as f32 * a + dst[0] as f32 * ia) as u8;
    dst[1] = (c[1] as f32 * a + dst[1] as f32 * ia) as u8;
    dst[2] = (c[2] as f32 * a + dst[2] as f32 * ia) as u8;
}

/// Нарисовать строку; `y` — верх строки. Возвращает ширину.
pub fn draw(frame: &mut crate::Frame, x: i32, y: i32, s: &str, st: &TextStyle) -> f32 {
    draw_in(ACTIVE, frame, x, y, s, st)
}

pub fn draw_in(set: usize, frame: &mut crate::Frame, x: i32, y: i32, s: &str, st: &TextStyle) -> f32 {
    let f = fonts(set);
    let font = f.face(st.family, st.weight);
    let size = st.size.max(4.0);
    let lm = font
        .horizontal_line_metrics(size)
        .map(|m| m.ascent)
        .unwrap_or(size * 0.8);
    let baseline = y as f32 + lm;
    let mut pen = x as f32;

    for ch in s.chars() {
        if ch == ' ' {
            let (m, _) = font.rasterize(' ', size);
            pen += m.advance_width + st.tracking;
            continue;
        }
        let (m, bitmap) = font.rasterize(ch, size);
        let gx = pen + m.xmin as f32;
        let gy = baseline - m.height as f32 - m.ymin as f32;
        for row in 0..m.height {
            for col in 0..m.width {
                let a = bitmap[row * m.width + col];
                if a == 0 {
                    continue;
                }
                let px = (gx as i32) + col as i32;
                let py = (gy as i32) + row as i32;
                if px < 0 || py < 0 || px >= frame.w as i32 || py >= frame.h as i32 {
                    continue;
                }
                let i = ((py as u32 * frame.w + px as u32) * 4) as usize;
                let alpha = (a as f32 / 255.0) * st.alpha;
                blend(&mut frame.rgba[i..i + 4], alpha, st.color);
            }
        }
        pen += m.advance_width + st.tracking;
    }
    pen - x as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_sets_load_and_measure() {
        for (i, s) in SETS.iter().enumerate() {
            let a = measure_in(i, "A", &TextStyle::mono(14.0, [255; 3]));
            let ab = measure_in(i, "AB", &TextStyle::mono(14.0, [255; 3]));
            assert!(a > 2.0 && ab > a, "набор {} ({}) не измерился", i, s.id);
        }
    }

    #[test]
    fn draw_paints_pixels_and_clips() {
        let mut f = crate::Frame::new(120, 40);
        let before = f.rgba.clone();
        draw(&mut f, 2, 4, "N-OSI // NEWS", &TextStyle::display(20.0, [255; 3]));
        let changed = f
            .rgba
            .chunks_exact(4)
            .zip(before.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 60, "нарисовано {changed} пикселей");

        let mut g = crate::Frame::new(20, 16);
        draw(&mut g, -50, -50, "OUT", &TextStyle::mono(16.0, [255, 0, 0]));
        draw(&mut g, 18, 14, "X", &TextStyle::mono(10.0, [0, 255, 0]));
    }

    #[test]
    fn tracking_widens_the_line() {
        let base = TextStyle::mono(12.0, [255; 3]);
        let wide = TextStyle::mono(12.0, [255; 3]).tracking(2.0);
        assert!(measure("NOSI", &wide) > measure("NOSI", &base) + 6.0);
    }
}
