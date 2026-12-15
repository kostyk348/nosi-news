//! Seat NeWS-десктопа: владение экраном (DRM/KMS) и вводом (evdev).
//!
//! Это аналог того, что делает Xorg/wlroots с /dev/dri и /dev/input — минимальный,
//! но настоящий: dumb-buffer XRGB8888, modeset, page flip, чтение evdev,
//! KD_GRAPHICS на VT. Требует прав на видеоустройство (seatd/logind или root).
//!
//! На не-Linux собирается заглушка: код API тот же, вызовы возвращают ошибку.

pub mod seat;
pub mod hdr;
pub mod vrr;
pub mod kms;

/// Чистая (платформонезависимая) часть: коды evdev → события десктопа.
/// Живёт вне cfg, потому что это единственное, что можно проверить без KMS.
pub mod map {
    /// Относительное движение указателя.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Rel {
        pub dx: i32,
        pub dy: i32,
    }

    /// Кнопка мыши в наших терминах.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Btn {
        Left,
        Middle,
        Right,
        WheelUp,
        WheelDown,
    }

    /// Сырое событие устройства.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum RawInput {
        Rel(Rel),
        Btn { btn: Btn, down: bool },
        Key { code: u16, down: bool },
    }

    // коды Linux input-event-codes.h
    pub const REL_X: u16 = 0;
    pub const REL_Y: u16 = 1;
    pub const REL_WHEEL: u16 = 8;
    pub const BTN_LEFT: u16 = 0x110;
    pub const BTN_RIGHT: u16 = 0x111;
    pub const BTN_MIDDLE: u16 = 0x112;
    pub const EV_SYN: u16 = 0;
    pub const EV_KEY: u16 = 1;
    pub const EV_REL: u16 = 2;

    /// Перевод «тип/код/значение» evdev в наши события. `None` — игнорируем
    /// (SYN, MSC, повторное нажатие с value=2 и т.п.).
    pub fn decode(ev_type: u16, code: u16, value: i32) -> Option<RawInput> {
        match ev_type {
            EV_SYN => None,
            EV_REL => match code {
                REL_X => Some(RawInput::Rel(Rel { dx: value, dy: 0 })),
                REL_Y => Some(RawInput::Rel(Rel { dx: 0, dy: value })),
                REL_WHEEL => Some(RawInput::Btn {
                    btn: if value > 0 { Btn::WheelUp } else { Btn::WheelDown },
                    down: true,
                }),
                _ => None,
            },
            EV_KEY => {
                // value: 0 = отпущено, 1 = нажато, 2 = автоповтор (шлём как нажатие)
                let down = value != 0;
                let btn = match code {
                    BTN_LEFT => Some(Btn::Left),
                    BTN_RIGHT => Some(Btn::Right),
                    BTN_MIDDLE => Some(Btn::Middle),
                    _ => None,
                };
                match btn {
                    Some(b) => Some(RawInput::Btn { btn: b, down }),
                    None => Some(RawInput::Key { code, down }),
                }
            }
            _ => None,
        }
    }

    /// Суммирование относительных дельт за пакет SYN_REPORT — чтобы не дёргать
    /// WM на каждый тик (у мыши их до 1000 в секунду).
    pub fn accumulate(rel: &mut Option<Rel>, ev: RawInput) -> Option<Rel> {
        match ev {
            RawInput::Rel(r) => {
                let cur = rel.get_or_insert(Rel { dx: 0, dy: 0 });
                cur.dx += r.dx;
                cur.dy += r.dy;
                None
            }
            _ => rel.take(),
        }
    }
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{seat_probe, DrmSeat, InputHub, SeatMode};

#[cfg(not(target_os = "linux"))]
mod stub;
#[cfg(not(target_os = "linux"))]
pub use stub::{DrmSeat, InputHub, SeatMode};

#[cfg(test)]
mod tests {
    use super::map::*;

    #[test]
    fn rel_and_buttons_decode() {
        assert_eq!(decode(EV_REL, REL_X, -3), Some(RawInput::Rel(Rel { dx: -3, dy: 0 })));
        assert_eq!(decode(EV_REL, REL_Y, 7), Some(RawInput::Rel(Rel { dx: 0, dy: 7 })));
        assert_eq!(
            decode(EV_KEY, BTN_LEFT, 1),
            Some(RawInput::Btn { btn: Btn::Left, down: true })
        );
        assert_eq!(
            decode(EV_KEY, BTN_LEFT, 0),
            Some(RawInput::Btn { btn: Btn::Left, down: false })
        );
        // автоповтор клавиши — считаем нажатием
        assert_eq!(
            decode(EV_KEY, 30, 2),
            Some(RawInput::Key { code: 30, down: true })
        );
        // колесо
        assert_eq!(
            decode(EV_REL, REL_WHEEL, 1),
            Some(RawInput::Btn { btn: Btn::WheelUp, down: true })
        );
        assert_eq!(decode(EV_REL, REL_WHEEL, -1), Some(RawInput::Btn { btn: Btn::WheelDown, down: true }));
        // служебное — игнор
        assert_eq!(decode(EV_SYN, 0, 0), None);
        assert_eq!(decode(0x0b, 0, 1), None);
    }

    #[test]
    fn motion_accumulates_until_syn() {
        let mut acc = None;
        assert_eq!(accumulate(&mut acc, RawInput::Rel(Rel { dx: 3, dy: 0 })), None);
        assert_eq!(accumulate(&mut acc, RawInput::Rel(Rel { dx: 4, dy: -2 })), None);
        // кнопка выступает разделителем пакета
        let done = accumulate(&mut acc, RawInput::Btn { btn: Btn::Left, down: true });
        assert_eq!(done, Some(Rel { dx: 7, dy: -2 }));
        assert_eq!(acc, None, "аккумулятор сброшен");
    }
}
