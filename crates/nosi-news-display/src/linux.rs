//! Linux: настоящий seat — DRM/KMS dumb-buffer + evdev + VT (KD_GRAPHICS).

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::io::{AsRawFd, RawFd};

use drm::buffer::DrmFourcc;
use drm::control::{connector, crtc, dumbbuffer::DumbBuffer, framebuffer};
use drm::control::{Device as ControlDevice, Event, PageFlipFlags};
use drm::Device;

use crate::map::{RawInput, Btn};

const TTY: &str = "/dev/tty0";

/// Режим вывода.
#[derive(Debug, Clone, Copy)]
pub struct SeatMode {
    pub width: u32,
    pub height: u32,
}

struct Card(File);

impl AsRawFd for Card {
    fn as_raw_fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }
}

impl AsFd for Card {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

impl Device for Card {}
impl ControlDevice for Card {}

/// Экран: держит CRTC, коннектор, режим и два dumb-буфера (двойная буферизация).
pub struct DrmSeat {
    card: Card,
    crtc: crtc::Handle,
    connector: connector::Handle,
    mode: drm::control::Mode,
    buffers: [DumbBuffer; 2],
    fbs: [framebuffer::Handle; 2],
    front: usize,
    pub width: u32,
    pub height: u32,
    tty: Option<File>,
    saved_kd: Option<i64>,
}

fn err<E: std::fmt::Display>(what: &str, e: E) -> String {
    format!("{what}: {e}")
}

/// Краткий отчёт для `--doctor`: какую карту, коннектор, режим и CRTC выбрал бы
/// seat. Ничего не меняет на экране — только открывает узел и читает ресурсы.
pub fn seat_probe() -> Result<String, String> {
    let (_card, con, crtc, mode, node) = find_card(SeatMode { width: 0, height: 0 })?;
    Ok(format!(
        "card={node} connector={:?} mode={}x{}@{} crtc={:?}",
        con.handle(),
        mode.size().0,
        mode.size().1,
        mode.vrefresh(),
        crtc
    ))
}

/// Имя узла DRM-карты: `card0`, `card1`, … (не `renderD128`, не `controlD64`).
fn is_card_node(name: &str) -> bool {
    name.strip_prefix("card").map(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).unwrap_or(false)
}


/// Найти пригодную DRM-карту и её выход: подключённый коннектор, режим и CRTC.
///
/// Узел не всегда `card0`: на ноутбуках с AMD (Phoenix1) карта бывает `card1`,
/// и жёсткий `card0` давал `No such file or directory` — а `--session` в ответ
/// молча уходил в headless без картинки на экране. Поэтому перебираем все
/// `/dev/dri/card*` и берём первую, у которой есть подключённый коннектор.
fn find_card(pref: SeatMode) -> Result<(Card, connector::Info, crtc::Handle, drm::control::Mode, String), String> {
    let dir = std::fs::read_dir("/dev/dri").map_err(|e| format!("/dev/dri: {e}"))?;
    let mut cards: Vec<std::path::PathBuf> = dir
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().map(|n| is_card_node(&n.to_string_lossy())).unwrap_or(false))
        .collect();
    cards.sort();
    let mut last = "нет /dev/dri/card*".to_string();
    for path in cards {
        let shown = path.display().to_string();
        let file = match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(f) => f,
            Err(e) => {
                last = format!("{shown}: {e}");
                continue;
            }
        };
        let card = Card(file);
        if let Err(e) = card.set_client_capability(drm::ClientCapability::UniversalPlanes, true) {
            last = format!("{shown}: {}", err("set_client_capability", e));
            continue;
        }
        let res = match card.resource_handles() {
            Ok(r) => r,
            Err(e) => {
                last = format!("{shown}: {}", err("resource_handles", e));
                continue;
            }
        };
        let found = res
            .connectors()
            .iter()
            .filter_map(|c| card.get_connector(*c, false).ok())
            .find(|c| c.state() == connector::State::Connected);
        let Some(con) = found else {
            last = format!("{shown}: нет подключённого коннектора");
            continue;
        };
        let modes = con.modes();
        if modes.is_empty() {
            last = format!("{shown}: у коннектора нет режимов");
            continue;
        }
        // предпочитаем запрошенный размер, иначе первый режим
        let mode = modes
            .iter()
            .find(|m| m.size() == (pref.width as u16, pref.height as u16))
            .copied()
            .unwrap_or(modes[0]);
        // CRTC: предпочитаем тот, что привязан к энкодеру коннектора, иначе первый
        let crtc = con
            .encoders()
            .iter()
            .filter_map(|e| card.get_encoder(*e).ok())
            .find_map(|enc| enc.crtc())
            .or_else(|| res.crtcs().first().copied())
            .ok_or_else(|| format!("{shown}: нет CRTC"))?;
        return Ok((card, con, crtc, mode, shown));
    }
    Err(format!("нет пригодной DRM-карты: {last}"))
}

