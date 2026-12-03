//! E2E: интерфейс `org.a11y.atspi.Accessible` реально живёт на сессионной шине.
//!
//! Проверяем то, что увидит клиент доступности: роль корня, число детей,
//! имена и роль узла. Запуск в CI — под `dbus-run-session`, локально без шины
//! тест честно пропускается с сообщением.

#![cfg(target_os = "linux")]

use std::time::{Duration, Instant};

use nosi_news_a11y::{serve, Item, BUS_NAME, ROOT_PATH};

fn session_bus() -> Option<zbus::blocking::Connection> {
    zbus::blocking::Connection::session().ok()
}

#[test]
fn accessible_tree_is_visible_on_session_bus() {
    if session_bus().is_none() {
        eprintln!("SKIP: сессионная шина D-Bus недоступна (нужен dbus-run-session)");
        return;
    }

    let items = vec![
        Item { id: 7, role: "label".into(), name: "SECOND".into(), focused: false },
        Item { id: 2, role: "window".into(), name: "PUMP 1".into(), focused: true },
    ];

    // сервис живёт в фоне столько, сколько живёт процесс теста
    std::thread::spawn(move || {
        let _conn = serve(items).expect("публикация дерева");
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    });

    let conn = session_bus().expect("шина");
    // ждём, пока имя появится на шине
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut role = String::new();
    while Instant::now() < deadline {
        let r = conn.call_method(
            Some(BUS_NAME),
            ROOT_PATH,
            Some("org.a11y.atspi.Accessible"),
            "GetRoleName",
            &(),
        );
        if let Ok(reply) = r {
            role = reply.body().deserialize::<String>().unwrap_or_default();
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(role, "desktop frame", "корень отвечает ролью");

    let reply = conn
        .call_method(Some(BUS_NAME), ROOT_PATH, Some("org.a11y.atspi.Accessible"), "GetChildCount", &())
        .expect("GetChildCount");
    let count: u32 = reply.body().deserialize().expect("u32");
    assert_eq!(count, 2, "оба узла опубликованы");

    // имя ребёнка — через объект узла
    let reply = conn
        .call_method(
            Some(BUS_NAME),
            "/org/a11y/atspi/accessible/2",
            Some("org.a11y.atspi.Accessible"),
            "GetName",
            &(),
        )
        .expect("GetName у узла");
    let name: String = reply.body().deserialize().expect("строка");
    assert_eq!(name, "PUMP 1");

    let reply = conn
        .call_method(
            Some(BUS_NAME),
            "/org/a11y/atspi/accessible/2",
            Some("org.a11y.atspi.Accessible"),
            "GetRoleName",
            &(),
        )
        .expect("GetRoleName у узла");
    let child_role: String = reply.body().deserialize().expect("строка");
    assert_eq!(child_role, "frame", "роль window в терминах AT-SPI — frame");

    // свойство Name через org.freedesktop.DBus.Properties
    let reply = conn
        .call_method(
            Some(BUS_NAME),
            ROOT_PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.a11y.atspi.Accessible", "Name"),
        )
        .expect("свойство Name");
    let v: zbus::zvariant::OwnedValue = reply.body().deserialize().expect("variant");
    let s = String::try_from(v).expect("строка в variant");
    assert_eq!(s, "NeWS desktop");
}
