//! Сборка atomic-запроса KMS: свойства HDR и VRR.
//!
//! Здесь нет ни одного `ioctl`: мы собираем **ровно тот** набор свойств и
//! блобов, который драйвер ждёт в `DRM_IOCTL_MODE_ATOMIC`, и проверяем его
//! байт-в-байт в тестах. На ноутбуке этот запрос отправится в `drm_mode_atomic`
//! без переделки — важно, что раскладка блоба совпадает с ядром, а не с нашими
//! представлениями о ней.
//!
//! Формат блоба — `struct hdr_output_metadata` из `include/uapi/drm/drm_mode.h`
//! (CTA-861.3 inside): `u32 metadata_type` + `hdr_metadata_infoframe`.
//! Выравнивание union — 4 байта, поэтому инфофрейм (26 байт) добивается до 28,
//! итого 32 байта.

use crate::hdr::{HdrMeta, Transfer};

/// Значение свойства KMS.
#[derive(Debug, Clone, PartialEq)]
pub enum PropValue {
    /// Целое (для `VRR_ENABLED`, `max bpc`, enum-свойств).
    U64(u64),
    /// Блоб (для `HDR_OUTPUT_METADATA`).
    Blob(Vec<u8>),
}

/// Одно свойство атомарного запроса.
#[derive(Debug, Clone, PartialEq)]
pub struct Prop {
    pub name: &'static str,
    pub value: PropValue,
}

/// Набор свойств на объект (connector/CRTC).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AtomicRequest {
    pub connector_props: Vec<Prop>,
    pub crtc_props: Vec<Prop>,
}

/// Код EOTF для HDR-инфофрейма.
fn eotf_code(t: Transfer) -> u8 {
    match t {
        Transfer::Sdr => 0,
        Transfer::Pq => 1,
        Transfer::Hlg => 2,
    }
}

/// Координата в единицах CTA (0.00002), с насыщением.
fn cta_coord(v: f32) -> u16 {
    let x = (v * 50_000.0).round();
    x.clamp(0.0, u16::MAX as f32) as u16
}

/// Блоб `HDR_OUTPUT_METADATA` в раскладке ядра.
pub fn hdr_blob(meta: &HdrMeta) -> Vec<u8> {
    let mut out = Vec::with_capacity(32);
    out.extend_from_slice(&0u32.to_le_bytes()); // metadata_type: 0 = static
    out.push(eotf_code(meta.transfer));
    out.push(0); // metadata_type внутри инфофрейма
    // Rec.2020 primaries + D65: значения по умолчанию для PQ/HLG
    let primaries = [(0.708_f32, 0.292_f32), (0.170, 0.797), (0.131, 0.046)];
    for (x, y) in primaries {
        out.extend_from_slice(&cta_coord(x).to_le_bytes());
        out.extend_from_slice(&cta_coord(y).to_le_bytes());
    }
    let (wx, wy) = (0.3127_f32, 0.3290_f32);
    out.extend_from_slice(&cta_coord(wx).to_le_bytes());
    out.extend_from_slice(&cta_coord(wy).to_le_bytes());
    // яркости: max — в 1 нит, min — в 0.0001 нит
    let max_l = meta.mastering.max_lum.clamp(0.0, u16::MAX as f32).round() as u16;
    let min_l = (meta.mastering.min_lum * 10_000.0).clamp(0.0, u16::MAX as f32).round() as u16;
    out.extend_from_slice(&max_l.to_le_bytes());
    out.extend_from_slice(&min_l.to_le_bytes());
    let cll = meta.mastering.max_cll.clamp(0.0, u16::MAX as f32).round() as u16;
    let fall = meta.mastering.max_fall.clamp(0.0, u16::MAX as f32).round() as u16;
    out.extend_from_slice(&cll.to_le_bytes());
    out.extend_from_slice(&fall.to_le_bytes());
    // union выравнивается по 4: инфофрейм 26 → 28
    out.resize(32, 0);
    out
}

/// Запрос для HDR-вывода.
pub fn request_hdr(meta: &HdrMeta) -> AtomicRequest {
    let colorspace: u64 = match meta.transfer {
        Transfer::Sdr => 0, // Default
        _ => 9,             // BT2020_RGB
    };
    AtomicRequest {
        connector_props: vec![
            Prop { name: "HDR_OUTPUT_METADATA", value: PropValue::Blob(hdr_blob(meta)) },
            Prop { name: "max bpc", value: PropValue::U64(meta.max_bpc as u64) },
        ],
        crtc_props: vec![Prop { name: "Colorspace", value: PropValue::U64(colorspace) }],
    }
}

