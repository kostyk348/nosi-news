//! Мультимониторная модель: выходы (мониторы/CRTC) как прямоугольники в мире.
//!
//! Это та часть, которая не зависит от ОС: где стоят экраны, какой у них
//! масштаб, какой из них показывает точку, какие узлы видит каждый выход.
//! Linux-бэкенд (DRM) и Windows-бэкенд (окно) только сообщают размеры.

use crate::{visible_nodes, Camera, Lod};

/// Один выход: экран в мировых координатах.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub id: u32,
    /// Левый верхний угол экрана в мире.
    pub x: i64,
    pub y: i64,
    pub width: u32,
    pub height: u32,
    /// HiDPI: 1.0 = обычный, 2.0 = retina.
    pub scale: f64,
    /// Если задан — экран физически у другого узла N-OSI: мы видим его мир
    /// по реплицированной сцене (дельты), а не по локальному DRM.
    pub remote: Option<String>,
}

impl Output {
    pub fn new(id: u32, x: i64, y: i64, width: u32, height: u32) -> Self {
        Self { id, x, y, width, height, scale: 1.0, remote: None }
    }

    pub fn with_scale(mut self, scale: f64) -> Self {
        self.scale = scale.max(0.5);
        self
    }

    /// Экран, физически подключённый к другому узлу: его картинка приходит
    /// репликацией сцены, а не местным DRM-выходом.
    pub fn remote(mut self, node: &str) -> Self {
        self.remote = Some(node.to_string());
        self
    }

    pub fn is_remote(&self) -> bool {
        self.remote.is_some()
    }

    pub fn contains(&self, wx: i64, wy: i64) -> bool {
        wx >= self.x
            && wy >= self.y
            && wx < self.x + self.width as i64
            && wy < self.y + self.height as i64
    }

    /// Логический (для UI) размер с учётом масштаба.
    pub fn logical_size(&self) -> (u32, u32) {
        (
            (self.width as f64 / self.scale).round() as u32,
            (self.height as f64 / self.scale).round() as u32,
        )
    }
}

/// Раскладка экранов.
#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub outputs: Vec<Output>,
}

impl Layout {
    pub fn single(width: u32, height: u32) -> Self {
        Self { outputs: vec![Output::new(0, 0, 0, width, height)] }
    }

    pub fn add(&mut self, out: Output) {
        self.outputs.push(out);
    }

    /// Выход, который показывает мировую точку (первый по порядку).
    pub fn output_at(&self, wx: i64, wy: i64) -> Option<&Output> {
        self.outputs.iter().find(|o| o.contains(wx, wy))
    }

    /// Камера для конкретного выхода: та же трансформация, но со сдвигом
    /// в локальные координаты этого экрана.
    pub fn camera_for(&self, id: u32, base: &Camera) -> Option<Camera> {
        let o = self.outputs.iter().find(|o| o.id == id)?;
        // экран смотрит на мир: мир → экран = (world - offset) * zoom - output_origin
        let mut cam = *base;
        cam.offset_x += o.x as f64;
        cam.offset_y += o.y as f64;
        Some(cam)
    }

    /// Сколько узлов видит каждый выход (для диагностики/HUD).
    pub fn visibility(&self, scene: &nosi_l5_surface::SceneGraph, base: &Camera) -> Vec<(u32, usize)> {
        let mut out = Vec::new();
        for o in &self.outputs {
            if let Some(mut cam) = self.camera_for(o.id, base) {
                let n = visible_nodes(scene, &cam, o.width, o.height).len();
                out.push((o.id, n));
                let _ = &mut cam;
            }
        }
        out
    }

    /// Общая граница всех экранов (для миникарты).
    pub fn bounds(&self) -> Option<(i64, i64, i64, i64)> {
        let first = self.outputs.first()?;
        let (mut x0, mut y0) = (first.x, first.y);
        let (mut x1, mut y1) = (first.x + first.width as i64, first.y + first.height as i64);
        for o in &self.outputs[1..] {
            x0 = x0.min(o.x);
            y0 = y0.min(o.y);
            x1 = x1.max(o.x + o.width as i64);
            y1 = y1.max(o.y + o.height as i64);
        }
        Some((x0, y0, x1, y1))
    }

    /// Общий LOD по масштабу (на всех выходах одинаковый zoom).
    pub fn lod(&self, base: &Camera) -> Lod {
        base.lod()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nosi_l5_surface::SceneGraph;

    fn two_screens() -> Layout {
        let mut l = Layout::single(1920, 1080);
        l.add(Output::new(1, 1920, 0, 1280, 1024));
        l
    }

    #[test]
    fn point_maps_to_expected_output() {
        let l = two_screens();
        assert_eq!(l.output_at(100, 100).map(|o| o.id), Some(0));
        assert_eq!(l.output_at(1920, 500).map(|o| o.id), Some(1));
        assert_eq!(l.output_at(5000, 500), None, "за пределами всех экранов");
        // граница: 1919 — ещё первый, 1920 — уже второй
        assert_eq!(l.output_at(1919, 0).map(|o| o.id), Some(0));
        assert_eq!(l.output_at(1920, 0).map(|o| o.id), Some(1));
    }

    #[test]
    fn bounds_cover_all_outputs() {
        let l = two_screens();
        assert_eq!(l.bounds(), Some((0, 0, 1920 + 1280, 1080)));
    }

    #[test]
    fn remote_outputs_are_marked() {
        let mut l = Layout::single(1280, 720);
        l.add(Output::new(2, 1280, 0, 1920, 1080).remote("node-b"));
        let remote: Vec<_> = l.outputs.iter().filter(|o| o.is_remote()).map(|o| o.id).collect();
        assert_eq!(remote, vec![2]);
        assert_eq!(l.outputs[1].remote.as_deref(), Some("node-b"));
        assert!(!l.outputs[0].is_remote());
    }

    #[test]
    fn hidpi_logical_size() {
        let o = Output::new(0, 0, 0, 3840, 2160).with_scale(2.0);
        assert_eq!(o.logical_size(), (1920, 1080));
    }

    #[test]
    fn camera_for_output_shifts_into_local_space() {
        let l = two_screens();
        let base = Camera::new(0.0, 0.0, 1.0);
        let c0 = l.camera_for(0, &base).unwrap();
        let c1 = l.camera_for(1, &base).unwrap();
        // точка мира (1920, 100) на втором экране должна быть в его локальном x≈0
        let (sx, _) = c1.world_to_screen(1920, 100);
        assert!(sx.abs() <= 1, "локальный x второго экрана: {sx}");
        // на первом экране та же точка — за правой границей
        let (sx0, _) = c0.world_to_screen(1920, 100);
        assert_eq!(sx0, 1920);
    }

    #[test]
    fn visibility_counts_differ_per_output() {
        let mut scene = SceneGraph::new();
        scene.add(1, 10, 10, "A");
        scene.add(2, 1950, 10, "B"); // только на втором экране
        let l = two_screens();
        let base = Camera::new(0.0, 0.0, 1.0);
        let vis = l.visibility(&scene, &base);
        assert_eq!(vis.len(), 2);
        assert_eq!(vis[0].1, 1, "на первом экране один узел");
        assert_eq!(vis[1].1, 1, "на втором — тоже один (свой)");
    }
}
