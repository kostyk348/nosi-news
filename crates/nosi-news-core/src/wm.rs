//! Оконный менеджер (M3): фокус, z-order, drag с троттлингом дельт, камера.
//!
//! Вся логика — детерминированная функция состояния: вход (события, часы) →
//! действия (дельта сцены для сети / движение камеры). Рендер и сеть не знают
//! ничего о внутренностях WM; тесты гоняют его headless с явными часами.

use crate::{card_rect, hit_test, Camera};
use nosi_l5_surface::SceneGraph;

/// Действие, которое WM отдаёт наружу.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Дельта сцены к отправке пирам (22 Б для позиции) — накоплена троттлингом.
    SendDelta(Vec<u8>),
    /// Переместить камеру (панорамирование фона), в пикселях экрана.
    CameraPan { dx: f64, dy: f64 },
    /// Прокрутка колесом до приложения: `> 0` — вверх.
    SendScroll { node: u32, world_x: i64, world_y: i64, notches: i16 },
    /// Приблизить/отдалить (колесо): factor > 1 — ближе.
    CameraZoom { sx: i32, sy: i32, factor: f64 },
}

/// Состояние перетаскивания/панорамирования фона.
#[derive(Debug, Clone, Copy)]
enum Grab {
    /// Тянем окно: захват запомнил смещение мировой точки от левого верхнего угла.
    Window { id: u32, dx: i64, dy: i64 },
    /// Тянем правый/нижний край окна: меняем размер от стартового.
    Resize { id: u32, start_w: i64, start_h: i64, start_sx: i32, start_sy: i32 },
    /// Тянем пустой холст (панорама камеры).
    Background { last_sx: i32, last_sy: i32 },
}

/// Троттлинг координатных дельт: локальный рендер каждый кадр, в сеть — ≤ 25 Гц.
#[derive(Debug, Default)]
pub struct DeltaAgg {
    pending: Option<(u32, i64, i64)>,
    last_ms: u64,
    /// Минимальный интервал между отправками, мс (≈25 Гц).
    pub min_interval_ms: u64,
}

impl DeltaAgg {
    pub fn new(min_interval_ms: u64) -> Self {
        Self { pending: None, last_ms: 0, min_interval_ms }
    }

    /// Копит позицию; возвращает дельту, когда истёк интервал (или None).
    fn push(&mut self, id: u32, x: i64, y: i64, now_ms: u64) -> Option<(u32, i64, i64)> {
        self.pending = Some((id, x, y));
        if now_ms.saturating_sub(self.last_ms) >= self.min_interval_ms {
            self.last_ms = now_ms;
            self.pending.take()
        } else {
            None
        }
    }

    /// Финальная фиксация (отпустили кнопку) — отдаём последнюю позицию сразу.
    fn flush(&mut self) -> Option<(u32, i64, i64)> {
        self.pending.take()
    }
}

/// Оконный менеджер: z-порядок сверху-вниз хранится как порядок вставки `z`.
#[derive(Debug, Default)]
pub struct Wm {
    /// id окон в порядке «нижний → верхний».
    pub z: Vec<u32>,
    pub focused: Option<u32>,
    grab: Option<Grab>,
    pub agg: DeltaAgg,
    /// Шаг сетки привязки в мировых пикселях (0/1 — без привязки).
    pub snap_grid: i64,
    /// Максимизированные окна: id → сохранённый rect (позиция + размер).
    pub maximized: std::collections::HashMap<u32, (i64, i64, u16, u16)>,
}

/// Полоса края окна для захвата resize, мировые пиксели.
const RESIZE_EDGE: i64 = 12;
/// Минимальный размер окна (мировые пиксели).
pub const MIN_SIZE: u16 = 64;

impl Wm {
    pub fn new() -> Self {
        Self {
            z: Vec::new(),
            focused: None,
            grab: None,
            agg: DeltaAgg::new(40),
            snap_grid: 8,
            maximized: std::collections::HashMap::new(),
        }
    }

