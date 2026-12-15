//! Клавиатура: физические коды → модификаторы → раскладка → команды.
//!
//! Здесь то, что в X11 делают XKB и `xmodmap`, а в Wayland — `xkbcommon` +
//! `wl_keyboard`. Мы не тащим libxkbcommon: для стандартной клавиатуры нужны
//! таблицы, а не библиотека. Слой разбит так, что раскладку можно добавить
//! данными, не трогая логику:
//!
//! * `Key` — физическая клавиша (по кодам Linux `input-event-codes.h`);
//! * `Mods` — состояние Shift/Ctrl/Alt/Super (правые и левые различаются);
//! * `Layout` — соответствие «клавиша + shift → символ» (EN, RU);
//! * `Bindings` — реестр сочетаний (Super+← и т.п.) → `Command`;
//! * `Keyboard` — стейт-машина: `feed(code, down)` → `Vec<KeyEvent>`.
//!
//! Известное ограничение: dead keys и IME (композиция ввода) — отдельный слой
//! (`Compose`), сюда не входят; цифровая клавиатура с NumLock — тоже.

use std::collections::HashMap;

/// Физическая клавиша. Коды — Linux `input-event-codes.h`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Esc,
    Tab,
    Enter,
    Backspace,
    Space,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    /// Модификаторы как физические клавиши.
    LShift,
    RShift,
    LCtrl,
    RCtrl,
    LAlt,
    RAlt,
    LSuper,
    RSuper,
    Caps,
    F(u8),
    /// Любая клавиша, для которой есть символ в раскладке.
    Char(u16),
    /// Неизвестная/служебная — пробрасываем код приложению как есть.
    Other(u16),
}

pub const KEY_ESC: u16 = 1;
pub const KEY_1: u16 = 2;
pub const KEY_TAB: u16 = 15;
pub const KEY_Q: u16 = 16;
pub const KEY_A: u16 = 30;
pub const KEY_Z: u16 = 44;
pub const KEY_SPACE: u16 = 57;
pub const KEY_F1: u16 = 59;
pub const KEY_F10: u16 = 68;
pub const KEY_HOME: u16 = 102;
pub const KEY_LEFT: u16 = 105;
pub const KEY_RIGHT: u16 = 106;
pub const KEY_UP: u16 = 103;
pub const KEY_DOWN: u16 = 108;
pub const KEY_LSHIFT: u16 = 42;
pub const KEY_RSHIFT: u16 = 54;
pub const KEY_LCTRL: u16 = 29;
pub const KEY_RCTRL: u16 = 97;
pub const KEY_LALT: u16 = 56;
pub const KEY_RALT: u16 = 100;
pub const KEY_LSUPER: u16 = 125;
pub const KEY_RSHIFT2: u16 = 54;

/// Перевод физического кода в клавишу.
pub fn key_of(code: u16) -> Key {
    match code {
        KEY_ESC => Key::Esc,
        KEY_TAB => Key::Tab,
        28 => Key::Enter,
        14 => Key::Backspace,
        KEY_SPACE => Key::Space,
        KEY_LEFT => Key::Left,
        KEY_RIGHT => Key::Right,
        KEY_UP => Key::Up,
        KEY_DOWN => Key::Down,
        KEY_HOME => Key::Home,
        107 => Key::End,
        104 => Key::PageUp,
        109 => Key::PageDown,
        110 => Key::Insert,
        111 => Key::Delete,
        KEY_LSHIFT => Key::LShift,
        KEY_RSHIFT => Key::RShift,
        KEY_LCTRL => Key::LCtrl,
        KEY_RCTRL => Key::RCtrl,
        KEY_LALT => Key::LAlt,
        KEY_RALT => Key::RAlt,
        KEY_LSUPER => Key::LSuper,
        126 => Key::RSuper,
        58 => Key::Caps,
        KEY_F1..=KEY_F10 => Key::F((code - KEY_F1 + 1) as u8),
        87 => Key::F(11),
        88 => Key::F(12),
        2..=13 | 16..=27 | 30..=41 | 44..=53 | 86 => Key::Char(code),
        other => Key::Other(other),
    }
}

