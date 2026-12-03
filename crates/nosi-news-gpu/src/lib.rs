//! EGL-путь: аппаратный контекст и текстура плоскости.
//!
//! Зачем: сцена и текст рисуются софтом (детерминизм, golden-проверки), а видео,
//! 3D и игры хотят GPU. Контракт один — [`Plane`](nosi_news_render::plane::Plane):
//! буфер, прямоугольник, альфа, z. Здесь тот же буфер едет текстурой на GPU и
//! возвращается обратно, чтобы можно было сверить результат с CPU-референсом.
//!
//! Модуль включается фичей `egl` и не тянет зависимости при обычной сборке.
//! На машинах без EGL `Gpu::new()` вернёт ошибку — это штатный путь, а не паника.

use nosi_news_render::plane::Plane;

#[derive(Debug)]
pub enum GpuErr {
    /// Не нашлась библиотека/дисплей EGL.
    NoEgl(String),
    /// Конфигурация или контекст не создались.
    NoContext(String),
    /// Нет нужной GL-функции.
    NoProc(String),
    /// Буфер плоскости пустой или неверного размера.
    BadPlane,
    /// Функция вернула ошибку GL.
    Gl(String),
}

impl std::fmt::Display for GpuErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GpuErr::NoEgl(s) => write!(f, "EGL: {s}"),
            GpuErr::NoContext(s) => write!(f, "контекст: {s}"),
            GpuErr::NoProc(s) => write!(f, "GL-функция {s} недоступна"),
            GpuErr::BadPlane => write!(f, "плоскость: пустой или неверный буфер"),
            GpuErr::Gl(s) => write!(f, "GL: {s}"),
        }
    }
}

impl std::error::Error for GpuErr {}

#[cfg(feature = "egl")]
mod imp {
    use super::*;
    use khronos_egl as egl;
    use std::sync::Arc;

    type Egl = egl::DynamicInstance<egl::EGL1_5>;

