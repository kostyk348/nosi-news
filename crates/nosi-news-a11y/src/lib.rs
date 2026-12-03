//! Мост доступности: интерфейс `org.a11y.atspi.Accessible` на сессионной шине.
//!
//! Что делаем: сцена NeWS семантическая, поэтому дерево (`core::a11y`) один в один
//! ложится в AT-SPI — роль, имя, фокус, границы. Сервис публикует корневой объект
//! и по объекту на узел, отвечает на методы `GetChildren`, `GetRoleName`,
//! `GetChildCount`, свойства `Name`/`ChildCount`.
//!
//! Чего пока нет: регистрации в `at-spi2-registryd` (`RegisterApplication`) и
//! событий (`StateChanged`, `Focus`). Пока это «пассивное» дерево: клиент,
//! знающий имя шины, читает его. Регистрация — следующий шаг, она требует
//! живого registryd, а не только сессионной шины.

use std::sync::{Arc, Mutex};

use nosi_news_core::a11y::{A11yNode, Role};
use zbus::zvariant::OwnedObjectPath;

/// Имя, под которым сервис просит шину.
pub const BUS_NAME: &str = "org.nosi.news.a11y";
/// Корневой объект.
pub const ROOT_PATH: &str = "/org/a11y/atspi/accessible/root";

/// Узел в терминах AT-SPI.
#[derive(Debug, Clone)]
pub struct Item {
    pub id: u32,
    pub role: String,
    pub name: String,
    pub focused: bool,
}

impl From<&A11yNode> for Item {
    fn from(n: &A11yNode) -> Self {
        Item {
            id: n.id,
            role: n.role.as_str().to_string(),
            name: n.name.clone(),
            focused: n.focused,
        }
    }
}

fn role_name(role: &str) -> String {
    match role {
        "window" => "frame",
        "label" => "label",
        "image" => "image",
        other => other,
    }
    .to_string()
}

/// Корневой объект дерева: список детей + их имена.
#[derive(Clone)]
pub struct A11y {
    items: Arc<Mutex<Vec<Item>>>,
}

impl A11y {
    pub fn new(mut items: Vec<Item>) -> Self {
        items.sort_by_key(|i| i.id);
        Self { items: Arc::new(Mutex::new(items)) }
    }

    pub fn snapshot(&self) -> Vec<Item> {
        self.items.lock().map(|v| v.clone()).unwrap_or_default()
    }

    pub fn child_path(id: u32) -> String {
        format!("/org/a11y/atspi/accessible/{id}")
    }
}

#[zbus::interface(name = "org.a11y.atspi.Accessible")]
impl A11y {
    /// AT-SPI: число детей.
    fn get_child_count(&self) -> u32 {
        self.snapshot().len() as u32
    }

    /// AT-SPI: роль корня.
    fn get_role_name(&self) -> String {
        "desktop frame".to_string()
    }

    /// AT-SPI: дети в виде пар (имя шины, путь объекта).
    fn get_children(&self) -> Vec<(String, OwnedObjectPath)> {
        self.snapshot()
            .into_iter()
            .map(|it| {
                (
                    BUS_NAME.to_string(),
                    OwnedObjectPath::try_from(A11y::child_path(it.id))
                        .unwrap_or_else(|_| OwnedObjectPath::try_from(ROOT_PATH).expect("root path")),
                )
            })
            .collect()
    }

    /// Расширение для отладки: дерево целиком, без похода по детям.
    fn describe(&self) -> String {
        self.snapshot()
            .iter()
            .map(|it| format!("{}:{} {}", it.id, it.role, it.name))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[zbus(property)]
    fn name(&self) -> String {
        "NeWS desktop".to_string()
    }

    #[zbus(property)]
    fn child_count(&self) -> u32 {
        self.get_child_count()
    }
}

/// Дочерний объект: конкретный узел сцены.
#[derive(Clone)]
pub struct Node {
    pub item: Item,
}

impl Node {
    pub fn new(item: Item) -> Self {
        Self { item }
    }
}

#[zbus::interface(name = "org.a11y.atspi.Accessible")]
impl Node {
    fn get_child_count(&self) -> u32 {
        0
    }

    fn get_role_name(&self) -> String {
        role_name(&self.item.role)
    }

    fn get_children(&self) -> Vec<(String, OwnedObjectPath)> {
        Vec::new()
    }

    fn get_name(&self) -> String {
        self.item.name.clone()
    }

    #[zbus(property)]
    fn name(&self) -> String {
        self.item.name.clone()
    }

    #[zbus(property, name = "Focused")]
    fn focused(&self) -> bool {
        self.item.focused
    }

    #[zbus(property)]
    fn child_count(&self) -> u32 {
        0
    }
}

/// Опубликовать дерево на шине. Блокирует поток — вызывать в фоновом.
pub fn serve(items: Vec<Item>) -> Result<zbus::blocking::Connection, String> {
    let a11y = A11y::new(items.clone());
    let conn = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
    conn.request_name(BUS_NAME).map_err(|e| e.to_string())?;
    let root = conn
        .object_server()
        .at(ROOT_PATH, a11y)
        .map_err(|e| e.to_string())?;
    let _ = root;
    for it in items {
        let path = A11y::child_path(it.id);
        conn.object_server()
            .at(path.as_str(), Node::new(it))
            .map_err(|e| e.to_string())?;
    }
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_are_sorted_and_named() {
        let a = A11y::new(vec![
            Item { id: 7, role: "window".into(), name: "B".into(), focused: false },
            Item { id: 2, role: "image".into(), name: "A".into(), focused: true },
        ]);
        let s = a.snapshot();
        assert_eq!(s.iter().map(|i| i.id).collect::<Vec<_>>(), vec![2, 7]);
        assert_eq!(a.get_child_count(), 2);
        assert_eq!(a.get_children().len(), 2);
        assert_eq!(a.get_children()[0].1.as_str(), "/org/a11y/atspi/accessible/2");
        assert_eq!(role_name("window"), "frame");
        assert_eq!(role_name("label"), "label");
        assert!(a.describe().contains("2:image A"));
    }

    #[test]
    fn node_reports_role_name_and_focus() {
        let n = Node::new(Item { id: 3, role: "window".into(), name: "PUMP".into(), focused: true });
        assert_eq!(n.get_role_name(), "frame");
        assert_eq!(n.get_name(), "PUMP");
        assert!(n.focused());
        assert_eq!(n.get_child_count(), 0);
    }
}