impl DrmSeat {
    /// Открыть карту, выбрать режим (первый предпочтительный у первого
    /// подключённого коннектора), создать два буфера и вывести первый кадр.
    pub fn open(pref: SeatMode) -> Result<Self, String> {
        let (card, con, crtc_handle, mode, _node) = find_card(pref)?;
        let (w, h) = mode.size();

        let db0 = card
            .create_dumb_buffer((w as u32, h as u32), DrmFourcc::Xrgb8888, 32)
            .map_err(|e| err("create_dumb_buffer", e))?;
        let db1 = card
            .create_dumb_buffer((w as u32, h as u32), DrmFourcc::Xrgb8888, 32)
            .map_err(|e| err("create_dumb_buffer", e))?;
        let fb0 = card.add_framebuffer(&db0, 32, 32).map_err(|e| err("add_framebuffer", e))?;
        let fb1 = card.add_framebuffer(&db1, 32, 32).map_err(|e| err("add_framebuffer", e))?;

        card.set_crtc(crtc_handle, Some(fb0), (0, 0), &[con.handle()], Some(mode))
            .map_err(|e| err("set_crtc", e))?;

        // Аппаратный курсор KMS живёт отдельно от нашего кадра: если его не
        // погасить, на экране остаётся «системный» курсор, который стоит на
        // месте, пока наш крестик едет. Гасим сразу после режима — до первого
        // кадра — и повторяем при каждом present (VT может вернуть его).
        // `set_cursor` помечен deprecated в пользу плоскости курсора, но нам нужно
        // именно выключить устаревший курсор: плоскость потребовала бы своей
        // аллокации и хореографии ради «ничего не показывать».
        #[allow(deprecated)]
        let _ = card.set_cursor(crtc_handle, None::<&DumbBuffer>);

        Ok(DrmSeat {
            card,
            crtc: crtc_handle,
            connector: con.handle(),
            mode,
            buffers: [db0, db1],
            fbs: [fb0, fb1],
            front: 0,
            width: w as u32,
            height: h as u32,
            tty: None,
            saved_kd: None,
        })
    }

    /// Погасить аппаратный курсор KMS. Безопасно вызывать сколько угодно раз:
    /// `set_cursor(None)` просто очищает плоскость курсора.
    pub fn hide_hardware_cursor(&mut self) {
        #[allow(deprecated)]
        let _ = self.card.set_cursor(self.crtc, None::<&DumbBuffer>);
    }

    /// Захватить VT в графический режим (KD_GRAPHICS): консольный текст больше
    /// не затирает кадр. Возвращает ошибку, если нет прав на /dev/tty0 —
    /// в этом случае работаем без VT (например, из уже графической сессии).
    pub fn grab_vt(&mut self) -> Result<(), String> {
        // `/dev/tty0` — текущая активная VT (только root). В сессии, которую
        // поднял display manager, logind отдаёт пользователю его собственную
        // VT (`/dev/ttyN`), а номер лежит в XDG_VTNR. Поэтому сначала пробуем
        // tty0, затем свою VT — иначе на обычном пользователе KD_GRAPHICS
        // никогда не ставится.
        let mut candidates = vec![TTY.to_string()];
        if let Ok(v) = std::env::var("XDG_VTNR") {
            if !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()) {
                candidates.push(format!("/dev/tty{v}"));
            }
        }
        let mut tty_file = None;
        let mut last_err = String::new();
        for cand in &candidates {
            match OpenOptions::new().read(true).write(true).open(cand) {
                Ok(f) => {
                    tty_file = Some(f);
                    break;
                }
                Err(e) => last_err = format!("{cand}: {e}"),
            }
        }
        let tty = match tty_file {
            Some(f) => f,
            None => return Err(last_err),
        };
        let fd = tty.as_raw_fd();
        let mut kd: libc::c_int = 0;
        // KDGKBMODE = 0x4B44, KDSKBMODE = 0x4B45, K_OFF = 0x04, K_XLATE = 0x01
        // KDSETMODE = 0x4B3A, KD_GRAPHICS = 0x1
        unsafe {
            if libc::ioctl(fd, 0x4B44, &mut kd) != 0 {
                return Err("KDGKBMODE не поддержан".into());
            }
        }
        self.saved_kd = Some(kd as i64);
        unsafe {
            let off: libc::c_int = 0x04; // K_OFF — клавиатуру забирает compositor
            libc::ioctl(fd, 0x4B45, off);
            let graphics: libc::c_int = 0x1;
            libc::ioctl(fd, 0x4B3A, graphics);
        }
        self.tty = Some(tty);
        Ok(())
    }

    /// Вернуть консоль (KD_TEXT) и клавиатуру в XLATE — вызывать на выходе,
    /// иначе после падения остаётся чёрный экран без ввода.
    pub fn release_vt(&mut self) {
        if let Some(tty) = self.tty.take() {
            let fd = tty.as_raw_fd();
            unsafe {
                let text: libc::c_int = 0x0; // KD_TEXT
                libc::ioctl(fd, 0x4B3A, text);
                let xlate: libc::c_int = 0x01; // K_XLATE
                libc::ioctl(fd, 0x4B45, xlate);
            }
        }
    }

    /// Записать кадр (XRGB8888, `width*height*4` байт) в задний буфер и
    /// поднять его page flip'ом, дождавшись события.
    pub fn present(&mut self, frame: &[u8]) -> Result<(), String> {
        let need = (self.width * self.height * 4) as usize;
        if frame.len() != need {
            return Err(format!("кадр {} Б, нужно {need} Б", frame.len()));
        }
        let back = 1 - self.front;
        {
            let mut map = self
                .card
                .map_dumb_buffer(&mut self.buffers[back])
                .map_err(|e| err("map_dumb_buffer", e))?;
            let dst = map.as_mut();
            dst[..need].copy_from_slice(frame);
        }
        // VT-переключение возвращает курсор консоли — гасим его на каждом кадре.
        self.hide_hardware_cursor();
        self.card
            .page_flip(self.crtc, self.fbs[back], PageFlipFlags::EVENT, None)
            .map_err(|e| err("page_flip", e))?;
        self.front = back;
        self.wait_vblank()
    }

    /// Ждём page-flip событие (vblank): без него следующий flip получит EBUSY.
    fn wait_vblank(&mut self) -> Result<(), String> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(100);
        loop {
            let events = self.card.receive_events().map_err(|e| err("receive_events", e))?;
            let mut got = false;
            for ev in events {
                if let Event::PageFlip(_) = ev {
                    got = true;
                }
            }
            if got {
                return Ok(());
            }
            if std::time::Instant::now() > deadline {
                return Ok(()); // таймаут не фатален: следующий flip может пройти
            }
            let mut pfd = libc::pollfd { fd: self.card.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            unsafe {
                libc::poll(&mut pfd, 1, 20);
            }
        }
    }

    pub fn mode_str(&self) -> String {
        format!("{}x{}@{}", self.mode.size().0, self.mode.size().1, self.mode.vrefresh())
    }

    pub fn connector(&self) -> connector::Handle {
        self.connector
    }
}

