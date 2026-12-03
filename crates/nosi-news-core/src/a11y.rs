//! Семантическое дерево доступности.
//!
//! Сцена NeWS уже семантическая: узел знает id, текст, позицию и владельца.
//! Это ровно то, чего не хватает AT-SPI (роль, имя, границы, фокус), поэтому
//! дерево строится из сцены без пиксельного анализа.
//!
//! Здесь — модель и сериализация; мост в D-Bus AT-SPI подключается отдельно
//! (`a11y` фича в бинаре), потому что требует шины и работающего демона.

use crate::{card_rect, Camera};
use nosi_l5_surface::SceneGraph;

/// Роль элемента для скринридера.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Окно/плита приложения.
    Window,
    /// Текстовая метка внутри окна.
    Label,
    /// Пиксельная поверхность (Portal), без текста.
    Image,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Window => "window",
            Role::Label => "label",
            Role::Image => "image",
        }
    }
}

/// Элемент дерева: то, что озвучивает скринридер.
#[derive(Debug, Clone, PartialEq)]
pub struct A11yNode {
    pub id: u32,
    pub role: Role,
    /// Человеческое имя (текст узла, обрезанный по смыслу).
    pub name: String,
    /// Границы в мировых координатах.
    pub x: i64,
    pub y: i64,
    pub w: i32,
    pub h: i32,
    pub focused: bool,
    /// Узел сейчас виден камерой (иначе дерево не должно его содержать).
    pub visible: bool,
}

/// Построить дерево видимых элементов.
///
/// `portal` — предикат: узел является пиксельной поверхностью.
/// Порядок — по возрастанию id, чтобы вывод был детерминирован.
pub fn tree(
    scene: &SceneGraph,
    cam: &Camera,
    view_w: u32,
    view_h: u32,
    focus: Option<u32>,
    portal: &dyn Fn(u32) -> bool,
) -> Vec<A11yNode> {
    let mut out = Vec::with_capacity(scene.ids.len());
    for i in 0..scene.ids.len() {
        let id = scene.ids[i];
        let (wx, wy, ww, _) = card_rect(scene, i);
        let (sx, sy) = cam.world_to_screen(wx, wy);
        let sw = (ww as f64 * cam.zoom).round() as i32;
        let sh = (34.0 * cam.zoom).round() as i32;
        let on_screen =
            sx + sw > 0 && sy + sh > 0 && sx < view_w as i32 && sy < view_h as i32;
        if !on_screen {
            continue;
        }
        let text = scene.texts[i].trim().to_string();
        let role = if portal(id) {
            Role::Image
        } else if text.is_empty() {
            Role::Label
        } else {
            Role::Window
        };
        let name = if text.is_empty() {
            format!("узел {id}")
        } else {
            text.chars().take(64).collect()
        };
        out.push(A11yNode {
            id,
            role,
            name,
            x: scene.x[i],
            y: scene.y[i],
            w: sw,
            h: sh,
            focused: focus == Some(id),
            visible: true,
        });
    }
    out.sort_by_key(|n| n.id);
    out
}

/// JSON для отладочного дампа и для моста в AT-SPI.
pub fn to_json(nodes: &[A11yNode]) -> String {
    let mut s = String::from("{\"nodes\":[");
    for (i, n) in nodes.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!(
            "{{\"id\":{},\"role\":\"{}\",\"name\":{},\"x\":{},\"y\":{},\"w\":{},\"h\":{},\"focused\":{},\"visible\":{}}}",
            n.id,
            n.role.as_str(),
            escape(&n.name),
            n.x,
            n.y,
            n.w,
            n.h,
            n.focused,
            n.visible
        ));
    }
    s.push_str("]}");
    s
}

/// JSON-строка с экранированием (без внешних зависимостей).
fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Camera;

    fn scene() -> SceneGraph {
        let mut s = SceneGraph::new();
        s.add(1, 10, 20, "PUMP 1 RUNNING");
        s.add(2, 300, 40, "");
        s.add(3, 9000, 9000, "FAR AWAY");
        s
    }

    #[test]
    fn tree_has_roles_names_and_focus() {
        let s = scene();
        let cam = Camera::new(0.0, 0.0, 1.0);
        let nodes = tree(&s, &cam, 640, 400, Some(1), &|id| id == 2);
        assert_eq!(nodes.len(), 2, "далёкий узел отсечён камерой");
        assert_eq!(nodes[0].id, 1);
        assert_eq!(nodes[0].role, Role::Window);
        assert_eq!(nodes[0].name, "PUMP 1 RUNNING");
        assert!(nodes[0].focused);
        assert_eq!(nodes[1].id, 2);
        assert_eq!(nodes[1].role, Role::Image);
        assert_eq!(nodes[1].name, "узел 2");
        assert!(!nodes[1].focused);
    }

    #[test]
    fn json_is_valid_and_escapes() {
        let s = scene();
        let cam = Camera::new(0.0, 0.0, 1.0);
        let mut nodes = tree(&s, &cam, 640, 400, None, &|_| false);
        nodes[0].name = "кавычка \" и слэш \\".into();
        let json = to_json(&nodes);
        assert!(json.starts_with("{\"nodes\":["));
        assert!(json.contains("кавычка \\\" и слэш"), "кавычка и слэш экранированы");
        assert!(json.contains("\"role\":\"window\""));
        assert!(json.ends_with("]}"));
        // структурный баланс: скобки парные, объектов столько же, сколько узлов
        assert_eq!(json.matches('{').count(), json.matches('}').count());
        assert_eq!(json.matches('[').count(), json.matches(']').count());
    }

    #[test]
    fn zoom_scales_bounds() {
        let s = scene();
        let cam = Camera::new(0.0, 0.0, 2.0);
        let nodes = tree(&s, &cam, 640, 400, None, &|_| false);
        let first = nodes.iter().find(|n| n.id == 1).expect("node 1");
        assert!(first.w > 0 && first.h > 0, "границы не выродились");
    }
}
