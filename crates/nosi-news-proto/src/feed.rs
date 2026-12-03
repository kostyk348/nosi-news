//! Поток сцены для удалённого экрана: снимок + дельты.
//!
//! Идея проста: у мира есть только состояние (SoA-сцена) и дельты к нему.
//! Значит удалённому экрану нужно ровно две вещи — стартовый снимок и поток
//! дельт. Это те же 22-байтные дельты, что ходят капсулами в N-OSI; здесь —
//! минимальный формат для «просмотрщика», чтобы проверить идею без демона.
//!
//! Формат:
//! * `SNAPSHOT` — `[1][count u16][{id u32, x i64, y i64, len u16, текст}]`
//! * дальше — байты дельт `nosi-l5-surface` как есть (`[DELTA_TAG …]`)
//! * `HELLO` — `[2]` от просмотрщика: «пришли снимок»

use nosi_l5_surface::SceneGraph;

pub const TAG_SNAPSHOT: u8 = 1;
pub const TAG_HELLO: u8 = 2;
pub const TAG_DELTAS: u8 = 3;
/// Ввод с удалённого экрана: зритель → хост (мышь, кнопки).
pub const TAG_INPUT: u8 = 4;
/// Кадр одного окна (шаринг): `[5][node u32][w u16][h u16][PNG]`.
pub const TAG_WINDOW: u8 = 5;

/// Событие ввода: что именно случилось и где.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// Курсор переехал (координаты мира).
    Move { x: i32, y: i32 },
    /// Кнопка нажата в точке.
    Press { x: i32, y: i32 },
    /// Кнопка отпущена.
    Release { x: i32, y: i32 },
}

impl Input {
    pub fn encode(&self) -> Vec<u8> {
        let (k, x, y) = match *self {
            Input::Move { x, y } => (0u8, x, y),
            Input::Press { x, y } => (1, x, y),
            Input::Release { x, y } => (2, x, y),
        };
        let mut o = Vec::with_capacity(10);
        o.push(TAG_INPUT);
        o.push(k);
        o.extend_from_slice(&x.to_be_bytes());
        o.extend_from_slice(&y.to_be_bytes());
        o
    }

