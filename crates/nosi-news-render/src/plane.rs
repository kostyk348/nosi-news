//! Плоскости (plane model) — то, как GPU-путь встроится в наш рендер.
//!
//! Композитор давно умеет рисовать всё сам, но видео, 3D и игры хотят
//! аппаратный путь: готовый буфер накладывается поверх сцены с масштабом,
//! альфой и порядком. Здесь — модель и CPU-референс: он даёт **точный**
//! результат, с которым потом сверяется EGL/DRM-бэкенд (`--planes-demo`).
//!
//! Смысл в том, чтобы интерфейс плоскостей не зависел от API: `Plane` —
//! это (буфер, прямоугольник, z, alpha). Замена CPU на EGL не меняет сцену.

/// Одна аппаратная плоскость: буфер + куда и как его положить.
#[derive(Debug, Clone)]
pub struct Plane {
    /// Источник: RGBA8, построчно.
    pub rgba: Vec<u8>,
    pub src_w: u32,
    pub src_h: u32,
    /// Куда кладём в кадре (экранные координаты).
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// Порядок: меньше — ниже.
    pub z: i32,
    /// 0..=255; 255 — непрозрачно.
    pub alpha: u8,
}

impl Plane {
    pub fn new(src_w: u32, src_h: u32, rgba: Vec<u8>) -> Self {
        Self {
            rgba,
            src_w,
            src_h,
            x: 0,
            y: 0,
            w: src_w as i32,
            h: src_h as i32,
            z: 0,
            alpha: 255,
        }
    }

    pub fn at(mut self, x: i32, y: i32, w: i32, h: i32) -> Self {
        self.x = x;
        self.y = y;
        self.w = w;
        self.h = h;
        self
    }

    pub fn z(mut self, z: i32) -> Self {
        self.z = z;
        self
    }

    pub fn with_alpha(mut self, alpha: u8) -> Self {
        self.alpha = alpha;
        self
    }
}

/// Наложить плоскости на кадр в порядке z (нижние раньше).
///
/// Сложность — O(сумма площадей плоскостей): для видео-плоскости это размер
/// кадра, никаких аллокаций сверх кадра. Масштаб — nearest: на CPU важнее
/// детерминизм (golden-проверки), а GPU сделает bilinear сам.
pub fn composite(frame: &mut crate::Frame, planes: &[Plane]) -> usize {
    let mut order: Vec<&Plane> = planes.iter().collect();
    order.sort_by_key(|p| p.z);
    let mut drawn = 0;
    for p in order {
        if p.w <= 0 || p.h <= 0 || p.src_w == 0 || p.src_h == 0 {
            continue;
        }
        let a = p.alpha as u32;
        for dy in 0..p.h {
            let fy = p.y + dy;
            if fy < 0 || fy >= frame.h as i32 {
                continue;
            }
            let sy = (dy as u64 * p.src_h as u64 / p.h as u64) as u32;
            for dx in 0..p.w {
                let fx = p.x + dx;
                if fx < 0 || fx >= frame.w as i32 {
                    continue;
                }
                let sx = (dx as u64 * p.src_w as u64 / p.w as u64) as u32;
                let si = ((sy * p.src_w + sx) * 4) as usize;
                if si + 4 > p.rgba.len() {
                    continue;
                }
                let di = ((fy as u32 * frame.w + fx as u32) * 4) as usize;
                let src = &p.rgba[si..si + 4];
                if a == 255 {
                    frame.rgba[di..di + 4].copy_from_slice(src);
                } else {
                    for (c, &sc) in src.iter().take(3).enumerate() {
                        let s = sc as u32;
                        let d = frame.rgba[di + c] as u32;
                        frame.rgba[di + c] = ((s * a + d * (255 - a)) / 255) as u8;
                    }
                    frame.rgba[di + 3] = 255;
                }
            }
        }
        drawn += 1;
    }
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Frame;

    fn solid(w: u32, h: u32, color: [u8; 3]) -> Vec<u8> {
        let mut v = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            v.extend_from_slice(&[color[0], color[1], color[2], 255]);
        }
        v
    }

    #[test]
    fn opaque_plane_overwrites_area_only() {
        let mut f = Frame::new(10, 10);
        f.rect(0, 0, 10, 10, [0, 0, 0]);
        let p = Plane::new(2, 2, solid(2, 2, [255, 0, 0])).at(3, 3, 2, 2);
        assert_eq!(composite(&mut f, &[p]), 1);
        let px = |x: usize, y: usize| {
            let i = (y * 10 + x) * 4;
            [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2]]
        };
        assert_eq!(px(3, 3), [255, 0, 0], "в прямоугольнике — цвет плоскости");
        assert_eq!(px(2, 2), [0, 0, 0], "снаружи не тронуто");
    }

    #[test]
    fn alpha_blends_halfway() {
        let mut f = Frame::new(2, 2);
        f.rect(0, 0, 2, 2, [0, 0, 0]);
        let p = Plane::new(1, 1, solid(1, 1, [255, 255, 255]))
            .at(0, 0, 2, 2)
            .with_alpha(128);
        composite(&mut f, &[p]);
        let v = f.rgba[0];
        assert!((126..=130).contains(&v), "полупрозрачность: {v}");
    }

    #[test]
    fn z_order_decides_who_is_on_top() {
        let mut f = Frame::new(2, 2);
        f.rect(0, 0, 2, 2, [0, 0, 0]);
        let red = Plane::new(2, 2, solid(2, 2, [255, 0, 0])).z(5);
        let green = Plane::new(2, 2, solid(2, 2, [0, 255, 0])).z(1);
        let blue = Plane::new(2, 2, solid(2, 2, [0, 0, 255])).z(9);
        // порядок в массиве не важен — важен z
        composite(&mut f, &[red, blue, green]);
        assert_eq!(&f.rgba[0..4], &[0, 0, 255, 255], "верхний по z — синий");
    }

    #[test]
    fn scaling_and_clipping_do_not_panic() {
        let mut f = Frame::new(8, 8);
        let p = Plane::new(2, 2, solid(2, 2, [1, 2, 3])).at(-3, -3, 20, 20);
        assert_eq!(composite(&mut f, &[p]), 1);
        let empty = Plane::new(0, 0, vec![]);
        assert_eq!(composite(&mut f, &[empty]), 0, "пустая плоскость пропущена");
    }
}