    /// Сдвинуть окно с фокусом на `step` клеток сетки (по умолчанию 1 клетка).
    /// Работает без мыши и присылает пирам ту же дельту, что и перетаскивание.
    pub fn nudge_focused(&mut self, scene: &mut SceneGraph, dx: i8, dy: i8, step: i64) -> Option<Vec<u8>> {
        let id = self.focused.or_else(|| self.z.last().copied())?;
        let i = scene.index_of(id)?;
        let (x, y) = (scene.x[i] + dx as i64 * step, scene.y[i] + dy as i64 * step);
        scene.set_pos(id, x, y)
    }

    /// Закрыть окно с фокусом: узел уходит из сцены, фокус переходит к верхнему
    /// из оставшихся. Возвращает id закрытого окна (для журнала/протокола).
    pub fn close_focused(&mut self, scene: &mut SceneGraph) -> Option<u32> {
        let id = self.focused.or_else(|| self.z.last().copied())?;
        self.z.retain(|z| *z != id);
        self.grab = None;
        let removed = scene.remove(id);
        self.focused = self.z.last().copied();
        if removed {
            Some(id)
        } else {
            None
        }
    }

    /// Перебор окон без потери окон из обхода.
    ///
    /// `dir = 1` — нижнее окно поднимается наверх (фокус получает оно),
    /// `dir = -1` — верхнее уходит вниз, фокус получает новое верхнее.
    /// Такой поворот стопки даёт стабильный цикл через ВСЕ окна: 1→2→3→1,
    /// а не «прыжок» между двумя соседними. Возвращает id нового фокуса.
    pub fn cycle_focus(&mut self, dir: i32) -> Option<u32> {
        if self.z.is_empty() {
            return None;
        }
        if dir >= 0 {
            let id = self.z.remove(0);
            self.z.push(id);
            self.focused = Some(id);
            Some(id)
        } else {
            let top = self.z.pop().expect("стопка не пуста");
            self.z.insert(0, top);
            let id = *self.z.last().expect("стопка не пуста");
            self.focused = Some(id);
            Some(id)
        }
    }

    /// Кто под курсором — нужно для подсветки наведения в живой сессии.
    pub fn target_under(&self, scene: &SceneGraph, cam: &Camera, sx: i32, sy: i32) -> Option<u32> {
        hit_test(scene, cam, sx, sy).map(|idx| scene.ids[idx])
    }

    /// Поднять окно наверх z-порядка.
    pub fn raise(&mut self, id: u32) {
        self.z.retain(|z| *z != id);
        self.z.push(id);
    }

    /// Порядок отрисовки: сначала все, кто не в `z` (по порядку сцены),
    /// затем `z` снизу вверх — последний нарисованный = верхний.
    pub fn render_order(&self, scene: &SceneGraph) -> Vec<usize> {
        let in_z: Vec<usize> = self
            .z
            .iter()
            .filter_map(|id| scene.ids.iter().position(|n| n == id))
            .collect();
        let mut out: Vec<usize> = (0..scene.ids.len()).filter(|i| !in_z.contains(i)).collect();
        out.extend(in_z);
        out
    }

    /// Нажатие: окно — захват и фокус; пустое место — панорама фона.
    pub fn pointer_down(&mut self, scene: &SceneGraph, cam: &Camera, sx: i32, sy: i32) {
        if let Some(idx) = hit_test(scene, cam, sx, sy) {
            let id = scene.ids[idx];
            self.raise(id);
            self.focused = Some(id);
            let (wx, wy) = cam.screen_to_world(sx, sy);
            let (nx, ny, nw, nh) = card_rect(scene, idx);
            // курсор у правого/нижнего края — это resize, не перенос.
            // Мелкие карточки (авто-размер < 48 по высоте) не дают краёв:
            // у них весь клик — перенос, иначе drag по маленьким окнам ломается.
            let near_right = (nx + nw) - wx <= RESIZE_EDGE && nw >= 96 && nh >= 48;
            let near_bottom = (ny + nh) - wy <= RESIZE_EDGE && nw >= 96 && nh >= 48;
            if near_right || near_bottom {
                self.grab = Some(Grab::Resize {
                    id,
                    start_w: nw,
                    start_h: nh,
                    start_sx: sx,
                    start_sy: sy,
                });
            } else {
                self.grab = Some(Grab::Window { id, dx: wx - nx, dy: wy - ny });
            }
        } else {
            self.focused = None;
            self.grab = Some(Grab::Background { last_sx: sx, last_sy: sy });
        }
    }

