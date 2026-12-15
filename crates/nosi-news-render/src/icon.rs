//! Иконка продукта: изометрический стек слоёв (5 уровней N-OSI, окна на верхнем).
//!
//! Вшита как сырой RGBA (256×256), масштабируется nearest-neighbor — в HUD она
//! 20–24 px, поэтому сглаживание всё равно съест детали.

use crate::Frame;

pub const ICON: &[u8] = include_bytes!("../assets/icon-256.rgba");
pub const SIDE: u32 = 256;

/// Ниже этого размера иконка живёт в баре и обязана читаться на почти чёрном фоне.
const SMALL: i32 = 28;
/// Пол яркости для мелких размеров: нижние «плиты» не должны сливаться с панелью.
const SMALL_FLOOR: f32 = 96.0;
/// Насколько сильно подтягиваем тёмные пиксели к полу (0..1).
const SMALL_LIFT: f32 = 0.75;

fn luminance(rgb: [u8; 3]) -> f32 {
    0.299 * rgb[0] as f32 + 0.587 * rgb[1] as f32 + 0.114 * rgb[2] as f32
}

/// Средний цвет блока источника: при уменьшении 256 → 22 соседние точки
/// усредняются, иначе тонкие линии нижних слоёв просто пропадают.
fn box_average(sx0: u32, sy0: u32, sx1: u32, sy1: u32) -> [u8; 4] {
    let (mut r, mut g, mut b, mut a) = (0u32, 0u32, 0u32, 0u32);
    let mut count = 0u32;
    for sy in sy0..sx1.max(sy1).min(SIDE).max(sy0 + 1) {
        for sx in sx0..sx1 {
            let si = ((sy * SIDE + sx) * 4) as usize;
            r += ICON[si] as u32;
            g += ICON[si + 1] as u32;
            b += ICON[si + 2] as u32;
            a += ICON[si + 3] as u32;
            count += 1;
        }
    }
    if count == 0 {
        return [0, 0, 0, 0];
    }
    [
        (r / count) as u8,
        (g / count) as u8,
        (b / count) as u8,
        (a / count) as u8,
    ]
}

/// Нарисовать иконку в квадрат `size` с левым верхним углом (x, y).
pub fn draw(f: &mut Frame, x: i32, y: i32, size: i32) {
    if size <= 0 {
        return;
    }
    let step = (SIDE as f32 / size as f32).max(1.0);
    let small = size <= SMALL;
    for dy in 0..size {
        let sy0 = (dy as f32 * step) as u32;
        let sy1 = (((dy + 1) as f32 * step).ceil() as u32).clamp(sy0 + 1, SIDE);
        for dx in 0..size {
            let sx0 = (dx as f32 * step) as u32;
            let sx1 = (((dx + 1) as f32 * step).ceil() as u32).clamp(sx0 + 1, SIDE);
            let [mut r, mut g, mut b, alpha] = box_average(sx0, sy0, sx1, sy1);
            let a = alpha as f32 / 255.0;
            if a <= 0.02 {
                continue;
            }
            if small {
                // Подтягиваем тёмные слои к «стальному» полу: на панели [5,6,8]
                // иначе нижние плиты неотличимы от фона.
                let lum = luminance([r, g, b]);
                if lum < SMALL_FLOOR {
                    let k = ((SMALL_FLOOR - lum) / SMALL_FLOOR) * SMALL_LIFT;
                    let lift = |value: u8| -> u8 {
                        (value as f32 + (SMALL_FLOOR - value as f32) * k).round().clamp(0.0, 255.0) as u8
                    };
                    r = lift(r);
                    g = lift(g);
                    b = lift(b);
                }
            }
            let px = x + dx;
            let py = y + dy;
            if px < 0 || py < 0 || px >= f.w as i32 || py >= f.h as i32 {
                continue;
            }
            let i = ((py as u32 * f.w + px as u32) * 4) as usize;
            let src = [r, g, b];
            for (c, &sc) in src.iter().enumerate() {
                f.rgba[i + c] = (sc as f32 * a + f.rgba[i + c] as f32 * (1.0 - a)) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_icon_stays_readable_on_the_bar() {
        // Панель бара — [5, 6, 8]; иконка 22 px не должна в неё «проваливаться».
        let bar = [5u8, 6, 8];
        let mut f = Frame::new(48, 40);
        f.rect(0, 0, 48, 40, bar);
        draw(&mut f, 10, 8, 22);

        let mut visible = 0;
        let mut brightest = 0.0f32;
        for pixel in f.rgba.as_chunks::<4>().0 {
            let rgb = [pixel[0], pixel[1], pixel[2]];
            if rgb == bar {
                continue;
            }
            let lum = luminance(rgb);
            brightest = brightest.max(lum);
            if lum >= luminance(bar) + 40.0 {
                visible += 1;
            }
        }
        assert!(visible > 40, "читаемых пикселей слишком мало: {visible}");
        assert!(brightest > 110.0, "иконка слишком тёмная: {brightest:.1}");
    }

    #[test]
    fn box_downscale_beats_nearest_on_contrast() {
        // Усреднение сохраняет тонкие линии: у результата больше различимых
        // оттенков, чем у ближайшего соседа.
        let mut boxed = Frame::new(32, 32);
        draw(&mut boxed, 0, 0, 22);

        let mut nearest = Frame::new(32, 32);
        for dy in 0..22 {
            for dx in 0..22 {
                let sx = (dx as u32 * SIDE / 22).min(SIDE - 1);
                let sy = (dy as u32 * SIDE / 22).min(SIDE - 1);
                let si = ((sy * SIDE + sx) * 4) as usize;
                let i = ((dy as u32 * 32 + dx as u32) * 4) as usize;
                nearest.rgba[i..i + 4].copy_from_slice(&ICON[si..si + 4]);
            }
        }
        let distinct = |frame: &Frame| -> usize {
            let mut seen = std::collections::HashSet::new();
            for pixel in frame.rgba.as_chunks::<4>().0 {
                if pixel[3] == 0 {
                    continue;
                }
                seen.insert([pixel[0] / 8, pixel[1] / 8, pixel[2] / 8]);
            }
            seen.len()
        };
        assert!(
            distinct(&boxed) > distinct(&nearest),
            "усреднение не дало больше оттенков: {} против {}",
            distinct(&boxed),
            distinct(&nearest)
        );
    }

    #[test]
    fn icon_draws_within_bounds_and_has_pixels() {
        let mut f = Frame::new(64, 64);
        let before = f.rgba.clone();
        draw(&mut f, 4, 4, 24);
        let changed = f
            .rgba
            .as_chunks::<4>().0.iter()
            .zip(before.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 20, "иконка не нарисовалась: {changed}");

        let mut g = Frame::new(16, 16);
        draw(&mut g, -100, -100, 32); // не паникует за границей
        draw(&mut g, 10, 10, 32);
    }
}
