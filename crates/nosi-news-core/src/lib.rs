//! N-OSI NeWS core: мир в координатах i64, камера, отсечение, семантический LOD, хит-тест.
//!
//! Инварианты:
//! * мир — 64-битные координаты (`i64`), переполнение невозможно на обозримых
//!   пространствах (панорама миллионы пикселей — ок);
//! * камера — чистая математика: `screen = (world - offset) * zoom`, без состояния,
//!   кроме трёх чисел; кадр рендерится из снимка (детерминизм);
//! * отсечение (`visible_nodes`) — O(узлов), узлы за вьюпортом не доходят до растеризации;
//! * LOD — функция только масштаба (пороговые уровни), поэтому выбор стабилен;
//! * хит-тест — обратный порядок (верхний узел первый), учитывает камеру.

use nosi_l5_surface::SceneGraph;

pub mod keys;
pub mod output;
pub mod wm;
pub mod a11y;
pub mod pointer;

/// Порог полного рендера (zoom выше — текст и рамки).
pub const LOD_FULL_MIN: f64 = 0.50;
/// Порог компактного рендера (заголовок + индикатор).
pub const LOD_COMPACT_MIN: f64 = 0.15;
/// Минимальный/максимальный зум (клиппинг колеса/жестов).
pub const ZOOM_MIN: f64 = 0.05;
pub const ZOOM_MAX: f64 = 8.0;

/// Уровень детализации узла при текущем масштабе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lod {
    /// zoom > 50%: полный рендер (рамка, заголовок, содержимое).
    Full,
    /// 15..50%: заголовок + индикатор состояния.
    Compact,
    /// < 15%: агрегированная плашка зоны (цвет статуса).
    Badge,
}

/// Камера бесконечного холста: `screen = (world - offset) * zoom`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub offset_x: f64,
    pub offset_y: f64,
    pub zoom: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self { offset_x: 0.0, offset_y: 0.0, zoom: 1.0 }
    }
}

impl Camera {
    pub fn new(offset_x: f64, offset_y: f64, zoom: f64) -> Self {
        Self { offset_x, offset_y, zoom: zoom.clamp(ZOOM_MIN, ZOOM_MAX) }
    }

    /// Мир → экран (пиксели окна).
    pub fn world_to_screen(&self, wx: i64, wy: i64) -> (i32, i32) {
        (
            ((wx as f64 - self.offset_x) * self.zoom).round() as i32,
            ((wy as f64 - self.offset_y) * self.zoom).round() as i32,
        )
    }

    /// Экран → мир (для хит-теста и зума под курсором).
    pub fn screen_to_world(&self, sx: i32, sy: i32) -> (i64, i64) {
        let z = if self.zoom <= 0.0 { 1.0 } else { self.zoom };
        (((sx as f64) / z + self.offset_x).round() as i64, ((sy as f64) / z + self.offset_y).round() as i64)
    }

    /// Панорамирование в пикселях экрана (мир сдвигается на dx/zoom).
    pub fn pan(&mut self, dx_screen: f64, dy_screen: f64) {
        let z = self.zoom.max(ZOOM_MIN);
        self.offset_x -= dx_screen / z;
        self.offset_y -= dy_screen / z;
    }

