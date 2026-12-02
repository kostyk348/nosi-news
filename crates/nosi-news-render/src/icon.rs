//! Иконка продукта: изометрический стек слоёв (5 уровней N-OSI, окна на верхнем).
//!
//! Вшита как сырой RGBA (256×256), масштабируется nearest-neighbor — в HUD она
//! 20–24 px, поэтому сглаживание всё равно съест детали.

use crate::Frame;

pub const ICON: &[u8] = include_bytes!("../assets/icon-256.rgba");
pub const SIDE: u32 = 256;

/// Нарисовать иконку в квадрат `size` с левым верхним углом (x, y).
pub fn draw(f: &mut Frame, x: i32, y: i32, size: i32) {
    if size <= 0 {
        return;
    }
    for dy in 0..size {
        let sy = (dy as u32 * SIDE / size as u32).min(SIDE - 1);
        for dx in 0..size {
            let sx = (dx as u32 * SIDE / size as u32).min(SIDE - 1);
            let si = ((sy * SIDE + sx) * 4) as usize;
            let a = ICON[si + 3] as f32 / 255.0;
            if a <= 0.02 {
                continue;
            }
            let px = x + dx;
            let py = y + dy;
            if px < 0 || py < 0 || px >= f.w as i32 || py >= f.h as i32 {
                continue;
            }
            let i = ((py as u32 * f.w + px as u32) * 4) as usize;
            for c in 0..3 {
                let src = ICON[si + c] as f32;
                let dst = f.rgba[i + c] as f32;
                f.rgba[i + c] = (src * a + dst * (1.0 - a)) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_draws_within_bounds_and_has_pixels() {
        let mut f = Frame::new(64, 64);
        let before = f.rgba.clone();
        draw(&mut f, 4, 4, 24);
        let changed = f
            .rgba
            .chunks_exact(4)
            .zip(before.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 20, "иконка не нарисовалась: {changed}");

        let mut g = Frame::new(16, 16);
        draw(&mut g, -100, -100, 32); // не паникует за границей
        draw(&mut g, 10, 10, 32);
    }
}
