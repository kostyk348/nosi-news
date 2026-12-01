//! Wayland-эндпоинт NeWS-композитора (Linux).
//!
//! Зачем: без Wayland-сервера на нашем холсте не запустится ни одно чужое
//! приложение, включая X11-программы (им нужен Xwayland, а он — Wayland-клиент).
//! Здесь минимальный, но настоящий протокол:
//!
//! * `wl_compositor` → `wl_surface` (create/attach/commit);
//! * `wl_shm` + `wl_shm_pool` + `wl_buffer` (пиксели от клиента);
//! * буфер клиента по `commit` превращается в **Portal-узел** нашей сцены.
//!
//! Чего пока нет (честно): `xdg_shell` (нужен, чтобы окна становились toplevel),
//! `wl_seat` (клавиатура/мышь клиенту), `wl_output`, `wl_subcompositor`,
//! `xdg_decoration`. Это следующие шаги; без `xdg_shell` Xwayland не стартует.

#[cfg(target_os = "linux")]
mod server;

#[cfg(target_os = "linux")]
pub use server::{Host, HostError};

#[cfg(not(target_os = "linux"))]
mod stub;
#[cfg(not(target_os = "linux"))]
pub use stub::{Host, HostError};
