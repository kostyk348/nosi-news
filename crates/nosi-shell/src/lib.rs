//! `nosi-shell` — настраиваемый шелл поверх сцены (аналог QuickShell, но на нашей сцене).
//!
//! Всё, что видно в интерфейсе, описывается конфигом: палитра, состав панели,
//! порядок виджетов, шрифтовой набор, политика уведомлений. Код только
//! исполняет конфиг — «полная кастомизация» без пересборки.
//!
//! Три независимые части:
//! * [`config`] — модель конфига (RON) и загрузка;
//! * [`notifications`] — центр уведомлений с TTL и уровнями;
//! * [`sound`] — бэкенд звука (Windows `MessageBeep`, заглушка в CI);
//! * [`render_shell`] — отрисовка панели, виджетов и уведомлений.

use serde::Deserialize;

use nosi_news_render::typeface::{self, TextStyle};
use nosi_news_render::Frame;

pub mod lock;
pub mod notifications;
pub mod sound;

pub use notifications::{Level, Notification, NotificationCenter};
pub use sound::{NullSound, Sound, SoundBackend};

/// Конфиг по умолчанию — тот же файл, что лежит в `assets/`.
pub const DEFAULT_CONFIG: &str = include_str!("../assets/shell.ron");

// ---------------------------------------------------------------- конфиг

#[derive(Debug, Clone, Deserialize)]
pub struct Theme {
    pub bg: String,
    pub panel: String,
    pub panel_dark: String,
    pub border: String,
    pub text: String,
    pub muted: String,
    pub accent: String,
    pub ok: String,
    pub warn: String,
    pub danger: String,
}

/// Готовые цвета (hex уже разобран).
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg: [u8; 3],
    pub panel: [u8; 3],
    pub panel_dark: [u8; 3],
    pub border: [u8; 3],
    pub text: [u8; 3],
    pub muted: [u8; 3],
    pub accent: [u8; 3],
    pub ok: [u8; 3],
    pub warn: [u8; 3],
    pub danger: [u8; 3],
}

pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let t = s.trim().trim_start_matches('#');
    if t.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&t[0..2], 16).ok()?;
    let g = u8::from_str_radix(&t[2..4], 16).ok()?;
    let b = u8::from_str_radix(&t[4..6], 16).ok()?;
    Some([r, g, b])
}

impl Theme {
    pub fn palette(&self) -> Palette {
        let p = |s: &str, fallback: [u8; 3]| parse_hex(s).unwrap_or(fallback);
        Palette {
            bg: p(&self.bg, [7, 9, 11]),
            panel: p(&self.panel, [22, 27, 34]),
            panel_dark: p(&self.panel_dark, [8, 10, 13]),
            border: p(&self.border, [34, 43, 52]),
            text: p(&self.text, [207, 214, 221]),
            muted: p(&self.muted, [108, 122, 136]),
            accent: p(&self.accent, [255, 180, 84]),
            ok: p(&self.ok, [111, 211, 166]),
            warn: p(&self.warn, [255, 180, 84]),
            danger: p(&self.danger, [232, 83, 47]),
        }
    }
}

/// Виджет панели — данные, не код.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub enum Widget {
    /// Иконка продукта.
    Icon,
    /// Название системы.
    Brand,
    /// Идентификатор узла N-OSI.
    Node,
    /// Пиры/канал.
    Peers,
    /// Носитель: udp / eth.
    Medium,
    /// Потери в процентах.
    Loss,
    /// Часы с форматом (упрощённо: `%H:%M`).
    Clock(String),
    /// Статическая подпись.
    Label(String),
    /// Растяжка между виджетами.
    Spacer,
    /// Вертикальный разделитель.
    Sep,
    /// Счётчик уведомлений.
    Notifications,
    /// Номер выхода (монитора).
    Layout,
    /// Заряд батареи, %.
    Battery,
    /// Температура узла, °C.
    Temp,
    /// Подсказка по клавишам.
    Hint(String),
    /// Название сектора/зоны (из состояния).
    Section,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Bar {
    pub height: u32,
    pub left: Vec<Widget>,
    pub center: Vec<Widget>,
    pub right: Vec<Widget>,
}