/// Состояние модификаторов.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub sup: bool,
    pub caps: bool,
}

impl Mods {
    pub fn is_empty(&self) -> bool {
        !self.shift && !self.ctrl && !self.alt && !self.sup
    }

    fn apply(&mut self, key: Key, down: bool) {
        match key {
            Key::LShift | Key::RShift => self.shift = down,
            Key::LCtrl | Key::RCtrl => self.ctrl = down,
            Key::LAlt | Key::RAlt => self.alt = down,
            Key::LSuper | Key::RSuper => self.sup = down,
            Key::Caps
                if down => {
                    self.caps = !self.caps
                }
            _ => {}
        }
    }
}

/// Раскладка: физический код → символ (с учётом Shift/Caps).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    En,
    Ru,
}

impl Layout {
    /// Символ для клавиши. `None` — клавиша не печатает.
    pub fn char_for(&self, key: Key, m: Mods) -> Option<char> {
        let upper = m.shift ^ m.caps;
        let idx = match key {
            Key::Char(c) => c,
            _ => return None,
        };
        // ряд цифр одинаков во всех раскладках
        if (KEY_1..=13).contains(&idx) {
            let base = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '0', '-', '='];
            let shifted = ['!', '@', '#', '$', '%', '^', '&', '*', '(', ')', '_', '+'];
            let i = (idx - KEY_1) as usize;
            return Some(if m.shift { shifted[i] } else { base[i] });
        }
        // Три ряда букв + два знака: QWERTY / ЙЦУКЕН на одних физических кодах.
        // Порядок: q..] (16..=27), a..' (30..=40), ` (41), z../ (44..=53), \ (86)
        const CODES: [u16; 35] = [
            16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27,
            30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40,
            41,
            44, 45, 46, 47, 48, 49, 50, 51, 52, 53,
            86,
        ];
        // массивы символов: без строк-литералов с экранированием
        const EN_LO: [char; 35] = [
            'q', 'w', 'e', 'r', 't', 'y', 'u', 'i', 'o', 'p', '[', ']',
            'a', 's', 'd', 'f', 'g', 'h', 'j', 'k', 'l', ';', '\'',
            '`',
            'z', 'x', 'c', 'v', 'b', 'n', 'm', ',', '.', '/',
            '\\',
        ];
        const EN_UP: [char; 35] = [
            'Q', 'W', 'E', 'R', 'T', 'Y', 'U', 'I', 'O', 'P', '{', '}',
            'A', 'S', 'D', 'F', 'G', 'H', 'J', 'K', 'L', ':', '"',
            '~',
            'Z', 'X', 'C', 'V', 'B', 'N', 'M', '<', '>', '?',
            '|',
        ];
        const RU_LO: [char; 35] = [
            'й', 'ц', 'у', 'к', 'е', 'н', 'г', 'ш', 'щ', 'з', 'х', 'ъ',
            'ф', 'ы', 'в', 'а', 'п', 'р', 'о', 'л', 'д', 'ж', 'э',
            'ё',
            'я', 'ч', 'с', 'м', 'и', 'т', 'ь', 'б', 'ю', '.',
            '\\',
        ];
        const RU_UP: [char; 35] = [
            'Й', 'Ц', 'У', 'К', 'Е', 'Н', 'Г', 'Ш', 'Щ', 'З', 'Х', 'Ъ',
            'Ф', 'Ы', 'В', 'А', 'П', 'Р', 'О', 'Л', 'Д', 'Ж', 'Э',
            'Ё',
            'Я', 'Ч', 'С', 'М', 'И', 'Т', 'Ь', 'Б', 'Ю', ',',
            '/',
        ];
        let pos = CODES.iter().position(|c| *c == idx)?;
        Some(match (self, upper) {
            (Layout::En, false) => EN_LO[pos],
            (Layout::En, true) => EN_UP[pos],
            (Layout::Ru, false) => RU_LO[pos],
            (Layout::Ru, true) => RU_UP[pos],
        })
    }
}

