//! Скорость указателя: усиление дельт evdev.
//!
//! На 4K-экране 1:1 к сырым дельтам — это медленно: чтобы пересечь экран,
//! руку приходится двигать в разы дольше. Здесь — предсказуемое усиление без
//! «магии»: пользователь выставляет коэффициент, я его только применяю честно
//! (с округлением и защитой от нуля).

/// Максимальный сдвиг за одно событие: защита от «телепорта» при дрожащем
/// сенсоре и от переполнения при больших дельтах.
const MAX_STEP: i32 = 512;

/// Усилить дельту указателя. `gain` ограничивается 0.2..4.0 — за этими
/// пределами мышь либо не двигается, либо становится неуправляемой.
pub fn accelerate(delta: i32, gain: f64) -> i32 {
    let factor = gain.clamp(0.2, 4.0);
    let scaled = (delta as f64 * factor).round();
    let bounded = scaled.clamp(-(MAX_STEP as f64), MAX_STEP as f64);
    bounded as i32
}

/// Применить усиление и сразу ограничить точку пределами экрана.
pub fn move_pointer(x: i32, y: i32, dx: i32, dy: i32, gain: f64, w: u32, h: u32) -> (i32, i32) {
    let nx = (x + accelerate(dx, gain)).clamp(0, w.saturating_sub(1) as i32);
    let ny = (y + accelerate(dy, gain)).clamp(0, h.saturating_sub(1) as i32);
    (nx, ny)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_one_is_identity() {
        for delta in [-7, -1, 0, 1, 5, 99] {
            assert_eq!(accelerate(delta, 1.0), delta, "дельта {delta}");
        }
    }

    #[test]
    fn gain_scales_and_keeps_the_sign() {
        assert_eq!(accelerate(10, 2.0), 20);
        assert_eq!(accelerate(-10, 2.0), -20);
        assert_eq!(accelerate(3, 1.5), 5); // 4.5 округляется вверх
        assert_eq!(accelerate(3, 0.5), 2); // 1.5 → 2
        assert_eq!(accelerate(0, 3.0), 0);
    }

    #[test]
    fn gain_is_clamped_to_a_usable_range() {
        // слишком маленький/большой коэффициент не превращает мышь в мусор
        assert_eq!(accelerate(100, 0.0), accelerate(100, 0.2));
        assert_eq!(accelerate(100, 99.0), accelerate(100, 4.0));
    }

    #[test]
    fn huge_deltas_do_not_teleport() {
        assert_eq!(accelerate(100_000, 4.0), MAX_STEP);
        assert_eq!(accelerate(-100_000, 4.0), -MAX_STEP);
    }

    #[test]
    fn pointer_stays_inside_the_screen() {
        // у края экрана движение не выводит курсор за пределы кадра
        assert_eq!(move_pointer(0, 0, -50, -50, 1.0, 800, 600), (0, 0));
        assert_eq!(move_pointer(799, 599, 50, 50, 1.0, 800, 600), (799, 599));
        assert_eq!(move_pointer(100, 100, 10, 10, 1.0, 800, 600), (110, 110));
    }
}