/// Нижний док: крупные кнопки-разделы (как в QuickShell, только данные).
#[derive(Debug, Clone, Deserialize)]
pub struct Dock {
    pub height: u32,
    pub items: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NotifCfg {
    pub max: usize,
    pub ttl_ms: u64,
    pub width: i32,
}

/// Пункт лаунчера: (подпись, команда запуска).
pub type LaunchItem = (String, String);

#[derive(Debug, Clone, Deserialize)]
pub struct ShellConfig {
    pub font_set: String,
    pub theme: Theme,
    pub bar: Bar,
    #[serde(default)]
    pub dock: Option<Dock>,
    pub notifications: NotifCfg,
    /// Лаунчер: Super+1..9 запускает команду по номеру. Пусто — клавиши свободны.
    #[serde(default)]
    pub launch: Vec<LaunchItem>,
    /// Команды автозапуска при старте живой сессии (--window/--seat/--session).
    #[serde(default)]
    pub autostart: Vec<String>,
}

impl ShellConfig {
    /// Разобрать конфиг из текста RON.
    pub fn parse(text: &str) -> Result<Self, String> {
        ron::from_str::<ShellConfig>(text).map_err(|e| format!("shell.ron: {e}"))
    }

    pub fn default_config() -> Self {
        Self::parse(DEFAULT_CONFIG).expect("встроенный shell.ron корректен")
    }

    /// Есть ли такой набор шрифтов (иначе берётся активный).
    pub fn installed_font_ok(&self) -> bool {
        typeface::SETS.iter().any(|s| s.id == self.font_set)
    }

