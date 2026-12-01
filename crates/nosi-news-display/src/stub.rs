//! Заглушка seat'а на не-Linux: API совпадает с Linux-версией, вызовы честно
//! возвращают ошибку — так демо и тесты собираются на Windows/CI без KMS.

use crate::map::RawInput;

#[derive(Debug, Clone, Copy)]
pub struct SeatMode {
    pub width: u32,
    pub height: u32,
}

pub struct DrmSeat {
    pub width: u32,
    pub height: u32,
}

impl DrmSeat {
    pub fn open(_pref: SeatMode) -> Result<Self, String> {
        Err("DRM/KMS доступен только на Linux (соберите на Linux-машине с /dev/dri/card0)".into())
    }
    pub fn grab_vt(&mut self) -> Result<(), String> {
        Err("VT только на Linux".into())
    }
    pub fn release_vt(&mut self) {}
    pub fn present(&mut self, _frame: &[u8]) -> Result<(), String> {
        Err("нет экрана".into())
    }
    pub fn mode_str(&self) -> String {
        "нет режима (не Linux)".into()
    }
}

pub struct InputHub;

impl InputHub {
    pub fn open() -> Result<Self, String> {
        Err("evdev доступен только на Linux".into())
    }
    pub fn device_count(&self) -> usize {
        0
    }
    pub fn poll(&mut self) -> Vec<RawInput> {
        Vec::new()
    }
}