    /// Движение: тянем окно (локально двигаем сцену сразу; дельта — по троттлингу)
    /// или панорамируем камеру.
    pub fn pointer_move(
        &mut self,
        scene: &mut SceneGraph,
        cam: &mut Camera,
        sx: i32,
        sy: i32,
        now_ms: u64,
    ) -> Vec<Action> {
        let mut out = Vec::new();
        match self.grab {
            Some(Grab::Window { id, dx, dy }) => {
                let (wx, wy) = cam.screen_to_world(sx, sy);
                let (nx, ny) = (wx - dx, wy - dy);
                if scene.set_pos(id, nx, ny).is_some() {
                    if let Some((id, x, y)) = self.agg.push(id, nx, ny, now_ms) {
                        if let Some(d) = scene.set_pos(id, x, y) {
                            out.push(Action::SendDelta(d));
                        } else {
                            // позиция уже выставлена — строим дельту ещё раз без изменения
                            if let Some(d2) = scene.set_pos(id, x, y) {
                                out.push(Action::SendDelta(d2));
                            }
                        }
                    }
                }
            }
            Some(Grab::Resize { id, start_w, start_h, start_sx, start_sy }) => {
                // мировой дельта курсора от старта resize (с учётом зума камеры)
                let dw = ((sx - start_sx) as f64 / cam.zoom).round() as i64;
                let dh = ((sy - start_sy) as f64 / cam.zoom).round() as i64;
                let nw = (start_w + dw).clamp(MIN_SIZE as i64, 16_384) as u16;
                let nh = (start_h + dh).clamp(22, 16_384) as u16;
                if let Some(d) = scene.set_size(id, nw, nh) {
                    out.push(Action::SendDelta(d));
                }
            }
            Some(Grab::Background { last_sx, last_sy }) => {
                let (dx, dy) = ((sx - last_sx) as f64, (sy - last_sy) as f64);
                if dx != 0.0 || dy != 0.0 {
                    cam.pan(dx, dy);
                    out.push(Action::CameraPan { dx, dy });
                }
                self.grab = Some(Grab::Background { last_sx: sx, last_sy: sy });
            }
            None => {}
        }
        out
    }

    /// Отпускание: финальная фиксация позиции — дельта уходит ВСЕГДА,
    /// даже если троттлинг уже отправил промежуточную (сеть обязана увидеть финал).
    pub fn pointer_up(&mut self, scene: &mut SceneGraph) -> Vec<Action> {
        let mut out = Vec::new();
        if let Some(Grab::Window { id, .. }) = self.grab {
            self.agg.flush(); // промежуточный pending не нужен — отдадим актуальный
            if let Some(i) = scene.index_of(id) {
                // Привязка к сетке на отпускании: тот же расчёт, что в предпросмотре
                // (render::snap_to_grid), иначе рамка-подсказка врала бы.
                let (x, y) = crate::snap_to_grid(scene.x[i], scene.y[i], self.snap_grid);
                scene.x[i] = x;
                scene.y[i] = y;
                if let Some(d) = scene.set_pos(id, x, y) {
                    out.push(Action::SendDelta(d));
                }
            }
        }
        self.grab = None;
        out
    }

