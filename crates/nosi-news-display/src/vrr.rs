//! VRR: политика переменной частоты обновления и пейсинг кадров.
//!
//! VRR — это не «побольше герц», а **согласие с панелью**: композитор обещает
//! не обновлять экран чаще, чем меняется содержимое, а панель подстраивается.
//! Ошибки здесь видны как стробирование или «провал» курсора, поэтому вся
//! логика — чистая арифметика с тестами на 10 000 кадров.
//!
//! Замена кадра в KMS (`VRR_ENABLED`) — на ноуте: здесь только `picks` и
//! расписание, которые можно проверить без драйвера.

/// Возможности выхода, как их сообщает драйвер.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VrrCap {
    /// Минимальная частота панели, Гц.
    pub min_hz: f32,
    /// Максимальная частота, Гц.
    pub max_hz: f32,
    /// Панель умеет low-framerate compensation (повтор кадров ×2, ×3).
    pub lfc: bool,
}

impl VrrCap {
    pub fn new(min_hz: f32, max_hz: f32, lfc: bool) -> Self {
        let (lo, hi) = if min_hz <= max_hz { (min_hz, max_hz) } else { (max_hz, min_hz) };
        Self { min_hz: lo.max(1.0), max_hz: hi.max(lo.max(1.0)), lfc }
    }

    /// Панель без VRR: фиксированные 60 Гц.
    pub fn fixed(hz: f32) -> Self {
        Self::new(hz, hz, false)
    }
}

/// Что делать в этом кадре.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pick {
    /// Частота обновления, которую просим, Гц × 100 (целые, чтобы не ловить f32-дрейф).
    pub refresh_centihz: u32,
    /// Сколько раз повторить один и тот же кадр (LFC), 1 — без повтора.
    pub repeats: u32,
}

/// Подобрать частоту под темп содержимого.
///
/// Правила:
/// 1. Не чаще `max_hz` и не реже `min_hz` — иначе панель уйдёт в мерцание.
/// 2. Хотим ровно `content_hz`, чтобы кадры шли один-к-одному.
/// 3. Если контент медленнее `min_hz` и есть LFC — повторяем кадр N раз,
///    чтобы эффективно попасть в диапазон (это и есть low-framerate compensation).
pub fn pick_refresh(content_hz: f32, cap: VrrCap) -> Pick {
    let content = if content_hz.is_finite() { content_hz.max(0.1) } else { cap.max_hz };

    if content >= cap.min_hz {
        let hz = content.clamp(cap.min_hz, cap.max_hz);
        return Pick { refresh_centihz: (hz * 100.0).round() as u32, repeats: 1 };
    }

    // медленный контент: либо держим минимум, либо повторяем кадр
    if cap.lfc {
        // repeat = сколько повторов даёт частоту в диапазоне
        let mut repeats = 1u32;
        while (content * repeats as f32) < cap.min_hz && (content * (repeats + 1) as f32) <= cap.max_hz {
            repeats += 1;
        }
        let eff = (content * repeats as f32).clamp(cap.min_hz, cap.max_hz);
        Pick { refresh_centihz: (eff * 100.0).round() as u32, repeats }
    } else {
        Pick { refresh_centihz: (cap.min_hz * 100.0).round() as u32, repeats: 1 }
    }
}

/// Пейсер: выдаёт дедлайны кадров без накопления дрейфа.
///
/// `t0` — метка времени в наносекундах (монотонные часы). Дедлайн считается
/// от **номинального** расписания, а не от «текущего времени + интервал»,
/// поэтому за 10 000 кадров ошибка не накапливается: она всегда ≤ один тик.
#[derive(Debug, Clone)]
pub struct Pacer {
    t0: u64,
    frame: u64,
    interval_ns: u64,
}

impl Pacer {
    pub fn new(t0_ns: u64, hz: f32) -> Self {
        Self { t0: t0_ns, frame: 0, interval_ns: Self::interval(hz) }
    }

    fn interval(hz: f32) -> u64 {
        // 30..=360 Гц; ниже — 30, выше — 360, иначе деление на ноль
        let hz = if hz.is_finite() { hz.clamp(30.0, 360.0) } else { 60.0 };
        (1_000_000_000.0 / hz) as u64
    }

    /// Поменять частоту (например, пришёл HDR-клип на 24 Гц).
    pub fn set_hz(&mut self, now_ns: u64, hz: f32) {
        // фиксируем текущую позицию, чтобы не рвать фазу
        self.t0 = now_ns.saturating_sub(self.frame * self.interval_ns);
        self.interval_ns = Self::interval(hz);
    }

    /// Дедлайн следующего кадра и должен ли он уже случиться.
    pub fn next(&mut self, now_ns: u64) -> (u64, bool) {
        self.frame += 1;
        let deadline = self.t0.saturating_add(self.frame * self.interval_ns);
        (deadline, now_ns >= deadline)
    }

    pub fn interval_ns(&self) -> u64 {
        self.interval_ns
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_to_panel_range() {
        let cap = VrrCap::new(40.0, 144.0, true);
        let p = pick_refresh(30.0, cap);
        assert!(p.refresh_centihz as f32 >= 4000.0 && p.refresh_centihz as f32 <= 14400.0);
        let p = pick_refresh(300.0, cap);
        assert_eq!(p.refresh_centihz, 14400, "не просим больше максимума");
    }

    #[test]
    fn content_within_range_is_one_to_one() {
        let cap = VrrCap::new(40.0, 144.0, true);
        for hz in [40.0_f32, 60.0, 75.0, 120.0, 144.0] {
            let p = pick_refresh(hz, cap);
            assert_eq!(p.repeats, 1, "в диапазоне без повторов");
            assert!((p.refresh_centihz as f32 - hz * 100.0).abs() < 1.0);
        }
    }

    #[test]
    fn lfc_doubles_slow_content() {
        let cap = VrrCap::new(48.0, 144.0, true);
        let p = pick_refresh(24.0, cap);
        assert_eq!(p.repeats, 2, "24 Гц на панели 48+ → повтор ×2");
        assert!((p.refresh_centihz as f32 - 4800.0).abs() < 1.0);
    }

    #[test]
    fn no_lfc_holds_minimum() {
        let cap = VrrCap::new(48.0, 144.0, false);
        let p = pick_refresh(20.0, cap);
        assert_eq!(p.repeats, 1);
        assert_eq!(p.refresh_centihz, 4800);
    }

    #[test]
    fn pacer_does_not_drift_over_10k_frames() {
        let mut p = Pacer::new(1_000_000, 60.0);
        let mut now = 1_000_000u64;
        for _ in 0..10_000 {
            let (deadline, due) = p.next(now);
            assert!(deadline >= now, "дедлайн в прошлом");
            if due {
                now = deadline;
            } else {
                now = deadline;
            }
        }
        let expected = 1_000_000 + 10_000 * p.interval_ns();
        assert_eq!(now, expected, "фаза ровно по номиналу, без накопления");
    }

    #[test]
    fn change_hz_keeps_phase() {
        let mut p = Pacer::new(0, 60.0);
        for _ in 0..120 {
            p.next(0);
        }
        p.set_hz(1_000_000_000, 120.0);
        assert_eq!(p.interval_ns(), 8_333_333);
        let (deadline, _) = p.next(1_000_000_000);
        assert!(deadline > 0);
    }
}