    /// Зум вокруг экранной точки: мировая точка под курсором остаётся на месте.
    pub fn zoom_at(&mut self, sx: i32, sy: i32, factor: f64) {
        let (wx, wy) = self.screen_to_world(sx, sy);
        self.zoom = (self.zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        // держим (wx, wy) под той же экранной точкой
        self.offset_x = wx as f64 - (sx as f64) / self.zoom;
        self.offset_y = wy as f64 - (sy as f64) / self.zoom;
    }

    /// Поставить мировую точку в центр экрана (клик по миникарте).
    pub fn center_on(&mut self, wx: i64, wy: i64, w: u32, h: u32) {
        let z = self.zoom.max(ZOOM_MIN);
        self.offset_x = wx as f64 - (w as f64 / 2.0) / z;
        self.offset_y = wy as f64 - (h as f64 / 2.0) / z;
    }

    /// Показать весь мир: зум и смещение такие, что все узлы влезают в окно
    /// с полем `margin` (доля от размера). Пустая сцена — камера по умолчанию.
    pub fn fit(&mut self, scene: &SceneGraph, w: u32, h: u32, margin: f64) {
        if scene.ids.is_empty() || w == 0 || h == 0 {
            *self = Camera::default();
            return;
        }
        let (mut x0, mut y0) = (i64::MAX, i64::MAX);
        let (mut x1, mut y1) = (i64::MIN, i64::MIN);
        for i in 0..scene.ids.len() {
            let (nx, ny, nw, nh) = card_rect(scene, i);
            x0 = x0.min(nx);
            y0 = y0.min(ny);
            x1 = x1.max(nx + nw);
            y1 = y1.max(ny + nh);
        }
        let bw = ((x1 - x0).max(1)) as f64;
        let bh = ((y1 - y0).max(1)) as f64;
        let keep = (1.0 - margin.clamp(0.0, 0.9)).max(0.1);
        let zoom = (w as f64 / bw).min(h as f64 / bh) * keep;
        self.zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        // центр мира — в центр экрана
        let cx = x0 as f64 + bw / 2.0;
        let cy = y0 as f64 + bh / 2.0;
        self.offset_x = cx - (w as f64 / 2.0) / self.zoom;
        self.offset_y = cy - (h as f64 / 2.0) / self.zoom;
    }

    /// Видимый мир-прямоугольник (x0,y0,x1,y1) для текущего окна w×h.
    pub fn visible_world(&self, w: u32, h: u32) -> (i64, i64, i64, i64) {
        let z = self.zoom.max(ZOOM_MIN);
        (
            self.offset_x.round() as i64,
            self.offset_y.round() as i64,
            (self.offset_x + w as f64 / z).round() as i64,
            (self.offset_y + h as f64 / z).round() as i64,
        )
    }

    pub fn lod(&self) -> Lod {
        if self.zoom >= LOD_FULL_MIN {
            Lod::Full
        } else if self.zoom >= LOD_COMPACT_MIN {
            Lod::Compact
        } else {
            Lod::Badge
        }
    }
}

/// Габарит карточки узла в мировых координатах (оценка по тексту, как рисует рендер).
/// Положение после привязки к сетке `grid` мировых пикселей. Одна реализация
/// на весь проект: предпросмотр в рендере и фактическая привязка в WM обязаны
/// считать одинаково, иначе рамка-подсказка врёт.
pub fn snap_to_grid(x: i64, y: i64, grid: i64) -> (i64, i64) {
    if grid <= 1 {
        return (x, y);
    }
    let sx = ((x as f64) / (grid as f64)).round() as i64 * grid;
    let sy = ((y as f64) / (grid as f64)).round() as i64 * grid;
    (sx, sy)
}

pub fn card_rect(scene: &SceneGraph, idx: usize) -> (i64, i64, i64, i64) {
    // размер узла переопределён дельтой FIELD_SIZE (resize/maximize WM) — он и правит
    let (ow, oh) = scene.sizes(idx);
    if ow > 0 && oh > 0 {
        return (scene.x[idx], scene.y[idx], ow.max(64) as i64, oh.max(22) as i64);
    }
    let label = &scene.texts[idx];
    let w = ((label.chars().count() as i64) * 6 + 18).max(64);
    (scene.x[idx], scene.y[idx], w, 22)
}

/// Индексы узлов, пересекающих вьюпорт (frustum culling), O(N).
pub fn visible_nodes(scene: &SceneGraph, cam: &Camera, w: u32, h: u32) -> Vec<usize> {
    let (x0, y0, x1, y1) = cam.visible_world(w, h);
    let mut out = Vec::new();
    for i in 0..scene.ids.len() {
        let (nx, ny, nw, nh) = card_rect(scene, i);
        if nx + nw >= x0 && nx <= x1 && ny + nh >= y0 && ny <= y1 {
            out.push(i);
        }
    }
    out
}

/// Хит-тест: верхний (по порядку вставки последний) узел под экранной точкой.
pub fn hit_test(scene: &SceneGraph, cam: &Camera, sx: i32, sy: i32) -> Option<usize> {
    let (wx, wy) = cam.screen_to_world(sx, sy);
    for i in (0..scene.ids.len()).rev() {
        let (nx, ny, nw, nh) = card_rect(scene, i);
        if wx >= nx && wx <= nx + nw && wy >= ny && wy <= ny + nh {
            return Some(i);
        }
    }
    None
}

#[cfg(test)]
mod fit_tests {
    use super::*;

    fn scene() -> SceneGraph {
        let mut s = SceneGraph::new();
        s.add(1, 0, 0, "FAR LEFT");
        s.add(2, 9000, 4000, "FAR RIGHT");
        s
    }

    #[test]
    fn fit_puts_every_node_into_the_viewport() {
        let s = scene();
        let mut cam = Camera::default();
        cam.fit(&s, 1280, 720, 0.06);
        let (x0, y0, x1, y1) = cam.visible_world(1280, 720);
        for i in 0..s.ids.len() {
            let (nx, ny, nw, nh) = card_rect(&s, i);
            assert!(nx >= x0 && nx + nw <= x1, "узел {i} не влез по X: {nx}..{}", nx + nw);
            assert!(ny >= y0 && ny + nh <= y1, "узел {i} не влез по Y: {ny}..{}", ny + nh);
        }
    }

    #[test]
    fn fit_on_an_empty_scene_falls_back_to_the_default_camera() {
        let s = SceneGraph::new();
        let mut cam = Camera::new(500.0, 500.0, 3.0);
        cam.fit(&s, 1280, 720, 0.06);
        let def = Camera::default();
        assert_eq!(cam.zoom, def.zoom);
        assert_eq!((cam.offset_x, cam.offset_y), (def.offset_x, def.offset_y));
    }

    #[test]
    fn center_on_puts_the_world_point_in_the_middle() {
        let mut cam = Camera::new(0.0, 0.0, 2.0);
        cam.center_on(1000, 500, 1280, 720);
        let (sx, sy) = cam.world_to_screen(1000, 500);
        assert!((sx - 640).abs() <= 1, "X не по центру: {sx}");
        assert!((sy - 360).abs() <= 1, "Y не по центру: {sy}");
    }