    /// Клавиатурный resize окна с фокусом: grow по шагу сетки.
    /// Работает и с авто-карточками (размер берётся из card_rect).
    pub fn resize_focused(&mut self, scene: &mut SceneGraph, dx: i8, dy: i8, step: i64) -> Vec<Action> {
        let Some(id) = self.focused else { return Vec::new() };
        let Some(i) = scene.index_of(id) else { return Vec::new() };
        let (cur_w, cur_h) = {
            let (ow, oh) = scene.sizes(i);
            if ow > 0 && oh > 0 {
                (ow as i64, oh as i64)
            } else {
                let (_, _, w, h) = card_rect(scene, i);
                (w, h)
            }
        };
        let nw = (cur_w + dx as i64 * step).clamp(MIN_SIZE as i64, 16_384) as u16;
        let nh = (cur_h + dy as i64 * step).clamp(22, 16_384) as u16;
        // resize снимает максимизацию: у окна снова свой размер
        self.maximized.remove(&id);
        let mut out = Vec::new();
        if let Some(d) = scene.set_size(id, nw, nh) {
            out.push(Action::SendDelta(d));
        }
        out
    }

    /// Toggle максимизации окна `id`: полный прямоугольник видимого мира ↔ назад.
    /// Возвращает дельты (позиция + размер). Реплики видят то же самое.
    pub fn maximize_node(&mut self, scene: &mut SceneGraph, id: u32, cam: &Camera, sw: u32, sh: u32) -> Vec<Action> {
        let Some(i) = scene.index_of(id) else { return Vec::new() };
        let mut out = Vec::new();
        if let Some((ox, oy, ow, oh)) = self.maximized.remove(&id) {
            // восстановить прежний rect
            if let Some(d) = scene.set_pos(id, ox, oy) {
                out.push(Action::SendDelta(d));
            }
            if let Some(d) = scene.set_size(id, ow, oh) {
                out.push(Action::SendDelta(d));
            }
        } else {
            let (x0, y0, wx1, wy1) = cam.visible_world(sw, sh);
            let ww = (wx1 - x0).clamp(64, 16_384) as u16;
            let wh = (wy1 - y0).clamp(22, 16_384) as u16;
            let (nx, ny, _, _) = card_rect(scene, i);
            self.maximized.insert(id, (nx, ny, scene.w[i], scene.h[i]));
            if let Some(d) = scene.set_pos(id, x0, y0) {
                out.push(Action::SendDelta(d));
            }
            if let Some(d) = scene.set_size(id, ww, wh) {
                out.push(Action::SendDelta(d));
            }
        }
        out
    }

    /// Toggle максимизации окна с фокусом.
    pub fn maximize_focused(&mut self, scene: &mut SceneGraph, cam: &Camera, sw: u32, sh: u32) -> Vec<Action> {
        match self.focused {
            Some(id) => self.maximize_node(scene, id, cam, sw, sh),
            None => Vec::new(),
        }
    }

    /// Колесо мыши: зум вокруг курсора (камера — локально, сеть не участвует).
    pub fn wheel(&mut self, cam: &mut Camera, sx: i32, sy: i32, notches: f64) -> Vec<Action> {
        let factor = 1.15f64.powf(notches);
        cam.zoom_at(sx, sy, factor);
        vec![Action::CameraZoom { sx, sy, factor }]
    }

    /// Колесо с маршрутизацией: над окном и без Ctrl — прокрутка приложению,
    /// иначе (или с Ctrl) — зум мира. Так ожидают люди: колесо листает то, на что
    /// смотрят, а масштаб — осознанное действие.
    pub fn wheel_routed(
        &mut self,
        scene: &SceneGraph,
        cam: &mut Camera,
        sx: i32,
        sy: i32,
        notches: f64,
        ctrl: bool,
        app_attached: bool,
    ) -> Vec<Action> {
        // Если приложение не подключено, листать некому — колесо остаётся зумом.
        if !ctrl && app_attached {
            if let Some(node) = self.target_under(scene, cam, sx, sy) {
                let (wx, wy) = cam.screen_to_world(sx, sy);
                let n = notches.round().clamp(-128.0, 127.0) as i16;
                return vec![Action::SendScroll { node, world_x: wx, world_y: wy, notches: n }];
            }
        }
        self.wheel(cam, sx, sy, notches)
    }

    pub fn is_grabbing_window(&self) -> bool {
        matches!(self.grab, Some(Grab::Window { .. }))
    }

