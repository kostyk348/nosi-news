//! Захват чужих окон как пиксельных буферов — «мост» к приложениям ОС.
//!
//! На Linux эту роль играет Xwayland (протокол X11). На Windows протокола нет,
//! поэтому окно забирается как пиксели: `PrintWindow(PW_RENDERFULLCONTENT)` —
//! рендер окна в память, даже если оно перекрыто. Дальше буфер идёт в тот же
//! Portal-узел, что и `wl_shm`-поверхности.
//!
//! Ограничение, которое надо знать: **ввод не пробрасывается**. Клик в Portal
//! не уходит в чужое окно (для этого нужны хуки уровня ОС). Смотреть — да,
//! управлять — пока нет; это следующий шаг моста.

/// Пиксельный кадр чужого окна (RGBA8, построчно).
#[derive(Debug, Clone)]
pub struct Captured {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    pub title: String,
}

impl Captured {
    pub fn is_empty(&self) -> bool {
        self.rgba.iter().all(|b| *b == 0)
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::Captured;
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use winapi::shared::windef::{HBITMAP, HDC, HWND};
    use winapi::um::wingdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
    };
    use winapi::um::winuser::{
        EnumWindows, GetDC, GetWindowRect, GetWindowTextW, GetWindowTextLengthW, IsWindowVisible,
        PrintWindow, ReleaseDC, PW_RENDERFULLCONTENT,
    };

    extern "system" fn enum_cb(hwnd: HWND, lparam: winapi::shared::minwindef::LPARAM) -> i32 {
        unsafe {
            let ctx = &mut *(lparam as *mut EnumCtx);
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return 1;
            }
            let mut buf = vec![0u16; (len + 1) as usize];
            let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if n <= 0 {
                return 1;
            }
            let title = OsString::from_wide(&buf[..n as usize])
                .to_string_lossy()
                .to_string();
            if title.to_lowercase().contains(&ctx.needle.to_lowercase()) {
                ctx.found = Some(hwnd);
                return 0; // остановиться
            }
        }
        1
    }

    struct EnumCtx {
        needle: String,
        found: Option<HWND>,
    }

    /// Найти видимое окно, в заголовке которого есть подстрока.
    pub fn find_window(needle: &str) -> Option<HWND> {
        let mut ctx = EnumCtx { needle: needle.to_string(), found: None };
        unsafe {
            EnumWindows(Some(enum_cb), &mut ctx as *mut EnumCtx as isize);
        }
        ctx.found
    }

    fn read_bitmap(mem: HDC, bmp: HBITMAP, w: u32, h: u32) -> Option<Vec<u8>> {
        unsafe {
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w as i32;
            // отрицательная высота = сверху вниз (как в кадре)
            bi.bmiHeader.biHeight = -(h as i32);
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            bi.bmiHeader.biCompression = BI_RGB;

            let mut bgra = vec![0u8; (w * h * 4) as usize];
            let got = GetDIBits(
                mem,
                bmp,
                0,
                h,
                bgra.as_mut_ptr() as *mut _,
                &mut bi,
                DIB_RGB_COLORS,
            );
            if got == 0 {
                return None;
            }
            // BGRA -> RGBA, альфу ставим непрозрачной
            let mut rgba = Vec::with_capacity(bgra.len());
            for px in bgra.chunks_exact(4) {
                rgba.extend_from_slice(&[px[2], px[1], px[0], 0xFF]);
            }
            Some(rgba)
        }
    }

    /// Снять окно целиком (`PW_RENDERFULLCONTENT` умеет и перекрытые окна).
    pub fn capture_hwnd(hwnd: HWND) -> Option<Captured> {
        unsafe {
            let mut rect: winapi::shared::windef::RECT = std::mem::zeroed();
            if GetWindowRect(hwnd, &mut rect) == 0 {
                return None;
            }
            let w = (rect.right - rect.left).max(1) as u32;
            let h = (rect.bottom - rect.top).max(1) as u32;

            let src = GetDC(hwnd);
            let mem = CreateCompatibleDC(src);
            let bmp = CreateCompatibleBitmap(src, w as i32, h as i32);
            let old = SelectObject(mem, bmp as *mut _);
            let ok = PrintWindow(hwnd, mem, PW_RENDERFULLCONTENT);
            let rgba = read_bitmap(mem, bmp, w, h);
            SelectObject(mem, old);
            DeleteObject(bmp as *mut _);
            DeleteDC(mem);
            ReleaseDC(hwnd, src);

            let rgba = rgba?;
            if ok == 0 && rgba.iter().all(|b| *b == 0) {
                return None; // окно запрещает захват (защищённое содержимое)
            }
            Some(Captured { w, h, rgba, title: window_title(hwnd) })
        }
    }

    pub fn window_title(hwnd: HWND) -> String {
        unsafe {
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; (len + 1) as usize];
            let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            OsString::from_wide(&buf[..n.max(0) as usize])
                .to_string_lossy()
                .to_string()
        }
    }

    /// Снять весь экран (для проверки моста без поиска окна).
    pub fn capture_screen() -> Option<Captured> {
        unsafe {
            let w = winapi::um::winuser::GetSystemMetrics(winapi::um::winuser::SM_CXSCREEN) as u32;
            let h = winapi::um::winuser::GetSystemMetrics(winapi::um::winuser::SM_CYSCREEN) as u32;
            let src = GetDC(std::ptr::null_mut());
            let mem = CreateCompatibleDC(src);
            let bmp = CreateCompatibleBitmap(src, w as i32, h as i32);
            let old = SelectObject(mem, bmp as *mut _);
            let ok = BitBlt(mem, 0, 0, w as i32, h as i32, src, 0, 0, SRCCOPY);
            let rgba = read_bitmap(mem, bmp, w, h);
            SelectObject(mem, old);
            DeleteObject(bmp as *mut _);
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), src);
            if ok == 0 {
                return None;
            }
            Some(Captured { w, h, rgba: rgba?, title: "DESKTOP".into() })
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::{capture_hwnd, capture_screen, find_window, window_title};

#[cfg(not(target_os = "windows"))]
mod stub {
    use super::Captured;

    pub fn find_window(_needle: &str) -> Option<usize> {
        None
    }
    pub fn capture_hwnd(_hwnd: usize) -> Option<Captured> {
        None
    }
    pub fn capture_screen() -> Option<Captured> {
        None
    }
    pub fn window_title(_hwnd: usize) -> String {
        String::new()
    }
}

#[cfg(not(target_os = "windows"))]
pub use stub::{capture_hwnd, capture_screen, find_window, window_title};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_detection_works() {
        let c = Captured { w: 2, h: 2, rgba: vec![0; 16], title: "x".into() };
        assert!(c.is_empty());
        let c2 = Captured { w: 2, h: 2, rgba: vec![9; 16], title: "y".into() };
        assert!(!c2.is_empty());
    }
}