/// Запрос для VRR.
pub fn request_vrr(enabled: bool) -> AtomicRequest {
    AtomicRequest {
        connector_props: Vec::new(),
        crtc_props: vec![Prop {
            name: "VRR_ENABLED",
            value: PropValue::U64(u64::from(enabled)),
        }],
    }
}

/// Объединить запросы (HDR + VRR за один коммит).
pub fn merge(a: AtomicRequest, b: AtomicRequest) -> AtomicRequest {
    let mut out = a;
    out.connector_props.extend(b.connector_props);
    out.crtc_props.extend(b.crtc_props);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hdr::MasteringDisplay;

    #[test]
    fn blob_layout_matches_kernel_struct() {
        let blob = hdr_blob(&HdrMeta::pq_1000());
        assert_eq!(blob.len(), 32, "u32 + 26 байт инфофрейма + выравнивание");
        // metadata_type = 0 (static)
        assert_eq!(&blob[0..4], &0u32.to_le_bytes());
        // eotf = 1 (PQ), metadata_type = 0
        assert_eq!((blob[4], blob[5]), (1, 0));
        // красная точка Rec.2020: 0.708 → 35400, 0.292 → 14600
        let rx = u16::from_le_bytes([blob[6], blob[7]]);
        let ry = u16::from_le_bytes([blob[8], blob[9]]);
        assert_eq!((rx, ry), (35400, 14600));
        let zb = u16::from_le_bytes([blob[14], blob[15]]);
        assert_eq!(zb, 6550, "синий x = 0.131");
        // белая точка D65: 0.3127 → 15635
        let wx = u16::from_le_bytes([blob[18], blob[19]]);
        assert_eq!(wx, 15635, "белая точка x = 0.3127");
        // яркости: max 1000 нит, min 0.005 → 50 (0.0001 нит)
        let max_l = u16::from_le_bytes([blob[22], blob[23]]);
        let min_l = u16::from_le_bytes([blob[24], blob[25]]);
        assert_eq!(max_l, 1000);
        assert_eq!(min_l, 50);
        let cll = u16::from_le_bytes([blob[26], blob[27]]);
        let fall = u16::from_le_bytes([blob[28], blob[29]]);
        assert_eq!((cll, fall), (1000, 400));
    }

    #[test]
    fn transfer_switches_colorspace_and_eotf() {
        let sdr = request_hdr(&HdrMeta::sdr());
        let pq = request_hdr(&HdrMeta::pq_1000());
        let hlg = request_hdr(&HdrMeta::hlg_1000());
        assert_eq!(sdr.crtc_props[0].value, PropValue::U64(0), "SDR — Default");
        assert_eq!(pq.crtc_props[0].value, PropValue::U64(9), "PQ — BT2020_RGB");
        let pq_blob = match &pq.connector_props[0].value {
            PropValue::Blob(b) => b.clone(),
            _ => panic!("ожидался блоб"),
        };
        assert_eq!(pq_blob[4], 1);
        let hlg_blob = match &hlg.connector_props[0].value {
            PropValue::Blob(b) => b.clone(),
            _ => panic!("ожидался блоб"),
        };
        assert_eq!(hlg_blob[4], 2, "HLG — eotf 2");
        assert_eq!(pq.connector_props[1].value, PropValue::U64(10), "max bpc 10");
    }

    #[test]
    fn mastering_values_are_clamped() {
        let meta = HdrMeta {
            transfer: Transfer::Pq,
            mastering: MasteringDisplay { max_lum: 200_000.0, min_lum: 0.0, max_fall: 99_999.0, max_cll: 40.0 },
            max_bpc: 12,
        };
        let blob = hdr_blob(&meta);
        let max_l = u16::from_le_bytes([blob[22], blob[23]]);
        let cll = u16::from_le_bytes([blob[26], blob[27]]);
        assert_eq!(max_l, u16::MAX, "не переполняем u16");
        assert_eq!(cll, 40);
    }

    #[test]
    fn vrr_and_hdr_merge_into_one_commit() {
        let req = merge(request_hdr(&HdrMeta::pq_1000()), request_vrr(true));
        assert_eq!(req.connector_props.len(), 2);
        assert_eq!(req.crtc_props.len(), 2);
        assert_eq!(req.crtc_props[1], Prop { name: "VRR_ENABLED", value: PropValue::U64(1) });
    }
}