    /// Какое окно тащим прямо сейчас — для тени и предпросмотра привязки.
    pub fn dragged(&self) -> Option<u32> {
        match self.grab {
            Some(Grab::Window { id, .. }) => Some(id),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn keyboard_resize_grows_and_shrinks() {
        let mut wm = Wm::new();
        let mut scene = SceneGraph::new();
        let id = 1;
        scene.add(id, 0, 0, "W");
        wm.focused = Some(id);
        wm.z = vec![id];
        let d = scene.set_size(id, 400, 300).unwrap();
        scene.apply_delta(&d).unwrap();
        let acts = wm.resize_focused(&mut scene, 1, 0, 64);
        assert_eq!(acts.len(), 1, "resize уходит дельтой");
        assert_eq!((scene.w[0], scene.h[0]), (464, 300));
        let d = scene.set_size(id, 70, 40).unwrap();
        scene.apply_delta(&d).unwrap();
        let _ = wm.resize_focused(&mut scene, -1, 0, 64);
        assert_eq!(scene.w[0], 64, "минимальный размер держится");
    }

    #[test]
    fn maximize_toggles_to_viewport_and_back() {
        let mut wm = Wm::new();
        let mut scene = SceneGraph::new();
        let id = 1;
        scene.add(id, 500, 500, "W");
        let d = scene.set_size(id, 300, 200).unwrap();
        scene.apply_delta(&d).unwrap();
        wm.focused = Some(id);
        wm.z = vec![id];
        let mut cam = Camera::new(0.0, 0.0, 1.0);
        let acts = wm.maximize_focused(&mut scene, &cam, 1280, 720);
        assert_eq!(acts.len(), 2, "позиция + размер");
        assert_eq!(scene.x[0], 0);
        assert_eq!((scene.w[0], scene.h[0]), (1280, 720));
        assert!(wm.maximized.contains_key(&id));
        let acts = wm.maximize_focused(&mut scene, &cam, 1280, 720);
        assert_eq!(acts.len(), 2);
        assert_eq!((scene.x[0], scene.y[0]), (500, 500), "прежний rect вернулся");
        assert_eq!((scene.w[0], scene.h[0]), (300, 200));
        assert!(!wm.maximized.contains_key(&id));
        let _ = &mut cam;
    }

    #[test]
    fn edge_drag_resizes_window() {
        let mut wm = Wm::new();
        let mut scene = SceneGraph::new();
        let id = 1;
        scene.add(id, 100, 100, "ОКНО");
        // окно с явным размером (как у Wayland-клиента): у него есть края
        let d = scene.set_size(id, 800, 600).unwrap();
        scene.apply_delta(&d).unwrap();
        wm.z = vec![id];
        let mut cam = Camera::new(0.0, 0.0, 1.0);
        let (nx, ny, nw, nh) = card_rect(&scene, 0);
        let (sx, sy) = cam.world_to_screen(nx + nw - 2, ny + nh / 2);
        wm.pointer_down(&scene, &cam, sx, sy);
        let acts = wm.pointer_move(&mut scene, &mut cam, sx + 100, sy, 0);
        assert!(
            acts.iter().any(|a| matches!(a, Action::SendDelta(_))),
            "resize уходит дельтой размера"
        );
        let (_, _, w2, _) = card_rect(&scene, 0);
        assert!((w2 - nw - 100).abs() <= 2, "край тащится: {} → {}", nw, w2);
    }
    use super::*;
    use nosi_l5_surface::SceneGraph;

    fn scene() -> SceneGraph {
        let mut s = SceneGraph::new();
        s.add(1, 20, 60, "PUMP 1  RUNNING"); // ~ 15 симв * 6 + 18 = 108 шир, 22 выс
        s.add(2, 20, 94, "PRESSURE 4.6 BAR");
        s.add(9, 420, 60, "NODE 3 ONLINE");
        s
    }

    #[test]
    fn wheel_over_a_window_scrolls_it_and_ctrl_wheel_zooms() {
        let cam = Camera::default();
        let s = scene();
        let mut wm = Wm::new();
        let mut cam = cam;

        // (20..128 x, 60..82 y) — окно 1
        let acts = wm.wheel_routed(&s, &mut cam, 40, 70, -2.0, false, true);
        match acts.as_slice() {
            [Action::SendScroll { node, notches, .. }] => {
                assert_eq!(*node, 1, "прокрутка ушла не тому окну");
                assert_eq!(*notches, -2);
            }
            other => panic!("ожидали SendScroll, получили {other:?}"),
        }

        // тот же жест с Ctrl — масштаб мира
        let zoom0 = cam.zoom;
        let acts = wm.wheel_routed(&s, &mut cam, 40, 70, -2.0, true, true);
        assert!(matches!(acts.as_slice(), [Action::CameraZoom { .. }]), "Ctrl+колесо — зум");
        assert!(cam.zoom < zoom0, "колесо вниз с Ctrl отдаляет");

        // над пустым местом — тоже зум
        let acts = wm.wheel_routed(&s, &mut cam, 4000, 4000, 1.0, false, true);
        assert!(matches!(acts.as_slice(), [Action::CameraZoom { .. }]));

        // приложение не подключено — листать некому, работает зум (поведение
        // не хуже прежнего, а не «колесо в пустоту»)
        let acts = wm.wheel_routed(&s, &mut cam, 40, 70, -2.0, false, false);
        assert!(
            matches!(acts.as_slice(), [Action::CameraZoom { .. }]),
            "без подключённого приложения колесо обязано масштабировать"
        );
    }

    #[test]
    fn nudge_moves_the_focused_window_by_a_grid_step() {
        let mut s = scene();
        let mut wm = Wm::new();
        wm.z = vec![1, 2];
        wm.focused = Some(2);
        let i = s.index_of(2).unwrap();
        let (x0, y0) = (s.x[i], s.y[i]);

        let delta = wm.nudge_focused(&mut s, 1, 0, 8).expect("дельта для пиров");
        assert_eq!((s.x[i], s.y[i]), (x0 + 8, y0), "сдвиг вправо на клетку");
        assert_eq!(delta.len(), 22, "дельта позиции — 22 байта");

        wm.nudge_focused(&mut s, 0, -1, 8);
        assert_eq!((s.x[i], s.y[i]), (x0 + 8, y0 - 8), "сдвиг вверх на клетку");

        // без фокуса — двигаем верхнее окно из стопки
        wm.focused = None;
        assert!(wm.nudge_focused(&mut s, -1, 0, 8).is_some());

        // пусто — None, без паники
        let mut empty = Wm::new();
        let mut s2 = scene();
        assert!(empty.nudge_focused(&mut s2, 1, 1, 8).is_none());
    }

    #[test]
    fn closing_the_focused_window_removes_it_and_moves_focus() {
        let mut s = scene();
        let mut wm = Wm::new();
        wm.z = vec![1, 2, 9];
        wm.focused = Some(9);

        let closed = wm.close_focused(&mut s);
        assert_eq!(closed, Some(9), "закрылось окно с фокусом");
        assert!(s.index_of(9).is_none(), "узла 9 в сцене больше нет");
        assert_eq!(wm.z, vec![1, 2]);
        assert_eq!(wm.focused, Some(2), "фокус ушёл к верхнему из оставшихся");

        // закрываем до конца: последнее окно закрывается, фокус обнуляется
        let mut s2 = scene();
        let mut wm2 = Wm::new();
        wm2.z = vec![1];
        wm2.focused = Some(1);
        assert_eq!(wm2.close_focused(&mut s2), Some(1));
        assert_eq!(wm2.focused, None);

        // закрывать нечего — None, без паники
        let mut s3 = scene();
        assert_eq!(wm2.close_focused(&mut s3), None);
    }

    #[test]
    fn focus_cycles_through_every_window_and_wraps() {
        let mut wm = Wm::new();
        wm.z = vec![1, 2, 3]; // снизу вверх: 1, 2, 3 (верхнее — 3)
        wm.focused = Some(3);

        // вперёд: нижнее окно поднимается наверх — обход всех окон по кругу
        assert_eq!(wm.cycle_focus(1), Some(1));
        assert_eq!(wm.z, vec![2, 3, 1], "нижнее ушло наверх");
        assert_eq!(wm.cycle_focus(1), Some(2));
        assert_eq!(wm.cycle_focus(1), Some(3), "обход замкнулся на третьем");
        assert_eq!(wm.z, vec![1, 2, 3], "стопка вернулась в исходный порядок");

        // назад: верхнее уходит вниз, фокус — новое верхнее (2)
        assert_eq!(wm.cycle_focus(-1), Some(2));
        assert_eq!(wm.z, vec![3, 1, 2]);

        let mut empty = Wm::new();
        assert_eq!(empty.cycle_focus(1), None, "пустая стопка не падает");
    }

    #[test]
    fn focus_cycle_starts_from_the_top_when_nothing_is_focused() {
        let mut wm = Wm::new();
        wm.z = vec![7, 8, 9];
        assert_eq!(wm.cycle_focus(1), Some(7), "без фокуса поднимаем нижнее");
        let mut wm2 = Wm::new();
        wm2.z = vec![7, 8, 9];
        assert_eq!(wm2.cycle_focus(-1), Some(8), "назад — новое верхнее");
    }

    #[test]
    fn drag_is_visible_to_the_ui_and_snaps_on_release() {
        use crate::{Camera, snap_to_grid};
        let mut cam = Camera::default();
        let mut s = scene();
        let mut wm = Wm::new();

        assert_eq!(wm.dragged(), None, "до захвата ничего не тащим");
        // Клик по окну PUMP 1 (мировые 20..128 x, 60..82 y) — экранные координаты
        // при zoom 1 и нулевой панораме совпадают с мировыми.
        wm.pointer_down(&s, &cam, 40, 70);
        assert_eq!(wm.dragged(), Some(1), "после клика тащим окно 1");

        // Тянем в мировую точку, не кратную шагу сетки.
        let _ = wm.pointer_move(&mut s, &mut cam, 133, 111, 100);
        let idx = s.index_of(1).expect("окно 1 в сцене");
        let (x, y) = (s.x[idx], s.y[idx]);
        assert!((x % 8 != 0) || (y % 8 != 0), "для теста нужна позиция вне сетки, получили ({x},{y})");

        let _ = wm.pointer_up(&mut s);
        assert_eq!(wm.dragged(), None, "после отпускания ничего не тащим");
        let (sx, sy) = snap_to_grid(x, y, wm.snap_grid);
        assert_eq!((s.x[idx], s.y[idx]), (sx, sy), "окно не привязалось к сетке");
        // и позиция действительно лежит на сетке
        assert_eq!(s.x[idx] % wm.snap_grid, 0);
        assert_eq!(s.y[idx] % wm.snap_grid, 0);
    }

    #[test]
    fn snap_can_be_disabled() {
        use crate::snap_to_grid;
        assert_eq!(snap_to_grid(13, -7, 0), (13, -7), "grid 0 — без привязки");
        assert_eq!(snap_to_grid(13, -7, 1), (13, -7), "grid 1 — без привязки");
        assert_eq!(snap_to_grid(13, -7, 8), (16, -8), "grid 8 — к ближайшему узлу");
    }

    /// Утилита: применить дельту к сцене-клону (как приёмник) и вернуть позицию.
    fn pos_of(s: &SceneGraph, id: u32) -> (i64, i64) {
        let i = s.index_of(id).unwrap();
        (s.x[i], s.y[i])
    }

    #[test]
    fn drag_moves_window_and_flushes_final_delta() {
        let mut s = scene();
        let mut cam = Camera::default();
        let mut wm = Wm::new();
        // хватаем за центр карточки 1: мир (40,70) → экран при zoom 1
        wm.pointer_down(&s, &cam, 40, 70);
        assert_eq!(wm.focused, Some(1));
        assert!(wm.is_grabbing_window());
        // тащим на +120,+70 пикселей
        let acts = wm.pointer_move(&mut s, &mut cam, 160, 140, 100);
        // прошло 100 мс > 40 — дельта ушла сразу
        assert!(!acts.is_empty());
        let mut receiver = scene();
        for a in &acts {
            if let Action::SendDelta(d) = a {
                receiver.apply_delta(d).unwrap();
            }
        }
        assert_eq!(pos_of(&s, 1), (140, 130), "локальная сцена подвинулась");
        assert_eq!(pos_of(&receiver, 1), (140, 130), "дельта доехала до приёмника");
        // отпускаем — финальная фиксация
        let up = wm.pointer_up(&mut s);
        assert!(up.iter().any(|a| matches!(a, Action::SendDelta(_))));
    }

    #[test]
    fn delta_throttle_is_25hz_and_final_flush_wins() {
        let mut s = scene();
        let mut cam = Camera::default();
        let mut wm = Wm::new();
        wm.pointer_down(&s, &cam, 40, 70);
        // 200 кадров по 10 мс (как 100 Гц локального рендера)
        let mut sent = 0;
        for frame in 1..=200u64 {
            let acts = wm.pointer_move(&mut s, &mut cam, 40 + frame as i32, 70, frame * 10);
            sent += acts.iter().filter(|a| matches!(a, Action::SendDelta(_))).count();
        }
        // 2000 мс / 40 мс = 50 ожидаемых отправок (допуск ±2)
        assert!((48..=52).contains(&sent), "троттлинг: {sent} за 2 с");
        // финальная позиция всё равно уходит на отпускании
        let up = wm.pointer_up(&mut s);
        let mut last = None;
        for a in &up {
            if let Action::SendDelta(d) = a {
                last = Some(d.clone());
            }
        }
        let mut r = scene();
        r.apply_delta(&last.expect("финальная дельта обязана уйти")).unwrap();
        assert_eq!(pos_of(&r, 1), pos_of(&s, 1));
    }

    #[test]
    fn click_raises_and_focus_ring_target() {
        let mut s = scene();
        // перекрытие: узел C поверх A в точке (70,70)
        s.add(77, 30, 62, "ON TOP");
        let cam = Camera::default();
        let mut wm = Wm::new();
        wm.pointer_down(&s, &cam, 70, 72);
        assert_eq!(wm.focused, Some(77), "верхний перекрывающий узел");
        wm.pointer_up(&mut s);
        // клик по окну 2 (y=94..116, вне перекрытия) — фокус на нём, он поднят
        wm.pointer_down(&s, &cam, 40, 100);
        assert_eq!(wm.focused, Some(2));
        assert_eq!(wm.z.last(), Some(&2));
        let order = wm.render_order(&s);
        let w2_pos = order.iter().position(|i| s.ids[*i] == 2).unwrap();
        let on_top_pos = order.iter().position(|i| s.ids[*i] == 77).unwrap();
        assert!(w2_pos > on_top_pos, "после raise окно 2 рисуется поверх");
    }

    #[test]
    fn background_drag_pans_camera_and_wheel_zooms_at_cursor() {
        let mut scene = scene();
        let mut cam = Camera::default();
        let mut wm = Wm::new();
        // пустое место — панорама
        wm.pointer_down(&scene, &cam, 600, 300);
        let acts = wm.pointer_move(&mut scene, &mut cam, 560, 300, 10);
        assert!(acts.iter().any(|a| matches!(a, Action::CameraPan { dx, .. } if *dx == -40.0)));
        assert!(cam.offset_x > 0.0, "мир сдвинулся вправо");
        let (wx, wy) = cam.screen_to_world(300, 200);
        wm.wheel(&mut cam, 300, 200, 1.0);
        let (wx2, wy2) = cam.screen_to_world(300, 200);
        assert_eq!((wx, wy), (wx2, wy2), "зум держит точку под курсором");
        assert!(cam.zoom > 1.0);
    }
}