    #[test]
    fn fit_keeps_zoom_inside_the_allowed_range() {
        let mut s = SceneGraph::new();
        s.add(1, 0, 0, "A");
        let mut cam = Camera::default();
        cam.fit(&s, 1280, 720, 0.06);
        assert!((ZOOM_MIN..=ZOOM_MAX).contains(&cam.zoom), "зум вне диапазона: {}", cam.zoom);
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn card_rect_honors_size_override() {
        let mut scene = SceneGraph::new();
        scene.add(1, 100, 200, "ТЕКСТ");
        let (x, y, w, h) = card_rect(&scene, 0);
        assert_eq!((x, y), (100, 200));
        assert!(w > 0 && h > 0);
        let d = scene.set_size(1, 800, 600).unwrap();
        scene.apply_delta(&d).unwrap();
        let (_, _, w2, h2) = card_rect(&scene, 0);
        assert_eq!((w2, h2), (800, 600), "переопределение размера правит rect");
    }
    use super::*;

    fn scene() -> SceneGraph {
        let mut s = SceneGraph::new();
        s.add(1, 0, 0, "ALPHA");
        s.add(2, 400, 300, "BETA WINDOW");
        s.add(3, 5000, 5000, "FAR AWAY");
        s
    }

    #[test]
    fn transform_roundtrip_at_any_zoom() {
        for zoom in [0.05, 0.2, 0.5, 1.0, 3.0, 8.0] {
            let cam = Camera::new(123.0, -45.0, zoom);
            // мир целочисленный: погрешность обратного перехода ≤ ceil(zoom/2)+1 пикселя
            let tol = (zoom / 2.0).ceil() as i32 + 1;
            for (sx, sy) in [(0, 0), (100, 60), (1920, 1080)] {
                let (wx, wy) = cam.screen_to_world(sx, sy);
                let (bx, by) = cam.world_to_screen(wx, wy);
                assert!((bx - sx).abs() <= tol, "zoom {zoom}: {bx} vs {sx} (tol {tol})");
                assert!((by - sy).abs() <= tol);
            }
        }
    }

    #[test]
    fn zoom_at_keeps_world_point_under_cursor() {
        let mut cam = Camera::default();
        let (wx0, wy0) = cam.screen_to_world(300, 200);
        cam.zoom_at(300, 200, 1.7);
        let (wx1, wy1) = cam.screen_to_world(300, 200);
        assert_eq!((wx0, wy0), (wx1, wy1), "мир под курсором не должен убегать");
        // и наоборот: зум ограничен
        cam.zoom_at(0, 0, 1e6);
        assert!(cam.zoom <= ZOOM_MAX);
    }

    #[test]
    fn culling_hides_far_nodes_and_zooming_out_reveals() {
        let s = scene();
        let cam = Camera::new(0.0, 0.0, 1.0);
        let v = visible_nodes(&s, &cam, 640, 480);
        assert!(v.contains(&0) && v.contains(&1));
        assert!(!v.contains(&2), "узел на 5000,5000 не в кадре");
        // отдаляем ×100 — дальний узел появляется
        let cam_out = Camera::new(0.0, 0.0, 0.05);
        let v2 = visible_nodes(&s, &cam_out, 640, 480);
        assert_eq!(v2.len(), 3);
    }

    #[test]
    fn lod_thresholds() {
        assert_eq!(Camera::new(0.0, 0.0, 1.0).lod(), Lod::Full);
        assert_eq!(Camera::new(0.0, 0.0, 0.2).lod(), Lod::Compact);
        assert_eq!(Camera::new(0.0, 0.0, 0.1).lod(), Lod::Badge);
    }

    #[test]
    fn hit_test_is_zoom_aware_and_respects_topmost() {
        let mut s = scene();
        s.add(4, 10, 10, "ON TOP"); // перекрывает узел 0 в точке (20,15)
        let cam = Camera::new(0.0, 0.0, 2.0); // экран (40,30) = мир (20,15)
        assert_eq!(hit_test(&s, &cam, 40, 30), Some(3), "верхний узел должен выигрывать");
        // при отдалении левее — мимо всех
        assert_eq!(hit_test(&s, &cam, 5000, 5000), None);
    }

    #[test]
    fn culling_scales_to_thousand_nodes() {
        let mut s = SceneGraph::new();
        for i in 0..1000u32 {
            s.add(i, (i as i64 % 40) * 200, (i as i64 / 40) * 120, "NODE");
        }
        let cam = Camera::new(0.0, 0.0, 1.0);
        let vis = visible_nodes(&s, &cam, 1280, 720);
        assert!(!vis.is_empty());
        assert!(vis.len() < 1000, "culling обязан отсекать");
        // на весь холст — почти всё видно
        let cam_all = Camera::new(0.0, 0.0, 0.1);
        let vis_all = visible_nodes(&s, &cam_all, 1280, 720);
        assert!(vis_all.len() > vis.len());
    }
}
