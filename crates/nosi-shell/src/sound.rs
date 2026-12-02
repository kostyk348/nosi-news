//! Звук уведомлений: тонкая абстракция, чтобы шелл не зависел от платформы.
//!
//! Windows — системный `MessageBeep` (без ассетов и кодеков);
//! Linux/CI — заглушка (в DRM-сессии появится ALSA/PipeWire-бэкенд).

/// Что озвучиваем.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    Startup,
    Notify,
    Warn,
    Error,
}

pub trait SoundBackend {
    fn play(&mut self, s: Sound);
}

/// Заглушка: считает вызовы (для тестов и headless).
#[derive(Debug, Default)]
pub struct NullSound {
    pub played: Vec<Sound>,
}

impl SoundBackend for NullSound {
    fn play(&mut self, s: Sound) {
        self.played.push(s);
    }
}

/// Windows: системные звуки через `MessageBeep`.
#[cfg(target_os = "windows")]
pub struct SystemSound;

#[cfg(target_os = "windows")]
impl SoundBackend for SystemSound {
    fn play(&mut self, s: Sound) {
        use winapi::um::winuser::{
            MessageBeep, MB_ICONASTERISK, MB_ICONERROR, MB_ICONEXCLAMATION, MB_OK,
        };
        let kind = match s {
            Sound::Startup => MB_OK,
            Sound::Notify => MB_ICONASTERISK,
            Sound::Warn => MB_ICONEXCLAMATION,
            Sound::Error => MB_ICONERROR,
        };
        unsafe {
            MessageBeep(kind);
        }
    }
}

/// Не-Windows: тишина (сессия на Linux получит отдельный бэкенд).
#[cfg(not(target_os = "windows"))]
pub struct SystemSound;

#[cfg(not(target_os = "windows"))]
impl SoundBackend for SystemSound {
    fn play(&mut self, _s: Sound) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_backend_records_calls() {
        let mut s = NullSound::default();
        s.play(Sound::Notify);
        s.play(Sound::Error);
        assert_eq!(s.played, vec![Sound::Notify, Sound::Error]);
    }
}