    pub fn decode(msg: &[u8]) -> Option<Input> {
        if msg.len() != 10 || msg[0] != TAG_INPUT {
            return None;
        }
        let x = i32::from_be_bytes(msg[2..6].try_into().ok()?);
        let y = i32::from_be_bytes(msg[6..10].try_into().ok()?);
        match msg[1] {
            0 => Some(Input::Move { x, y }),
            1 => Some(Input::Press { x, y }),
            2 => Some(Input::Release { x, y }),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedErr {
    Truncated,
    BadTag,
    TooMany(u16),
}

/// Кадр одного окна: правом на просмотр управляет узел-хост, а мост может
/// дополнительно фильтровать по `node` — снимок сцены пиксели не содержит.
pub fn window_frame(node: u32, w: u16, h: u16, png: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(9 + png.len());
    o.push(TAG_WINDOW);
    o.extend_from_slice(&node.to_be_bytes());
    o.extend_from_slice(&w.to_be_bytes());
    o.extend_from_slice(&h.to_be_bytes());
    o.extend_from_slice(png);
    o
}

/// Разобрать кадр окна: `(node, w, h, png)`.
pub fn parse_window(msg: &[u8]) -> Option<(u32, u16, u16, &[u8])> {
    if msg.len() < 9 || msg[0] != TAG_WINDOW {
        return None;
    }
    let node = u32::from_be_bytes(msg[1..5].try_into().ok()?);
    let w = u16::from_be_bytes(msg[5..7].try_into().ok()?);
    let h = u16::from_be_bytes(msg[7..9].try_into().ok()?);
    Some((node, w, h, &msg[9..]))
}

/// Идентификатор узла в пакете окна (для фильтра прав на мосте).
pub fn window_node(msg: &[u8]) -> Option<u32> {
    if msg.len() < 5 || msg[0] != TAG_WINDOW {
        return None;
    }
    Some(u32::from_be_bytes(msg[1..5].try_into().ok()?))
}

/// Снимок сцены целиком.
pub fn snapshot(scene: &SceneGraph) -> Vec<u8> {
    let mut o = Vec::new();
    o.push(TAG_SNAPSHOT);
    o.extend_from_slice(&(scene.ids.len() as u16).to_be_bytes());
    for i in 0..scene.ids.len() {
        o.extend_from_slice(&scene.ids[i].to_be_bytes());
        o.extend_from_slice(&scene.x[i].to_be_bytes());
        o.extend_from_slice(&scene.y[i].to_be_bytes());
        let t = scene.texts[i].as_bytes();
        o.extend_from_slice(&(t.len() as u16).to_be_bytes());
        o.extend_from_slice(t);
    }
    o
}

/// Пакет с набором дельт (склеенные байты дельт сцены).
pub fn deltas(payload: &[Vec<u8>]) -> Vec<u8> {
    let mut o = Vec::new();
    o.push(TAG_DELTAS);
    for d in payload {
        o.extend_from_slice(d);
    }
    o
}

/// Применить снимок или дельты к локальной сцене.
pub fn apply(scene: &mut SceneGraph, msg: &[u8]) -> Result<usize, FeedErr> {
    let tag = *msg.first().ok_or(FeedErr::Truncated)?;
    match tag {
        TAG_SNAPSHOT => {
            let mut p = 1usize;
            let n = read_u16(msg, &mut p)? as usize;
            if n > 4096 {
                return Err(FeedErr::TooMany(n as u16));
            }
            // строим заново, чтобы не смешивать с прошлым состоянием
            *scene = SceneGraph::new();
            for _ in 0..n {
                let id = read_u32(msg, &mut p)?;
                let x = read_i64(msg, &mut p)?;
                let y = read_i64(msg, &mut p)?;
                let len = read_u16(msg, &mut p)? as usize;
                if p + len > msg.len() {
                    return Err(FeedErr::Truncated);
                }
                let text = std::str::from_utf8(&msg[p..p + len]).map_err(|_| FeedErr::Truncated)?;
                p += len;
                scene.add(id, x, y, text);
            }
            Ok(n)
        }
        TAG_DELTAS => {
            // дельты идут подряд: каждая начинается с DELTA_TAG длины 22 или текстовой
            let mut p = 1usize;
            let mut applied = 0;
            while p < msg.len() {
                let end = next_delta_end(&msg[p..]).ok_or(FeedErr::Truncated)?;
                scene
                    .apply_delta(&msg[p..p + end])
                    .map_err(|_| FeedErr::BadTag)?;
                p += end;
                applied += 1;
            }
            Ok(applied)
        }
        TAG_HELLO => Ok(0),
        _ => Err(FeedErr::BadTag),
    }
}

/// Дельта позиции: `[tag][id u32][поле u8][x i64][y i64]` = 22 байта.
fn next_delta_end(b: &[u8]) -> Option<usize> {
    if b.len() < 2 {
        return None;
    }
    let field = *b.get(6)?;
    match field {
        // FIELD_TEXT — длина вперёд
        2 => {
            let len = u16::from_be_bytes([*b.get(7)?, *b.get(8)?]) as usize;
            Some(9 + len)
        }
        // FIELD_POS и прочие фиксированные
        _ => Some(22),
    }
}

fn read_u16(b: &[u8], p: &mut usize) -> Result<u16, FeedErr> {
    let s = b.get(*p..*p + 2).ok_or(FeedErr::Truncated)?;
    *p += 2;
    Ok(u16::from_be_bytes([s[0], s[1]]))
}

fn read_u32(b: &[u8], p: &mut usize) -> Result<u32, FeedErr> {
    let s = b.get(*p..*p + 4).ok_or(FeedErr::Truncated)?;
    *p += 4;
    Ok(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_i64(b: &[u8], p: &mut usize) -> Result<i64, FeedErr> {
    let s = b.get(*p..*p + 8).ok_or(FeedErr::Truncated)?;
    *p += 8;
    let mut a = [0u8; 8];
    a.copy_from_slice(s);
    Ok(i64::from_be_bytes(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene() -> SceneGraph {
        let mut s = SceneGraph::new();
        s.add(1, 10, 20, "PUMP 1");
        s.add(2, 300, 400, "NODE 3 ONLINE");
        s
    }

    #[test]
    fn snapshot_roundtrip_preserves_state_hash() {
        let src = scene();
        let bytes = snapshot(&src);
        let mut dst = SceneGraph::new();
        let n = apply(&mut dst, &bytes).expect("snapshot");
        assert_eq!(n, 2);
        assert_eq!(src.state_hash(), dst.state_hash(), "сцены совпали");
    }

    #[test]
    fn deltas_apply_after_snapshot() {
        let mut src = scene();
        let snap = snapshot(&src);
        let mut dst = SceneGraph::new();
        apply(&mut dst, &snap).unwrap();

        let d1 = src.set_pos(1, 500, 600).unwrap();
        let d2 = src.set_text(2, "NODE 3 DEGRADED").unwrap();
        let msg = deltas(&[d1, d2]);
        let n = apply(&mut dst, &msg).expect("deltas");
        assert_eq!(n, 2);
        assert_eq!(src.state_hash(), dst.state_hash(), "дельты доехали");
    }

    #[test]
    fn window_frame_roundtrip_and_node_filter() {
        let png = vec![0x89, b'P', b'N', b'G', 1, 2, 3];
        let pkt = window_frame(42, 640, 480, &png);
        let (node, w, h, body) = parse_window(&pkt).expect("frame");
        assert_eq!((node, w, h), (42, 640, 480));
        assert_eq!(body, &png[..]);
        assert_eq!(window_node(&pkt), Some(42));
        assert_eq!(parse_window(&pkt[..8]), None, "обрезанный пакет");
        assert_eq!(window_node(b"  "), None, "чужой тег");
        assert_eq!(parse_window(&window_frame(0, 0, 0, b"")), Some((0, 0, 0, &b""[..])));
    }

    #[test]
    fn input_roundtrip_and_rejects() {
        for ev in [
            Input::Move { x: -5, y: 7 },
            Input::Press { x: 0, y: 0 },
            Input::Release { x: 1600, y: 900 },
        ] {
            let bytes = ev.encode();
            assert_eq!(bytes.len(), 10);
            assert_eq!(Input::decode(&bytes), Some(ev));
        }
        assert_eq!(Input::decode(&[]), None);
        assert_eq!(Input::decode(&[TAG_INPUT, 1, 0, 0]), None, "короткое сообщение");
        assert_eq!(Input::decode(&[TAG_INPUT, 9, 0, 0, 0, 0, 0, 0, 0, 0]), None, "чужой kind");
        assert_eq!(Input::decode(&[TAG_DELTAS, 0, 0, 0, 0, 0, 0, 0, 0, 0]), None, "чужой тег");
    }

    #[test]
    fn garbage_is_rejected_not_panicked() {
        let mut s = SceneGraph::new();
        assert_eq!(apply(&mut s, &[]), Err(FeedErr::Truncated));
        assert_eq!(apply(&mut s, &[99]), Err(FeedErr::BadTag));
        let mut bad = snapshot(&scene());
        bad.truncate(bad.len() - 3);
        assert!(apply(&mut s, &bad).is_err(), "обрезанный снимок отклонён");
        // hello — валидный, но ничего не делает
        assert_eq!(apply(&mut s, &[TAG_HELLO]), Ok(0));
    }
}