    /// Найти индекс шрифтового набора по id (иначе активный по умолчанию).
    pub fn font_index(&self) -> usize {
        typeface::SETS
            .iter()
            .position(|s| s.id == self.font_set)
            .unwrap_or(typeface::ACTIVE)
    }
}

// ---------------------------------------------------------------- состояние

/// Что показывает панель в данный момент.
#[derive(Debug, Clone, Default)]
pub struct ShellState {
    pub node: String,
    pub peers: usize,
    pub medium: String,
    pub loss_pct: f32,
    pub clock: String,
    /// Номер текущего выхода (для мультимонитора).
    pub output_id: u32,
    /// Заряд батареи, % (None — нет батареи).
    pub battery: Option<u8>,
    /// Температура узла, °C.
    pub temp_c: Option<i32>,
    /// Текущий сектор/зона.
    pub section: String,
}

// ---------------------------------------------------------------- отрисовка

fn widget_text(w: &Widget, st: &ShellState) -> String {
    match w {
        Widget::Icon | Widget::Brand | Widget::Spacer => String::new(),
        Widget::Node => st.node.clone(),
        Widget::Peers => format!("{} ПИРА", st.peers),
        Widget::Medium => st.medium.to_uppercase(),
        Widget::Loss => format!("ПОТЕРИ {:.1}%", st.loss_pct),
        Widget::Clock(_) => st.clock.clone(),
        Widget::Label(s) => s.clone(),
        Widget::Hint(s) => s.clone(),
        Widget::Sep => String::new(),
        Widget::Notifications => String::new(),
        Widget::Layout => format!("ВЫХОД {}", st.output_id),
        Widget::Battery => match st.battery {
            Some(b) => format!("БАТ {b}%"),
            None => "ПИТАНИЕ".into(),
        },
        Widget::Section => st.section.clone(),
        Widget::Temp => match st.temp_c {
            Some(t) => format!("{t}°C"),
            None => String::new(),
        },
    }
}

/// Отрисовать панель и уведомления. Возвращает число нарисованных уведомлений.
pub fn render_shell(
    f: &mut Frame,
    cfg: &ShellConfig,
    st: &ShellState,
    notes: &NotificationCenter,
    now_ms: u64,
) -> usize {
    let pal = cfg.theme.palette();
    let set = cfg.font_index();
    let bar_h = cfg.bar.height as i32;

    // панель
    f.rect(0, 0, f.w as i32, bar_h, pal.panel_dark);
    f.rect(0, bar_h - 3, f.w as i32, 1, pal.danger);
    f.rect(0, bar_h - 1, f.w as i32, 1, pal.border);

    let mono = TextStyle::mono(10.0, pal.text).tracking(0.3);
    let small = TextStyle::mono(9.0, pal.muted).tracking(0.5);
    let display = TextStyle::display(15.0, pal.text).tracking(1.2);

    // левый блок
    let mut x = 10;
    for w in &cfg.bar.left {
        match w {
            Widget::Icon => {
                nosi_news_render::icon::draw(f, x, (bar_h - 24) / 2, 24);
                x += 32;
            }
            Widget::Brand => {
                x += typeface::draw_in(set, f, x, (bar_h - 20) / 2, "N-OSI // NEWS", &display) as i32 + 4;
                f.rect(x + 6, 11, 1, bar_h - 22, pal.border);
                x += 18;
            }
            Widget::Spacer => x += 12,
            Widget::Sep => {
                f.rect(x + 4, 10, 1, bar_h - 22, pal.border);
                x += 14;
            }
            Widget::Notifications => {
                let t = format!("{}", notes.len());
                let tw = typeface::draw_in(
                    set,
                    f,
                    x,
                    (bar_h - 12) / 2 + 1,
                    &t,
                    &TextStyle::mono(10.0, pal.accent).weight(typeface::Weight::Bold),
                ) as i32;
                f.rect(x + tw + 4, (bar_h - 8) / 2, 6, 6, pal.accent);
                x += tw + 20;
            }
            other => {
                let t = widget_text(other, st);
                let stl = if matches!(other, Widget::Node) { &small } else { &mono };
                x += typeface::draw_in(set, f, x, (bar_h - 12) / 2 + 1, &t, stl) as i32 + 18;
            }
        }
    }

    // правый блок (справа налево)
    let mut rx = f.w as i32 - 12;
    for w in cfg.bar.right.iter().rev() {
        if matches!(w, Widget::Spacer) {
            rx -= 12;
            continue;
        }
        if matches!(w, Widget::Sep) {
            rx -= 14;
            f.rect(rx + 6, 10, 1, bar_h - 22, pal.border);
            continue;
        }
        if matches!(w, Widget::Notifications) {
            let t = format!("{}", notes.len());
            let stl = TextStyle::mono(10.0, pal.accent).weight(typeface::Weight::Bold);
            let tw = typeface::measure_in(set, &t, &stl) as i32;
            rx -= tw + 10;
            typeface::draw_in(set, f, rx + 10, (bar_h - 12) / 2 + 1, &t, &stl);
            f.rect(rx, (bar_h - 8) / 2, 6, 6, pal.accent);
            rx -= 14;
            continue;
        }
        let t = widget_text(w, st);
        let color = match w {
            Widget::Loss if st.loss_pct > 5.0 => pal.danger,
            _ => pal.muted,
        };
        let stl = TextStyle::mono(10.0, color).tracking(0.3);
        let tw = typeface::measure_in(set, &t, &stl) as i32;
        rx -= tw;
        typeface::draw_in(set, f, rx, (bar_h - 12) / 2 + 1, &t, &stl);
        rx -= 22;
        if !t.is_empty() {
            f.rect(rx + 8, (bar_h - 4) / 2 + 1, 4, 4, pal.ok);
        }
    }

    // центральный блок — только если реально влезает между левым и правым
    let left_end = x;
    let right_start = rx;
    let center: String = cfg
        .bar
        .center
        .iter()
        .map(|w| widget_text(w, st))
        .collect::<Vec<_>>()
        .join("  ");
    if !center.trim().is_empty() {
        let stl = TextStyle::display(11.0, pal.accent).tracking(1.6);
        let tw = typeface::measure_in(set, &center, &stl) as i32;
        let avail = right_start - left_end - 16;
        if tw <= avail {
            let cx = left_end + (right_start - left_end - tw) / 2;
            typeface::draw_in(set, f, cx, (bar_h - 14) / 2, &center, &stl);
        }
    }

    // док снизу: кнопки-разделы по центру
    if let Some(dock) = &cfg.dock {
        if !dock.items.is_empty() {
            let h = dock.height.max(28) as i32;
            let y = f.h as i32 - 22 - h - 8;
            let pad = 10i32;
            let item_w: Vec<i32> = dock
                .items
                .iter()
                .map(|it| typeface::measure_in(set, it, &TextStyle::mono(10.0, pal.text)) as i32 + 24)
                .collect();
            let total: i32 = item_w.iter().sum::<i32>() + pad * 2;
            let x0 = (f.w as i32 - total) / 2;
            f.rect(x0, y, total, h, pal.panel_dark);
            f.rect(x0, y, total, 1, pal.danger);
            f.rect(x0, y + h - 1, total, 1, pal.border);
            let mut bx = x0 + pad;
            for (i, it) in dock.items.iter().enumerate() {
                let w = item_w[i];
                f.rect(bx, y + 4, w - 8, h - 9, pal.panel);
                f.rect(bx, y + 4, w - 8, 1, pal.border);
                typeface::draw_in(
                    set,
                    f,
                    bx + 8,
                    y + (h - 12) / 2 + 1,
                    &it.to_uppercase(),
                    &TextStyle::mono(9.5, pal.text).tracking(0.6),
                );
                bx += w;
            }
        }
    }

    // уведомления: колонка справа под панелью
    let mut y = bar_h + 10;
    let mut drawn = 0;
    for n in notes.iter() {
        let w = cfg.notifications.width;
        let x0 = f.w as i32 - w - 12;
        let h = 54;
        let stripe = match n.level {
            Level::Info => pal.ok,
            Level::Warn => pal.warn,
            Level::Critical => pal.danger,
        };
        f.rect(x0, y, w, h, pal.panel);
        f.rect(x0, y, 3, h, stripe);
        f.rect(x0, y, w, 1, pal.border);
        f.rect(x0, y + h - 1, w, 1, pal.border);
        f.rect(x0 + w - 1, y, 1, h, pal.border);
        typeface::draw_in(
            set,
            f,
            x0 + 12,
            y + 8,
            &n.title.to_uppercase(),
            &TextStyle::mono(10.0, pal.text).weight(typeface::Weight::Bold).tracking(0.4),
        );
        let body: String = n.body.chars().take(44).collect();
        typeface::draw_in(set, f, x0 + 12, y + 26, &body, &TextStyle::mono(9.0, pal.muted));
        // прогресс TTL
        let ttl = cfg.notifications.ttl_ms;
        let k = n.life_left(now_ms, ttl) as f32 / ttl.max(1) as f32;
        f.rect(x0 + 12, y + h - 8, ((w - 24) as f32 * k) as i32, 2, stripe);
        y += h + 8;
        drawn += 1;
    }
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_parses_and_has_widgets() {
        let cfg = ShellConfig::default_config();
        assert_eq!(cfg.bar.height, 40);
        assert!(cfg.bar.left.contains(&Widget::Icon));
        assert!(cfg.bar.right.iter().any(|w| matches!(w, Widget::Clock(_))));
        assert!(cfg.notifications.max >= 1);
        assert_eq!(cfg.font_index(), typeface::SETS.iter().position(|s| s.id == "stalinist").unwrap());
    }

    #[test]
    fn broken_config_reports_error_not_panics() {
        assert!(ShellConfig::parse("this is not ron").is_err());
        assert!(ShellConfig::parse("(font_set: \"x\", theme: (), bar: (), notifications: ())").is_err());
    }

    #[test]
    fn hex_parsing() {
        assert_eq!(parse_hex("#ffb454"), Some([255, 180, 84]));
        assert_eq!(parse_hex("07090b"), Some([7, 9, 11]));
        assert_eq!(parse_hex("#fff"), None);
        assert_eq!(parse_hex("#zzzzzz"), None);
    }

    #[test]
    fn shell_renders_bar_and_notifications() {
        let cfg = ShellConfig::default_config();
        let st = ShellState {
            node: "NODE 3475F98BD59FCFC".into(),
            peers: 3,
            medium: "eth".into(),
            clock: "04:20".into(),
            ..Default::default()
        };
        let mut notes = NotificationCenter::new(4);
        notes.push(Notification::new("Сеть", "появился пир 0x1A2B", Level::Info));
        notes.push(Notification::new("Давление", "4.6 бар → 5.2 бар", Level::Warn));

        let mut f = Frame::new(1280, 200);
        let n = render_shell(&mut f, &cfg, &st, &notes, 1_000);
        assert_eq!(n, 2);
        // панель тёмная, текст светлый: в кадре есть оба
        let has_light = f.rgba.as_chunks::<4>().0.iter().any(|p| p[0] > 150 && p[1] > 150);
        let has_dark = f.rgba.as_chunks::<4>().0.iter().any(|p| p[0] < 20 && p[2] < 20);
        assert!(has_light && has_dark);
    }

    #[test]
    fn widget_text_is_data_driven() {
        let st = ShellState {
            peers: 7,
            medium: "eth".into(),
            loss_pct: 2.5,
            ..Default::default()
        };
        assert_eq!(widget_text(&Widget::Peers, &st), "7 ПИРА");
        assert_eq!(widget_text(&Widget::Medium, &st), "ETH");
        assert_eq!(widget_text(&Widget::Loss, &st), "ПОТЕРИ 2.5%");
    }
}