/// Событие клавиатуры, которое видят приложения и WM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    /// Печатный символ (раскладка уже применена).
    Text(char),
    /// Команда WM/десктопа.
    Command(Command),
    /// Сырая клавиша для приложения (стрелки, F-клавиши, модификаторы).
    Raw { key: Key, down: bool, mods: Mods },
}

/// Встроенные команды десктопа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Quit,
    FocusNext,
    FocusPrev,
    ZoomIn,
    ZoomOut,
    ResetCamera,
    ToggleLayout,
    CloseWindow,
    ShowOverview,
    /// Сдвинуть окно с фокусом на шаг сетки (Super+Shift+стрелки).
    MoveWindow(i8, i8),
    /// Запустить N-ю команду лаунчера из shell.ron (Super+1..9).
    Launch(usize),
    /// Изменить размер окна с фокусом на шаг сетки (Super+Ctrl+стрелки).
    ResizeWindow(i8, i8),
    /// Toggle максимизации окна с фокусом (Super+M).
    ToggleMaximize,
    /// Заблокировать экран (Super+L; PIN задаётся заранее через NOSI_NEWS_PIN).
    LockScreen,
}

/// Реестр сочетаний. По умолчанию — как ждут люди (как в i3/GNOME).
#[derive(Debug, Default)]
pub struct Bindings {
    map: HashMap<(Mods, Key), Command>,
}

fn m(shift: bool, ctrl: bool, alt: bool, sup: bool) -> Mods {
    Mods { shift, ctrl, alt, sup, caps: false }
}

impl Bindings {
    pub fn default_set() -> Self {
        let mut b = Bindings { map: HashMap::new() };
        b.bind(m(false, false, true, false), Key::Tab, Command::FocusNext);
        b.bind(m(true, false, true, false), Key::Tab, Command::FocusPrev);
        b.bind(m(true, true, false, false), Key::Char(KEY_Q), Command::CloseWindow); // Ctrl+Shift+Q
        b.bind(m(false, false, true, false), Key::F(4), Command::CloseWindow); // Alt+F4
        b.bind(m(false, false, false, true), Key::Esc, Command::Quit); // Super+Esc
        b.bind(m(false, false, false, true), Key::Left, Command::FocusPrev);
        b.bind(m(false, false, false, true), Key::Right, Command::FocusNext);
        b.bind(m(false, false, false, true), Key::Up, Command::ShowOverview);
        b.bind(m(false, false, false, true), Key::Down, Command::ResetCamera);
        b.bind(m(false, true, false, false), Key::Char(12), Command::ZoomIn); // Ctrl+=
        b.bind(m(false, true, false, false), Key::Char(13), Command::ZoomOut); // Ctrl+-
        b.bind(m(false, false, true, false), Key::Space, Command::ToggleLayout);
        // Super+Shift+стрелки — сдвиг окна с фокусом на шаг сетки: без мыши
        b.bind(m(true, false, false, true), Key::Left, Command::MoveWindow(-1, 0));
        b.bind(m(true, false, false, true), Key::Right, Command::MoveWindow(1, 0));
        b.bind(m(true, false, false, true), Key::Up, Command::MoveWindow(0, -1));
        b.bind(m(true, false, false, true), Key::Down, Command::MoveWindow(0, 1));
        // лаунчер: Super+1..9 — запуск N-й команды из shell.ron (evdev-коды 2..10)
        for (i, code) in (2..=10).enumerate() {
            b.bind(m(false, false, false, true), Key::Char(code), Command::Launch(i));
        }
        // экранная блокировка: Super+L (evdev KEY_L = 38)
        b.bind(m(false, false, false, true), Key::Char(38), Command::LockScreen);
        // resize: Super+Ctrl+стрелки; maximize: Super+M (evdev KEY_M = 50)
        b.bind(m(false, true, false, true), Key::Left, Command::ResizeWindow(-1, 0));
        b.bind(m(false, true, false, true), Key::Right, Command::ResizeWindow(1, 0));
        b.bind(m(false, true, false, true), Key::Up, Command::ResizeWindow(0, -1));
        b.bind(m(false, true, false, true), Key::Down, Command::ResizeWindow(0, 1));
        b.bind(m(false, false, false, true), Key::Char(50), Command::ToggleMaximize);
        b
    }

