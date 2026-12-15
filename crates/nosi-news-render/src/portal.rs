//! Portal-узлы: пиксельная поверхность внутри семантической сцены.
//!
//! Это то место, где живут «чужие» окна: X11 через мост, Wayland-клиент через
//! `wl_shm`, видео-плеер, эмулятор терминала. Композитор не знает, откуда буфер —
//! он масштабирует его под камеру и вставляет в свой кадр. Семантика остаётся
//! у нас: узел знает владельца, права и версию, а пиксель — просто содержимое.
//!
//! Ограничения честно: буфер RGBA8 (то, что даёт `wl_shm`/XShm), без альфы в
//! смешивании на границах (opaque) — это следующий шаг; LOD: при уменьшении
//! поверхности рисуется сплошной прямоугольник среднего цвета (в обзоре важен
//! факт окна, а не буквы).

use std::collections::HashMap;

use nosi_l5_surface::SceneGraph;
use nosi_news_core::{card_rect, Camera, Lod};

use crate::{Frame, LINE};

pub const MAX_SIDE: u32 = 8192;
pub const MAX_BYTES: usize = 64 * 1024 * 1024;

/// Пиксельная поверхность, привязанная к узлу сцены.
#[derive(Debug, Clone)]
pub struct PixelSurface {
    pub w: u32,
    pub h: u32,
    /// RGBA8, построчно, `w*h*4`.
    pub rgba: Vec<u8>,
    /// Растёт на каждый новый буфер — для отсечения повторов кадров.
    pub version: u64,
}