impl Drop for DrmSeat {
    fn drop(&mut self) {
        self.release_vt();
    }
}

/// Ввод: все клавиатуры и мыши из /dev/input, неблокирующее чтение.
pub struct InputHub {
    devices: Vec<evdev::Device>,
    pending: VecDeque<RawInput>,
}

impl InputHub {
    /// Открыть все устройства, которые умеют EV_KEY/EV_REL.
    pub fn open() -> Result<Self, String> {
        let mut devices = Vec::new();
        let entries = std::fs::read_dir("/dev/input").map_err(|e| format!("/dev/input: {e}"))?;
        for ent in entries.flatten() {
            let name = ent.file_name();
            if !name.to_string_lossy().starts_with("event") {
                continue;
            }
            match evdev::Device::open(ent.path()) {
                Ok(d) => devices.push(d),
                Err(_) => continue, // нет прав — пропускаем устройство, не падаем
            }
        }
        if devices.is_empty() {
            return Err("нет доступных устройств ввода (нужна группа input или seatd)".into());
        }
        Ok(InputHub { devices, pending: VecDeque::new() })
    }

    pub fn device_count(&self) -> usize {
        self.devices.len()
    }

    /// Собрать события со всех устройств (не блокируясь).
    pub fn poll(&mut self) -> Vec<RawInput> {
        let mut out = Vec::new();
        for dev in &mut self.devices {
            while let Ok(events) = dev.fetch_events() {
                let mut got = false;
                for ev in events {
                    got = true;
                    let t = ev.event_type().0;
                    let c = ev.code();
                    let v = ev.value();
                    if let Some(r) = crate::map::decode(t, c, v) {
                        out.push(r);
                    }
                }
                if !got {
                    break;
                }
            }
        }
        while let Some(p) = self.pending.pop_front() {
            out.push(p);
        }
        out
    }

    /// Перевод кнопок в термины WM.
    pub fn btn_of(r: RawInput) -> Option<(Btn, bool)> {
        match r {
            RawInput::Btn { btn, down } => Some((btn, down)),
            _ => None,
        }
    }
}

impl crate::seat::SeatBackend for DrmSeat {
    fn name(&self) -> &str {
        "drm"
    }

    fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn present(&mut self, rgba: &[u8]) -> Result<(), String> {
        // KMS ждёт XRGB8888: переставляем байты
        let mut xrgb = Vec::with_capacity(rgba.len());
        for px in rgba.as_chunks::<4>().0 {
            xrgb.extend_from_slice(&[px[2], px[1], px[0], 0xFF]);
        }
        DrmSeat::present(self, &xrgb)
    }

    fn poll(&mut self) -> Vec<RawInput> {
        Vec::new() // ввод в Linux-сессии собирает InputHub (evdev)
    }
}

#[cfg(test)]
mod tests {
    use super::is_card_node;

    #[test]
    fn card_node_filter_matches_only_primary_nodes() {
        assert!(is_card_node("card0"));
        assert!(is_card_node("card1"));
        assert!(is_card_node("card12"));
        assert!(!is_card_node("renderD128"));
        assert!(!is_card_node("card"));
        assert!(!is_card_node("cardX"));
        assert!(!is_card_node("controlD64"));
    }
}