    pub fn bind(&mut self, mods: Mods, key: Key, cmd: Command) {
        self.map.insert((mods, key), cmd);
    }

    /// Точный набор модификаторов (Shift+Alt+← ≠ Alt+←). Caps не влияет.
    pub fn resolve(&self, mods: Mods, key: Key) -> Option<Command> {
        let mut m2 = mods;
        m2.caps = false;
        self.map.get(&(m2, key)).copied()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// Стейт-машина клавиатуры: модификаторы, раскладка, биндинги.
pub struct Keyboard {
    pub mods: Mods,
    pub layout: Layout,
    pub bindings: Bindings,
}

impl Keyboard {
    pub fn new() -> Self {
        Self {
            mods: Mods::default(),
            layout: Layout::En,
            bindings: Bindings::default_set(),
        }
    }

    /// Обработать нажатие/отпускание. Возвращает, что с этим делать.
    /// `repeat` — автоповтор (value=2): команды не повторяем, текст повторяем.
    pub fn feed(&mut self, code: u16, down: bool, repeat: bool) -> Vec<KeyEvent> {
        let key = key_of(code);
        let mut out = Vec::new();
        let mut mods = self.mods;
        // биндинг проверяем ДО обновления модификаторов, чтобы Super+Tab
        // резолвился с Super в наборе
        if down {
            if let Some(cmd) = self.bindings.resolve(mods, key) {
                // автоповтор связанной клавиши команду не дублирует
                if !repeat {
                    out.push(KeyEvent::Command(cmd));
                }
                return out;
            }
        }
        mods.apply(key, down);
        self.mods = mods;
        // если это сам модификатор — приложению его не шлём
        if matches!(
            key,
            Key::LShift | Key::RShift | Key::LCtrl | Key::RCtrl | Key::LAlt | Key::RAlt | Key::LSuper | Key::RSuper | Key::Caps
        ) {
            return out;
        }
        if down {
            if let Some(ch) = self.layout.char_for(key, self.mods) {
                out.push(KeyEvent::Text(ch));
            } else {
                out.push(KeyEvent::Raw { key, down: true, mods: self.mods });
            }
        } else {
            out.push(KeyEvent::Raw { key, down: false, mods: self.mods });
        }
        out
    }

    /// Синтетическая смена раскладки (биндинг ToggleLayout или внешний вызов).
    pub fn toggle_layout(&mut self) {
        self.layout = match self.layout {
            Layout::En => Layout::Ru,
            Layout::Ru => Layout::En,
        };
    }
}

impl Default for Keyboard {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_codes_map_to_keys() {
        assert_eq!(key_of(KEY_ESC), Key::Esc);
        assert_eq!(key_of(KEY_Q), Key::Char(KEY_Q));
        assert_eq!(key_of(KEY_LEFT), Key::Left);
        assert_eq!(key_of(KEY_F1), Key::F(1));
        assert_eq!(key_of(88), Key::F(12));
        assert_eq!(key_of(200), Key::Other(200));
    }

    #[test]
    fn en_layout_types_and_shift_uppercases() {
        let mut k = Keyboard::new();
        assert_eq!(k.feed(KEY_Q, true, false), vec![KeyEvent::Text('q')]);
        let mut k = Keyboard::new();
        k.feed(KEY_LSHIFT, true, false);
        assert_eq!(k.feed(KEY_Q, true, false), vec![KeyEvent::Text('Q')]);
        // цифры со сдвигом
        let mut k = Keyboard::new();
        k.feed(KEY_LSHIFT, true, false);
        assert_eq!(k.feed(KEY_1, true, false), vec![KeyEvent::Text('!')]);
    }

    #[test]
    fn ru_layout_puts_cyrillic_on_same_physical_keys() {
        let mut k = Keyboard::new();
        k.toggle_layout();
        assert_eq!(k.layout, Layout::Ru);
        assert_eq!(k.feed(KEY_Q, true, false), vec![KeyEvent::Text('й')]);
        let mut k = Keyboard::new();
        k.toggle_layout();
        k.feed(KEY_LSHIFT, true, false);
        assert_eq!(k.feed(KEY_Q, true, false), vec![KeyEvent::Text('Й')]);
        // латиница больше не печатается, раскладка одна
        let mut k = Keyboard::new();
        k.toggle_layout();
        assert_eq!(k.feed(KEY_A, true, false), vec![KeyEvent::Text('ф')]);
    }

    #[test]
    fn caps_lock_and_shift_together_lowercase() {
        let mut k = Keyboard::new();
        k.feed(58, true, false); // Caps
        assert_eq!(k.feed(KEY_Q, true, false), vec![KeyEvent::Text('Q')]);
        k.feed(KEY_LSHIFT, true, false);
        assert_eq!(k.feed(KEY_Q, true, false), vec![KeyEvent::Text('q')]);
    }

    #[test]
    fn alt_tab_is_a_command_not_a_character() {
        let mut k = Keyboard::new();
        k.feed(KEY_LALT, true, false);
        assert_eq!(k.feed(KEY_TAB, true, false), vec![KeyEvent::Command(Command::FocusNext)]);
        // повтор не повторяет команду
        assert!(k.feed(KEY_TAB, true, true).is_empty());
        // отпускание Tab — сырое событие приложениям (кроме случая, когда биндинг съел)
        let k2 = Keyboard::new();
        assert!(k2.bindings.resolve(Mods::default(), Key::Tab).is_none());
    }

    #[test]
    fn super_esc_quits_and_ctrl_shift_q_closes_window() {
        let mut k = Keyboard::new();
        k.feed(KEY_LSUPER, true, false);
        assert_eq!(k.feed(KEY_ESC, true, false), vec![KeyEvent::Command(Command::Quit)]);
        let mut k = Keyboard::new();
        k.feed(KEY_LCTRL, true, false);
        k.feed(KEY_LSHIFT, true, false);
        assert_eq!(
            k.feed(KEY_Q, true, false),
            vec![KeyEvent::Command(Command::CloseWindow)]
        );
    }

    #[test]
    fn arrows_and_fkeys_go_to_app_raw() {
        let mut k = Keyboard::new();
        assert_eq!(
            k.feed(KEY_LEFT, true, false),
            vec![KeyEvent::Raw { key: Key::Left, down: true, mods: Mods::default() }]
        );
        assert_eq!(
            k.feed(KEY_F1, false, false),
            vec![KeyEvent::Raw { key: Key::F(1), down: false, mods: Mods::default() }]
        );
        // Super+Left — команда, а не сырое
        let mut k = Keyboard::new();
        k.feed(KEY_LSUPER, true, false);
        assert_eq!(
            k.feed(KEY_LEFT, true, false),
            vec![KeyEvent::Command(Command::FocusPrev)]
        );
    }

    #[test]
    fn modifier_release_is_tracked() {
        let mut k = Keyboard::new();
        k.feed(KEY_LSHIFT, true, false);
        assert!(k.mods.shift);
        k.feed(KEY_LSHIFT, false, false);
        assert!(!k.mods.shift);
        assert_eq!(k.feed(KEY_Q, true, false), vec![KeyEvent::Text('q')]);
    }

    #[test]
    fn exact_modifier_set_is_required() {
        let b = Bindings::default_set();
        // Alt+Tab есть, Alt+Shift+Tab — другая команда, Alt+Ctrl+Tab — не задана
        assert_eq!(b.resolve(m(true, false, true, false), Key::Tab), Some(Command::FocusPrev));
        assert_eq!(b.resolve(m(false, true, true, false), Key::Tab), None);
        // Caps не влияет на биндинги
        let mut mods = m(true, true, false, false);
        mods.caps = true;
        assert_eq!(b.resolve(mods, Key::Char(KEY_Q)), Some(Command::CloseWindow));
    }
}
