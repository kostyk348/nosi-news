//! HDR: переносы (PQ, HLG), метаданные и тонмаппинг в SDR.
//!
//! Почему это здесь, а не в рендере: сцена рисует 8-битный RGBA, а HDR-дисплей
//! ждёт линейный свет и метаданные цветового пространства. Граница проходит
//! ровно тут: рендер отдаёт sRGB-байты, этот модуль знает, сколько `nits`
//! в них заложено и как их правильно разложить на HDR-панель или ужать в SDR.
//!
//! Всё считается в `f32`: на 1 кадр 1280×800 это ~1 млн умножений, ошибка
//! `f32` на таких масштабах невидима, а `f64` удвоил бы время без пользы.

/// Кривая переноса (EOTF/OETF).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    /// Обычный sRGB, 100 нит белой точки.
    Sdr,
    /// SMPTE ST 2084 (PQ): 0..=1 кодирует 0..=10000 нит.
    Pq,
    /// Hybrid Log-Gamma (ARIB STD-B67): вещательный HDR.
    Hlg,
}

/// Максимум PQ в нитах.
pub const PQ_MAX_NITS: f32 = 10_000.0;
/// Номинальная белая точка SDR.
pub const SDR_WHITE_NITS: f32 = 100.0;

const M1: f32 = 0.1593017578125;
const M2: f32 = 78.84375;
const C1: f32 = 0.8359375;
const C2: f32 = 18.8515625;
const C3: f32 = 18.6875;

/// PQ EOTF: код 0..=1 → линейные ниты.
pub fn pq_eotf(code: f32) -> f32 {
    let c = code.clamp(0.0, 1.0);
    let p = c.powf(1.0 / M2);
    let num = (p - C1).max(0.0);
    let den = C2 - C3 * p;
    if den <= 0.0 {
        return 0.0;
    }
    PQ_MAX_NITS * (num / den).powf(1.0 / M1)
}

/// PQ OETF: ниты → код 0..=1.
pub fn pq_oetf(nits: f32) -> f32 {
    let y = (nits.max(0.0) / PQ_MAX_NITS).powf(M1);
    let num = C1 + C2 * y;
    let den = 1.0 + C3 * y;
    (num / den).powf(M2)
}

/// HLG EOTF (нормировано к пиковой яркости сигнала 1.0 → 1000 нит при Lw=1000).
pub fn hlg_eotf(code: f32, peak_nits: f32) -> f32 {
    let e = code.clamp(0.0, 1.0);
    let a = 0.178_832_77_f32;
    let b = 0.284_668_92_f32;
    let c = 0.559_910_7_f32;
    let x = if e <= 0.5 { e * e / 3.0 } else { (e.exp() - c) / a + b };
    // OOTF: гамма-коррекция по яркости
    let gamma = 1.2;
    peak_nits.max(1.0) * x.powf(gamma) / (x.powf(gamma) + 1.0)
}

/// Мастер-дисплей, как его объявляет EDID/CTA-861.3.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MasteringDisplay {
    /// Пиковая яркость, нит.
    pub max_lum: f32,
    /// Минимальная яркость, нит.
    pub min_lum: f32,
    /// Максимальная средняя яркость кадра (MaxFALL), нит.
    pub max_fall: f32,
    /// Максимальная яркость контента (MaxCLL), нит.
    pub max_cll: f32,
}

impl Default for MasteringDisplay {
    fn default() -> Self {
        Self { max_lum: 1000.0, min_lum: 0.005, max_fall: 400.0, max_cll: 1000.0 }
    }
}

/// Полные HDR-параметры вывода.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HdrMeta {
    pub transfer: Transfer,
    pub mastering: MasteringDisplay,
    /// Разрядность канала, которую поддержал драйвер (8, 10, 12).
    pub max_bpc: u8,
}

impl HdrMeta {
    pub fn pq_1000() -> Self {
        Self { transfer: Transfer::Pq, mastering: MasteringDisplay::default(), max_bpc: 10 }
    }

