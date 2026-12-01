//! Заглушка Wayland-хоста на не-Linux.

#[derive(Debug)]
pub enum HostError {
    Unsupported,
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Wayland-эндпоинт доступен только на Linux")
    }
}

impl std::error::Error for HostError {}

pub struct Host;

impl Host {
    pub fn new() -> Result<Self, HostError> {
        Err(HostError::Unsupported)
    }
    pub fn dispatch(&mut self) -> Result<usize, HostError> {
        Err(HostError::Unsupported)
    }
}
