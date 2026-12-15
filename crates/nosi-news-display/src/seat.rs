//! `SeatBackend` — единственная точка, где ОС вообще важна.
//!
//! Всё остальное (сцена, камера, WM, рендер, протокол приложений, репликация)
//! от платформы не зависит. Бэкенд умеет три вещи: сказать размер экрана,
//! показать RGBA-кадр и отдать события ввода. Отсюда:
//!
//! * Linux — DRM/KMS + evdev (`DrmSeat`);
//! * Windows/macOS/что угодно с окном — `MinifbSeat` (feature `window`);
//! * headless/CI — `NullSeat` (кадры просто отбрасываются, ввод — из скрипта).

use crate::map::RawInput;
// SeatMode нужен только feature-пути окна (ниже); в headless-сборке не импортируем,
// чтобы не ловить unused_import в гейте clippy.
#[cfg(feature = "window")]
use crate::SeatMode;

/// Платформенный бэкенд дисплея и ввода.
pub trait SeatBackend {
    fn name(&self) -> &str;
    fn size(&self) -> (u32, u32);
    /// Показать кадр RGBA8 (`w*h*4`).
    fn present(&mut self, rgba: &[u8]) -> Result<(), String>;
    /// Забрать накопившийся ввод (не блокируясь).
    fn poll(&mut self) -> Vec<RawInput>;
    /// Пользователь попросил закрыть (Esc, крестик окна, VT-выход).
    fn close_requested(&self) -> bool {
        false
    }
}

/// Headless-бэкенд: печатает факт кадра, ввод подаётся извне.
#[derive(Debug, Default)]
pub struct NullSeat {
    pub w: u32,
    pub h: u32,
    pub frames: u64,
    pub last: Vec<u8>,
}

impl NullSeat {
    pub fn new(w: u32, h: u32) -> Self {
        Self { w, h, frames: 0, last: Vec::new() }
    }
}

impl SeatBackend for NullSeat {
    fn name(&self) -> &str {
        "null"
    }
    fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }
    fn present(&mut self, rgba: &[u8]) -> Result<(), String> {
        if rgba.len() != (self.w * self.h * 4) as usize {
            return Err(format!("кадр {} Б, нужно {} Б", rgba.len(), self.w * self.h * 4));
        }
        self.frames += 1;
        self.last.clear();
        self.last.extend_from_slice(rgba);
        Ok(())
    }
    fn poll(&mut self) -> Vec<RawInput> {
        Vec::new()
    }
}

/// Оконный бэкенд на minifb: одна и та же реализация для Windows/macOS/Linux-X11.
#[cfg(feature = "window")]
pub struct MinifbSeat {
    win: minifb::Window,
    w: u32,
    h: u32,
    buf: Vec<u32>,
    last_left: bool,
    last_pos: Option<(f32, f32)>,
    close: bool,
}

#[cfg(feature = "window")]
impl MinifbSeat {
    pub fn open(title: &str, mode: SeatMode) -> Result<Self, String> {
        use minifb::{Window, WindowOptions};
        let (w, h) = (mode.width.max(320), mode.height.max(200));
        let win = Window::new(title, w as usize, h as usize, WindowOptions { resize: true, ..Default::default() })
            .map_err(|e| format!("окно: {e}"))?;
        Ok(Self {
            win,
            w,
            h,
            buf: Vec::new(),
            last_left: false,
            last_pos: None,
            close: false,
        })
    }
}

#[cfg(feature = "window")]
impl SeatBackend for MinifbSeat {
    fn name(&self) -> &str {
        "minifb"
    }

    fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }

    fn present(&mut self, rgba: &[u8]) -> Result<(), String> {
        let need = (self.w as usize) * (self.h as usize);
        if rgba.len() != need * 4 {
            return Err(format!("кадр {} Б, нужно {} Б", rgba.len(), need * 4));
        }
        self.buf.clear();
        self.buf.reserve(need);
        for px in rgba.chunks_exact(4) {
            self.buf
                .push(((px[0] as u32) << 16) | ((px[1] as u32) << 8) | px[2] as u32);
        }
        self.win
            .update_with_buffer(&self.buf, self.w as usize, self.h as usize)
            .map_err(|e| format!("кадр: {e}"))
    }

    fn poll(&mut self) -> Vec<RawInput> {
        use crate::map::Btn;
        use minifb::{Key, KeyRepeat, MouseButton, MouseMode};

        let mut out = Vec::new();
        let (nw, nh) = self.win.get_size();
        self.w = nw.max(320) as u32;
        self.h = nh.max(200) as u32;
        if !self.win.is_open() || self.win.is_key_pressed(Key::Escape, KeyRepeat::No) {
            self.close = true;
        }

        if let Some((x, y)) = self.win.get_mouse_pos(MouseMode::Discard) {
            if let Some((px, py)) = self.last_pos {
                let (dx, dy) = ((x - px).round() as i32, (y - py).round() as i32);
                if dx != 0 || dy != 0 {
                    out.push(RawInput::Rel(crate::map::Rel { dx, dy }));
                }
            }
            self.last_pos = Some((x, y));
        }

        // minifb не отдаёт скролл одним вызовом на событие — читаем накопительно
        if let Some((_, dy)) = self.win.get_scroll_wheel() {
            if dy > 0.0 {
                out.push(RawInput::Btn { btn: Btn::WheelUp, down: true });
            } else if dy < 0.0 {
                out.push(RawInput::Btn { btn: Btn::WheelDown, down: true });
            }
        }

        let left = self.win.get_mouse_down(MouseButton::Left);
        if left != self.last_left {
            out.push(RawInput::Btn { btn: Btn::Left, down: left });
            self.last_left = left;
        }

        // стрелки/Home/Esc — в терминах evdev-кодов, как у seat'а на Linux
        for (key, code) in [
            (Key::Left, 105u16),
            (Key::Right, 106),
            (Key::Up, 103),
            (Key::Down, 108),
            (Key::Home, 102),
            (Key::Escape, 1),
            (Key::Tab, 15),
        ] {
            if self.win.is_key_pressed(key, KeyRepeat::No) {
                out.push(RawInput::Key { code, down: true });
            }
            if self.win.is_key_released(key) {
                out.push(RawInput::Key { code, down: false });
            }
        }
        out
    }

    fn close_requested(&self) -> bool {
        self.close
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_seat_checks_frame_size_and_counts() {
        let mut s = NullSeat::new(4, 3);
        assert_eq!(s.size(), (4, 3));
        assert!(s.present(&[0u8; 48]).is_ok());
        assert_eq!(s.frames, 1);
        assert_eq!(s.last.len(), 48);
        assert!(s.present(&[0u8; 47]).is_err(), "неверный размер кадра отвергнут");
        assert!(s.poll().is_empty());
        assert!(!s.close_requested());
    }
}
