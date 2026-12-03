//! Блокировка экрана: состояние и оверлей.
//!
//! Это приложение-замок внутри шелла: оно перекрывает сцену, гасит отрисовку
//! плашек и требует PIN. Аутентификация — локальная (PIN в памяти сессии),
//! интеграция с `logind`/PAM — следующий шаг: там нужен системный брокер,
//! а не наш процесс.

use nosi_news_render::typeface::{self, TextStyle};
use nosi_news_render::Frame;

/// Сколько попыток даётся до паузы (грубая защита от подбора).
pub const MAX_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unlock {
    /// PIN верный — экран разблокирован.
    Ok,
    /// Неверный, попытки ещё есть.
    Wrong { attempts_left: u32 },
    /// Попытки кончились: нужен перезапуск сессии или пауза.
    LockedOut,
}

/// Состояние замка.
#[derive(Debug, Clone)]
pub struct Lock {
    locked: bool,
    pin: Option<String>,
    attempts: u32,
    /// Введённое (для отрисовки точек), не логируется наружу.
    typed: String,
}

impl Default for Lock {
    fn default() -> Self {
        Self::new()
    }
}

impl Lock {
    pub fn new() -> Self {
        Self {
            locked: true,
            pin: None,
            attempts: 0,
            typed: String::new(),
        }
    }

    /// Задать PIN и остаться заблокированным.
    pub fn set_pin(&mut self, pin: &str) -> bool {
        let ok = pin.len() >= 4 && pin.chars().all(|c| c.is_ascii_digit());
        if ok {
            self.pin = Some(pin.to_string());
            self.locked = true;
            self.attempts = 0;
            self.typed.clear();
        }
        ok
    }

    pub fn locked(&self) -> bool {
        self.locked
    }

    pub fn attempts_left(&self) -> u32 {
        MAX_ATTEMPTS.saturating_sub(self.attempts)
    }

    /// Ввод цифры.
    pub fn press_digit(&mut self, d: char) {
        if !self.locked || !d.is_ascii_digit() || self.typed.len() >= 12 {
            return;
        }
        self.typed.push(d);
    }

    pub fn backspace(&mut self) {
        self.typed.pop();
    }

    /// Проверить набранное.
    pub fn submit(&mut self) -> Unlock {
        if !self.locked {
            return Unlock::Ok;
        }
        let typed = std::mem::take(&mut self.typed);
        match &self.pin {
            Some(pin) if pin == &typed => {
                self.locked = false;
                self.attempts = 0;
                Unlock::Ok
            }
            Some(_) => {
                self.attempts += 1;
                if self.attempts >= MAX_ATTEMPTS {
                    Unlock::LockedOut
                } else {
                    Unlock::Wrong {
                        attempts_left: self.attempts_left(),
                    }
                }
            }
            // PIN не задан — замок не может никого впустить (fail-closed).
            None => Unlock::LockedOut,
        }
    }

    /// Заблокировать снова.
    pub fn lock(&mut self) {
        self.locked = true;
        self.typed.clear();
    }
}

/// Отрисовать оверлей блокировки поверх кадра.
pub fn draw_lock(f: &mut Frame, lock: &Lock) {
    let w = f.w as i32;
    let h = f.h as i32;
    // затемняем всё, что было
    f.rect(0, 0, w, h, [0x0d, 0x0f, 0x10]);
    f.rect(0, 0, w, 3, [0xbb, 0x71, 0x25]);
    f.rect(w / 2 - 150, h / 2 - 90, 300, 180, [0x1a, 0x1f, 0x22]);
    f.rect(w / 2 - 150, h / 2 - 90, 300, 1, [0x34, 0x45, 0x4c]);
    f.rect(w / 2 - 150, h / 2 + 89, 300, 1, [0x34, 0x45, 0x4c]);

    let title = TextStyle::display(16.0, [0xeb, 0xd3, 0xa2]).tracking(1.2);
    let tw = typeface::measure(&title_text(), &title) as i32;
    typeface::draw(f, (w - tw) / 2, h / 2 - 66, &title_text(), &title);

    // точки ввода
    let dots = lock.typed.chars().count().min(12) as i32;
    let start = w / 2 - (dots * 14) / 2;
    for i in 0..dots {
        f.rect(start + i * 14, h / 2 - 20, 9, 9, [0xbb, 0x71, 0x25]);
    }

    let hint = if lock.attempts_left() == 0 {
        "ЗАБЛОКИРОВАНО · ПЕРЕЗАПУСТИ СЕССИЮ".to_string()
    } else {
        format!("ВВЕДИ PIN · ОСТАЛОСЬ ПОПЫТОК {}", lock.attempts_left())
    };
    let st = TextStyle::mono(9.5, [0xa1, 0xa3, 0x9a]).tracking(0.4);
    let hw = typeface::measure(&hint, &st) as i32;
    typeface::draw(f, (w - hw) / 2, h / 2 + 40, &hint, &st);
}

fn title_text() -> String {
    "СЕССИЯ ЗАБЛОКИРОВАНА".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correct_pin_unlocks_and_wrong_counts_down() {
        let mut l = Lock::new();
        assert!(l.set_pin("4321"));
        l.press_digit('1');
        l.press_digit('2');
        l.press_digit('3');
        assert_eq!(l.submit(), Unlock::Wrong { attempts_left: 2 });
        assert!(l.locked());
        for d in "4321".chars() {
            l.press_digit(d);
        }
        assert_eq!(l.submit(), Unlock::Ok);
        assert!(!l.locked());
    }

    #[test]
    fn three_mistakes_lock_out() {
        let mut l = Lock::new();
        l.set_pin("0000");
        for _ in 0..2 {
            l.press_digit('1');
            assert!(matches!(l.submit(), Unlock::Wrong { .. }));
        }
        l.press_digit('1');
        assert_eq!(l.submit(), Unlock::LockedOut);
    }

    #[test]
    fn no_pin_is_fail_closed() {
        let mut l = Lock::new();
        l.press_digit('1');
        assert_eq!(l.submit(), Unlock::LockedOut, "без PIN не пускаем");
        assert!(l.locked());
    }

    #[test]
    fn rejects_weak_pin() {
        let mut l = Lock::new();
        assert!(!l.set_pin("12"), "короче 4 — не PIN");
        assert!(!l.set_pin("12ab"), "буквы — не PIN");
        assert!(l.set_pin("1234"));
    }

    #[test]
    fn overlay_darkens_the_frame() {
        let mut f = Frame::new(320, 200);
        f.rect(0, 0, 320, 200, [255, 255, 255]);
        let mut l = Lock::new();
        l.set_pin("1234");
        draw_lock(&mut f, &l);
        // точка вне панели (панель занимает 10..190 по высоте)
        let dark = (196 * 320 + 10) * 4;
        let corner = &f.rgba[dark..dark + 3];
        assert!(corner.iter().all(|&c| c < 40), "фон затемнён: {corner:?}");
        // есть акцентная линия сверху
        let top = &f.rgba[(1 * 320 + 10) * 4..(1 * 320 + 10) * 4 + 3];
        assert_eq!(top, &[0xbb, 0x71, 0x25]);
    }
}