impl PixelSurface {
    pub fn new(w: u32, h: u32, rgba: Vec<u8>) -> Result<Self, PortalErr> {
        if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
            return Err(PortalErr::BadSize);
        }
        if rgba.len() != (w as usize) * (h as usize) * 4 {
            return Err(PortalErr::BadBuffer);
        }
        if rgba.len() > MAX_BYTES {
            return Err(PortalErr::TooBig);
        }
        Ok(Self { w, h, rgba, version: 1 })
    }

    /// Средний цвет поверхности — для LOD-плашки на обзоре.
    pub fn average_color(&self) -> [u8; 3] {
        let n = (self.w as usize) * (self.h as usize);
        let (mut r, mut g, mut b) = (0u64, 0u64, 0u64);
        for i in 0..n {
            let o = i * 4;
            r += self.rgba[o] as u64;
            g += self.rgba[o + 1] as u64;
            b += self.rgba[o + 2] as u64;
        }
        let n = n as u64;
        [(r / n) as u8, (g / n) as u8, (b / n) as u8]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortalErr {
    BadSize,
    BadBuffer,
    TooBig,
    /// PNG не разобрался или цветовая модель без прямого перевода в RGBA.
    BadData,
    NoSuchNode,
    UnknownPortal,
}

/// Реестр поверхностей: node id → буфер.
#[derive(Default)]
pub struct Portals {
    map: HashMap<u32, PixelSurface>,
}

impl Portals {
    pub fn new() -> Self {
        Self { map: HashMap::new() }
    }

    /// Привязать/обновить буфер узла (окно уже должно быть в сцене).
    pub fn attach(&mut self, scene: &SceneGraph, node: u32, surf: PixelSurface) -> Result<(), PortalErr> {
        if scene.index_of(node).is_none() {
            return Err(PortalErr::NoSuchNode);
        }
        let mut surf = surf;
        if let Some(prev) = self.map.get(&node) {
            surf.version = prev.version + 1;
        }
        self.map.insert(node, surf);
        Ok(())
    }

    /// Принять изображение из буфера обмена (`image/png`) как пиксель-поверхность.
    ///
    /// Полезная нагрузка ограничена теми же `MAX_SIDE`/`MAX_BYTES`, что и у окна:
    /// вставка скриншота не может занять больше памяти, чем разрешено сцене.
    pub fn attach_png(&mut self, scene: &SceneGraph, node: u32, png: &[u8]) -> Result<(), PortalErr> {
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let mut reader = decoder
            .read_info()
            .map_err(|_| PortalErr::BadData)?;
        let mut buf = vec![0u8; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).map_err(|_| PortalErr::BadData)?;
        let (w, h) = (info.width, info.height);
        let rgba = match info.color_type {
            png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
            png::ColorType::Rgb => buf[..info.buffer_size()]
                .as_chunks::<3>().0.iter()
                .flat_map(|p| [p[0], p[1], p[2], 0xff])
                .collect(),
            png::ColorType::Grayscale => buf[..info.buffer_size()]
                .iter()
                .flat_map(|&g| [g, g, g, 0xff])
                .collect(),
            png::ColorType::GrayscaleAlpha => buf[..info.buffer_size()]
                .as_chunks::<2>().0.iter()
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            png::ColorType::Indexed => return Err(PortalErr::BadData),
        };
        let surf = PixelSurface::new(w, h, rgba)?;
        self.attach(scene, node, surf)
    }

    pub fn get(&self, node: u32) -> Option<&PixelSurface> {
        self.map.get(&node)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn detach(&mut self, node: u32) -> bool {
        self.map.remove(&node).is_some()
    }

    /// Узлы, у которых есть поверхность (для отрисовки/тестов).
    pub fn node_ids(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.map.keys().copied().collect();
        v.sort_unstable();
        v
    }

    pub fn version_of(&self, node: u32) -> u64 {
        self.map.get(&node).map(|s| s.version).unwrap_or(0)
    }
}

/// Вставить поверхность узла в кадр. Возвращает `true`, если что-то нарисовано.
///
/// Соответствие координат: поверхность растягивается на прямоугольник карточки
/// (узла) в экранных координатах — так чужое окно участвует в нашем LOD/зуме.
pub fn draw_portal(f: &mut Frame, scene: &SceneGraph, cam: &Camera, portals: &Portals, node: u32) -> bool {
    let idx = match scene.index_of(node) {
        Some(i) => i,
        None => return false,
    };
    let surf = match portals.get(node) {
        Some(s) => s,
        None => return false,
    };
    let (wx, wy, ww, _wh) = card_rect(scene, idx);
    let (sx, sy) = cam.world_to_screen(wx, wy);
    // размер окна: переопределение ноды (resize/maximize WM) масштабирует буфер;
    // без переопределения размер задаёт БУФЕР: пиксель буфера = мировая единица.
    let (ow, oh) = scene.sizes(idx);
    let (sw, sh) = if ow > 0 && oh > 0 {
        (
            ((ow as f64) * cam.zoom).round().max(1.0) as i32,
            ((oh as f64) * cam.zoom).round().max(1.0) as i32,
        )
    } else {
        (
            ((surf.w as f64) * cam.zoom).round().max(1.0) as i32,
            ((surf.h as f64) * cam.zoom).round().max(1.0) as i32,
        )
    };
    let _ = ww;

    // Декорации рисует композитор, а не клиент: буфер клиента — это только
    // содержимое окна. Заголовок берём из текста узла сцены и рисуем TTF-шрифтом:
    // у 5×7 нет кириллицы, а имена узлов русские («ТЕРМИНАЛ X11»).
    let title_h = ((13.0 * cam.zoom).round() as i32).max(11);
    let title = scene.texts[idx].to_uppercase();
    f.rect(sx, sy - title_h, sw, title_h, crate::PANEL_DARK);
    f.rect(sx, sy - 1, sw, 1, crate::BORDER);
    f.rect(sx, sy - title_h, 1, title_h, crate::BORDER);
    f.rect(sx + sw - 1, sy - title_h, 1, title_h, crate::BORDER);
    let fs = (10.0 * cam.zoom as f32).clamp(7.0, 20.0);
    let style = crate::typeface::TextStyle::mono(fs, crate::TEXT);
    crate::typeface::draw(f, sx + 6, sy - title_h + 2, &title, &style);

    match cam.lod() {
        Lod::Full | Lod::Compact => {
            if sw <= 0 || sh <= 0 {
                return false;
            }
            // блитин с nearest-neighbor: детерминированно, без зависимостей
            for y in 0..sh {
                let src_y = (y as u64 * surf.h as u64 / sh as u64) as u32;
                let py = sy + y;
                if py < 0 || py >= f.h as i32 {
                    continue;
                }
                for x in 0..sw {
                    let src_x = (x as u64 * surf.w as u64 / sw as u64) as u32;
                    let px = sx + x;
                    if px < 0 || px >= f.w as i32 {
                        continue;
                    }
                    let si = ((src_y as usize * surf.w as usize) + src_x as usize) * 4;
                    let di = ((py as usize * f.w as usize) + px as usize) * 4;
                    f.rgba[di] = surf.rgba[si];
                    f.rgba[di + 1] = surf.rgba[si + 1];
                    f.rgba[di + 2] = surf.rgba[si + 2];
                    f.rgba[di + 3] = 0xff;
                }
            }
            // рамка: видно границу чужого окна
            f.rect(sx, sy, sw, 1, LINE);
            f.rect(sx, sy + sh - 1, sw, 1, LINE);
            true
        }
        Lod::Badge => {
            // далеко: только факт окна
            let c = surf.average_color();
            f.rect(sx, sy, sw.max(6), sh.max(4), c);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nosi_l5_surface::SceneGraph;

    fn solid(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
        let mut v = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            v.extend_from_slice(&c);
        }
        v
    }

    fn px(f: &Frame, x: i32, y: i32) -> [u8; 4] {
        let i = ((y as u32 * f.w + x as u32) * 4) as usize;
        [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
    }

    #[test]
    fn png_from_clipboard_becomes_a_portal_surface() {
        // 2×2: красный, зелёный / синий, белый — через настоящий PNG-энкодер
        let mut frame = crate::Frame::new(2, 2);
        frame.rect(0, 0, 1, 1, [255, 0, 0]);
        frame.rect(1, 0, 1, 1, [0, 255, 0]);
        frame.rect(0, 1, 1, 1, [0, 0, 255]);
        frame.rect(1, 1, 1, 1, [255, 255, 255]);
        let path = std::env::temp_dir().join("nosi-clip.png");
        frame.save_png(&path).expect("png");
        let bytes = std::fs::read(&path).expect("read png");

        let mut scene = SceneGraph::new();
        scene.add(7, 0, 0, "IMAGE");
        let mut portals = Portals::default();
        portals.attach_png(&scene, 7, &bytes).expect("attach png");
        let surf = portals.get(7).expect("surface");
        assert_eq!((surf.w, surf.h), (2, 2));
        assert_eq!(&surf.rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(&surf.rgba[4..8], &[0, 255, 0, 255]);
        let _ = std::fs::remove_file(path);

        // мусор и несуществующий узел — ошибка, не паника
        assert!(matches!(
            portals.attach_png(&scene, 7, b"not a png"),
            Err(PortalErr::BadData)
        ));
        assert!(matches!(
            portals.attach_png(&scene, 999, &bytes),
            Err(PortalErr::NoSuchNode)
        ));
    }

    #[test]
    fn surface_validation_rejects_bad_buffers() {
        assert_eq!(PixelSurface::new(0, 10, vec![]).unwrap_err(), PortalErr::BadSize);
        assert_eq!(PixelSurface::new(10, 10, vec![0; 10]).unwrap_err(), PortalErr::BadBuffer);
        assert!(PixelSurface::new(2, 2, solid(2, 2, [255, 0, 0, 255])).is_ok());
    }

    #[test]
    fn portal_gets_a_compositor_title_bar() {
        use crate::{Camera, Frame, PANEL_DARK};
        let mut scene = SceneGraph::new();
        scene.add(42, 0, 60, "LEGACY TERM (X11 BRIDGE)");
        let mut portals = Portals::new();
        let surf = PixelSurface::new(8, 4, solid(8, 4, [0x20, 0x20, 0x20, 0xff])).expect("surface");
        portals.attach(&scene, 42, surf).expect("attach");
        let cam = Camera::default();
        let mut f = Frame::new(400, 300);
        assert!(draw_portal(&mut f, &scene, &cam, &portals, 42), "портал не нарисован");

        // над содержимым окна — плита заголовка, нарисованная композитором:
        // в кадре нет других источников цвета PANEL_DARK
        let plate = f
            .rgba
            .as_chunks::<4>().0.iter()
            .filter(|p| p[..3] == PANEL_DARK)
            .count();
        assert!(plate > 40, "нет плиты заголовка над окном: {plate} пикселей");
    }

    #[test]
    fn attach_requires_existing_node_and_bumps_version() {
        let mut scene = SceneGraph::new();
        let mut portals = Portals::new();
        let s = PixelSurface::new(2, 2, solid(2, 2, [0, 255, 0, 255])).unwrap();
        assert_eq!(portals.attach(&scene, 7, s.clone()).unwrap_err(), PortalErr::NoSuchNode);
        scene.add(7, 10, 20, "LEGACY APP");
        portals.attach(&scene, 7, s.clone()).unwrap();
        assert_eq!(portals.version_of(7), 1);
        portals.attach(&scene, 7, s.clone()).unwrap();
        assert_eq!(portals.version_of(7), 2, "версия растёт — можно отсекать повторы");
        assert_eq!(portals.len(), 1);
    }

    #[test]
    fn portal_is_composited_into_frame_at_zoom_one() {
        let mut scene = SceneGraph::new();
        scene.add(7, 10, 20, "TERM");
        let mut portals = Portals::new();
        // 4x4 сплошной синий
        portals
            .attach(&scene, 7, PixelSurface::new(40, 40, solid(40, 40, [0, 0, 255, 255])).unwrap())
            .unwrap();
        let cam = Camera::new(0.0, 0.0, 1.0);
        let mut f = Frame::new(200, 120);
        assert!(draw_portal(&mut f, &scene, &cam, &portals, 7));
        // узел в мире (10,20); буфер 40x40 при zoom 1 = 40x40 экранных пикселей
        assert_eq!(px(&f, 20, 30), [0, 0, 255, 255], "пиксель поверхности в кадре");
        // рамка по верхней границе
        assert_eq!(px(&f, 20, 20), [LINE[0], LINE[1], LINE[2], 0xff], "рамка");
    }

    #[test]
    fn portal_scales_with_camera_and_shrinks_to_badge() {
        let mut scene = SceneGraph::new();
        scene.add(7, 10, 20, "TERM");
        let mut portals = Portals::new();
        portals
            .attach(&scene, 7, PixelSurface::new(40, 40, solid(40, 40, [200, 40, 40, 255])).unwrap())
            .unwrap();
        // zoom 2: буфер 40x40 занимает 80x80 экранных пикселей
        let cam = Camera::new(0.0, 0.0, 2.0);
        let mut f = Frame::new(400, 300);
        assert!(draw_portal(&mut f, &scene, &cam, &portals, 7));
        let (sx, sy) = cam.world_to_screen(10, 20);
        assert_eq!(px(&f, sx + 4, sy + 6), [200, 40, 40, 255]);
        assert_eq!(px(&f, sx + 70, sy + 70), [200, 40, 40, 255], "край 80px-окна");
        // zoom 0.1 → Badge: средний цвет, но всё ещё рисуется
        let cam = Camera::new(0.0, 0.0, 0.1);
        let mut f = Frame::new(400, 300);
        assert!(draw_portal(&mut f, &scene, &cam, &portals, 7));
        let (sx, sy) = cam.world_to_screen(10, 20);
        assert_eq!(px(&f, sx + 1, sy + 1), [200, 40, 40, 255], "плашка среднего цвета");
    }

    #[test]
    fn portal_offscreen_is_clipped_not_panicked() {
        let mut scene = SceneGraph::new();
        scene.add(7, -10_000, -10_000, "FAR");
        let mut portals = Portals::new();
        portals
            .attach(&scene, 7, PixelSurface::new(40, 40, solid(40, 40, [1, 2, 3, 255])).unwrap())
            .unwrap();
        let cam = Camera::new(0.0, 0.0, 1.0);
        let mut f = Frame::new(64, 64);
        let _ = draw_portal(&mut f, &scene, &cam, &portals, 7); // не паникует
        assert!(!draw_portal(&mut f, &scene, &cam, &portals, 999), "нет узла — false");
    }
}