    /// Процедуры GL, которые нам нужны для round-trip текстуры.
    struct Gl {
        gen_textures: unsafe extern "system" fn(i32, *mut u32),
        bind_texture: unsafe extern "system" fn(u32, u32),
        tex_image_2d: unsafe extern "system" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const std::ffi::c_void),
        gen_framebuffers: unsafe extern "system" fn(i32, *mut u32),
        bind_framebuffer: unsafe extern "system" fn(u32, u32),
        framebuffer_texture_2d: unsafe extern "system" fn(u32, u32, u32, u32, i32),
        read_pixels: unsafe extern "system" fn(i32, i32, i32, i32, u32, u32, *mut std::ffi::c_void),
        get_error: unsafe extern "system" fn() -> u32,
    }

    /// Аппаратный контекст: дисплей + поверхность + контекст EGL.
    pub struct Gpu {
        _egl: Arc<Egl>,
        display: egl::Display,
        surface: egl::Surface,
        context: egl::Context,
        gl: Gl,
        renderer: String,
    }

    unsafe fn proc<T>(egl: &Egl, _display: egl::Display, name: &str) -> Result<T, GpuErr> {
        let p = egl
            .get_proc_address(name)
            .ok_or_else(|| GpuErr::NoProc(name.to_string()))?;
        Ok(std::mem::transmute_copy(&p))
    }

    impl Gpu {
        /// Поднять контекст. Ошибка — нормальный исход на машине без видео.
        pub fn new() -> Result<Self, GpuErr> {
            let egl = unsafe { Egl::load_required() }.map_err(|e| GpuErr::NoEgl(e.to_string()))?;
            let egl = Arc::new(egl);
            let display = unsafe { egl.get_display(egl::DEFAULT_DISPLAY) }
                .ok_or_else(|| GpuErr::NoEgl("нет дисплея".into()))?;
            egl.initialize(display)
                .map_err(|e| GpuErr::NoEgl(format!("initialize: {e:?}")))?;

            let attrs = [
                egl::SURFACE_TYPE,
                egl::PBUFFER_BIT,
                egl::RENDERABLE_TYPE,
                egl::OPENGL_BIT,
                egl::NONE,
            ];
            let config = egl
                .choose_first_config(display, &attrs)
                .map_err(|e| GpuErr::NoContext(format!("choose_config: {e:?}")))?
                .ok_or_else(|| GpuErr::NoContext("нет подходящего конфига".into()))?;

            egl.bind_api(egl::OPENGL_API)
                .map_err(|e| GpuErr::NoContext(format!("bind_api: {e:?}")))?;
            let pb = [egl::WIDTH as i32, 64, egl::HEIGHT as i32, 64, egl::NONE as i32];
            let surface = egl
                .create_pbuffer_surface(display, config, &pb)
                .map_err(|e| GpuErr::NoContext(format!("pbuffer: {e:?}")))?;
            let ctx_attrs = [egl::CONTEXT_MAJOR_VERSION, 2, egl::NONE];
            let context = egl
                .create_context(display, config, None, &ctx_attrs)
                .map_err(|e| GpuErr::NoContext(format!("context: {e:?}")))?;
            egl.make_current(display, Some(surface), Some(surface), Some(context))
                .map_err(|e| GpuErr::NoContext(format!("make_current: {e:?}")))?;

            let gl = Gl {
                gen_textures: unsafe { proc(&egl, display, "glGenTextures")? },
                bind_texture: unsafe { proc(&egl, display, "glBindTexture")? },
                tex_image_2d: unsafe { proc(&egl, display, "glTexImage2D")? },
                gen_framebuffers: unsafe { proc(&egl, display, "glGenFramebuffers")? },
                bind_framebuffer: unsafe { proc(&egl, display, "glBindFramebuffer")? },
                framebuffer_texture_2d: unsafe { proc(&egl, display, "glFramebufferTexture2D")? },
                read_pixels: unsafe { proc(&egl, display, "glReadPixels")? },
                get_error: unsafe { proc(&egl, display, "glGetError")? },
            };

            let renderer = unsafe {
                let p = egl
                    .get_proc_address("glGetString")
                    .ok_or_else(|| GpuErr::NoProc("glGetString".into()))?;
                let f: unsafe extern "system" fn(u32) -> *const u8 = std::mem::transmute_copy(&p);
                let s = f(0x1F01 /* GL_RENDERER */);
                if s.is_null() {
                    "неизвестно".to_string()
                } else {
                    std::ffi::CStr::from_ptr(s as *const _).to_string_lossy().to_string()
                }
            };

            Ok(Gpu { _egl: egl, display, surface, context, gl, renderer })
        }

        pub fn renderer(&self) -> &str {
            &self.renderer
        }

        /// Отправить плоскость текстурой на GPU и прочитать её обратно.
        ///
        /// Это и есть проверяемое ядро GPU-пути: если байты вернулись побитово,
        /// значит контекст, загрузка RGBA и чтение работают на этом драйвере.
        pub fn roundtrip(&self, plane: &Plane) -> Result<Vec<u8>, GpuErr> {
            let (w, h) = (plane.src_w as i32, plane.src_h as i32);
            if w <= 0 || h <= 0 || plane.rgba.len() < (w * h * 4) as usize {
                return Err(GpuErr::BadPlane);
            }
            unsafe {
                let mut tex = 0u32;
                (self.gl.gen_textures)(1, &mut tex);
                (self.gl.bind_texture)(0x0DE1 /* GL_TEXTURE_2D */, tex);
                (self.gl.tex_image_2d)(
                    0x0DE1, 0, 0x1908 /* RGBA */, w, h, 0, 0x1908, 0x1401 /* UNSIGNED_BYTE */,
                    plane.rgba.as_ptr() as *const _,
                );
                let mut fbo = 0u32;
                (self.gl.gen_framebuffers)(1, &mut fbo);
                (self.gl.bind_framebuffer)(0x8D40 /* FRAMEBUFFER */, fbo);
                (self.gl.framebuffer_texture_2d)(0x8D40, 0x8CE0 /* COLOR_ATTACHMENT0 */, 0x0DE1, tex, 0);
                let mut out = vec![0u8; (w * h * 4) as usize];
                (self.gl.read_pixels)(0, 0, w, h, 0x1908, 0x1401, out.as_mut_ptr() as *mut _);
                let err = (self.gl.get_error)();
                if err != 0 {
                    return Err(GpuErr::Gl(format!("glGetError 0x{err:04x}")));
                }
                Ok(out)
            }
        }
    }

    impl Drop for Gpu {
        fn drop(&mut self) {
            let _ = self._egl.make_current(self.display, None, None, None);
            let _ = self._egl.destroy_context(self.display, self.context);
            let _ = self._egl.destroy_surface(self.display, self.surface);
            let _ = self._egl.terminate(self.display);
        }
    }
}

#[cfg(feature = "egl")]
pub use imp::Gpu;

/// Заглушка без фичи: интерфейс есть, GPU нет.
#[cfg(not(feature = "egl"))]
pub struct Gpu;

#[cfg(not(feature = "egl"))]
impl Gpu {
    pub fn new() -> Result<Self, GpuErr> {
        Err(GpuErr::NoEgl("сборка без feature `egl`".into()))
    }
    pub fn renderer(&self) -> &str {
        "нет (feature egl выключена)"
    }
    pub fn roundtrip(&self, _plane: &Plane) -> Result<Vec<u8>, GpuErr> {
        Err(GpuErr::NoEgl("сборка без feature `egl`".into()))
    }
}

#[cfg(all(test, feature = "egl", target_os = "linux"))]
mod tests {
    use super::*;

    fn checker(w: u32, h: u32) -> Plane {
        let mut v = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let on = (x + y) % 2 == 0;
                v.extend_from_slice(if on { &[255, 255, 255, 255] } else { &[0, 0, 0, 255] });
            }
        }
        Plane::new(w, h, v)
    }

    #[test]
    fn texture_roundtrip_on_gpu() {
        let gpu = match Gpu::new() {
            Ok(g) => g,
            Err(e) => {
                // На раннере без GPU/Mesa это не провал: честно печатаем, что проверить нечем.
                eprintln!("SKIP: EGL недоступен: {e}");
                return;
            }
        };
        eprintln!("EGL renderer: {}", gpu.renderer());
        let plane = checker(16, 16);
        let back = gpu.roundtrip(&plane).expect("roundtrip");
        assert_eq!(back.len(), plane.rgba.len());
        assert_eq!(back, plane.rgba, "текстура вернулась побитово");
    }
}