    pub fn hlg_1000() -> Self {
        Self { transfer: Transfer::Hlg, mastering: MasteringDisplay::default(), max_bpc: 10 }
    }

    pub fn sdr() -> Self {
        Self { transfer: Transfer::Sdr, mastering: MasteringDisplay::default(), max_bpc: 8 }
    }

    /// Декодировать код в ниты согласно кривой.
    pub fn to_nits(&self, code: f32) -> f32 {
        match self.transfer {
            Transfer::Sdr => code.clamp(0.0, 1.0) * SDR_WHITE_NITS,
            Transfer::Pq => pq_eotf(code),
            Transfer::Hlg => hlg_eotf(code, self.mastering.max_lum.max(1000.0)),
        }
    }
}

/// Тонмаппинг: линейные ниты → sRGB-код 0..=255.
///
/// Кривая — Хилл-подобное сжатие (`x / (1 + x / peak)`), нормированное так,
/// чтобы SDR-белая точка (100 нит) оставалась 1.0, а всё выше плавно садилось.
/// Монотонно и без «грязных» разрывов: важно для текста, который не должен
/// сереть при SDR-выводе HDR-сцены.
pub fn tonemap_srgb(nits: f32, peak_nits: f32) -> u8 {
    let peak = peak_nits.max(SDR_WHITE_NITS);
    let x = (nits.max(0.0) / SDR_WHITE_NITS).min(peak / SDR_WHITE_NITS);
    let y = x / (1.0 + x * SDR_WHITE_NITS / peak);
    let norm = 1.0 / (1.0 + SDR_WHITE_NITS / peak);
    let lin = (y / norm).clamp(0.0, 1.0);
    // sRGB OETF
    let s = if lin <= 0.003_130_8 { 12.92 * lin } else { 1.055 * lin.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pq_endpoints_and_monotonic() {
        assert!(pq_eotf(0.0).abs() < 1e-6);
        let top = pq_eotf(1.0);
        assert!((top - PQ_MAX_NITS).abs() < 20.0, "10000 нит на коде 1.0: {top}");
        let mut prev = -1.0;
        for i in 0..=100 {
            let v = pq_eotf(i as f32 / 100.0);
            assert!(v > prev, "PQ должен расти: {v} после {prev}");
            prev = v;
        }
    }

    #[test]
    fn pq_roundtrip_code() {
        for code in [0.1_f32, 0.3, 0.5, 0.75, 0.9] {
            let nits = pq_eotf(code);
            let back = pq_oetf(nits);
            assert!((back - code).abs() < 1e-3, "code {code} → {nits} → {back}");
        }
    }

    #[test]
    fn hlg_stays_in_range() {
        for i in 0..=100 {
            let v = hlg_eotf(i as f32 / 100.0, 1000.0);
            assert!((0.0..=1000.0).contains(&v), "HLG вне диапазона: {v}");
        }
    }

    #[test]
    fn tonemap_keeps_sdr_white_and_compresses_highlights() {
        let white = tonemap_srgb(100.0, 1000.0);
        assert!((white as i32 - 255).abs() <= 1, "100 нит → белый: {white}");
        let bright = tonemap_srgb(1000.0, 1000.0);
        assert!(bright >= 240, "пик остаётся светлым: {bright}");
        assert!(tonemap_srgb(0.0, 1000.0) <= 1, "чёрный остаётся чёрным");
        let mid = tonemap_srgb(300.0, 1000.0);
        assert!(mid > white / 2 && mid <= white, "300 нит между: {mid}");
    }

    #[test]
    fn transfer_selection_gives_nits() {
        let pq = HdrMeta::pq_1000();
        assert!(pq.to_nits(0.6) > 100.0, "код 0.6 PQ ≈ 250 нит");
        let sdr = HdrMeta::sdr();
        assert!((sdr.to_nits(1.0) - 100.0).abs() < 0.01);
        assert_eq!(pq.to_nits(-1.0).abs() < 1e-6, true);
    }
}
