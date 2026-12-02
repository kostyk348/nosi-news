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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedErr {
    Truncated,
    BadTag,
    TooMany(u16),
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
