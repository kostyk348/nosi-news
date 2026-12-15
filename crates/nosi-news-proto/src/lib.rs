//! Клиентский протокол L5: приложение ↔ композитор.
//!
//! Это наш аналог X11-протокола / Wayland-`wl_surface`, но контент — узлы
//! семантической сцены, а не пиксельные буферы. Сообщения — фиксированный
//! набор с явными длинами (без самодельных «умных» форматов), декодер обязан
//! отклонять обрезанные и чрезмерные пакеты, а не паниковать.
//!
//! Правила прав: узел принадлежит приложению, которое его создало (`Create`).
//! `SetPos`/`SetText`/`Destroy` чужого узла → `Denied` и никаких изменений
//! (fail-closed, как L3-Capability на сети).

use nosi_l5_surface::SceneGraph;

pub mod feed;
pub mod net;
pub mod client;

/// Верхний предел одного сообщения (защита от амплификации).
pub const MAX_MSG: usize = 4096;
/// Верхний предел длины текста узла.
pub const MAX_TEXT: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientMsg {
    /// Регистрация приложения: сервер выдаёт `app_id`.
    Hello { name: String },
    /// Создать окно-узел (id выбирает приложение, конфликт = Denied).
    Create { node: u32, x: i64, y: i64, text: String },
    SetText { node: u32, text: String },
    SetPos { node: u32, x: i64, y: i64 },
    Destroy { node: u32 },
    /// Приложение подтверждает кадр (учёт отставания; 0 — принято всё).
    Ack { seq: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerMsg {
    Welcome { app: u16 },
    Denied { code: DenyCode },
    Focus { node: u32 },
    Unfocus { node: u32 },
    /// Указатель в мировых координатах: приложение само решает, попало ли в его окно.
    Pointer { world_x: i64, world_y: i64, down: bool },
    Key { code: u16, down: bool },
    /// Колесо над окном: `notches` > 0 — вверх. Координаты мировые.
    Scroll { world_x: i64, world_y: i64, notches: i16 },
    /// Композитор просит закрыть окно (например, право отозвано).
    Close { node: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenyCode {
    NotOwner = 1,
    NoSuchNode = 2,
    NodeExists = 3,
    TooBig = 4,
    BadMsg = 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtoErr {
    Truncated,
    TooBig,
    BadUtf8,
    UnknownTag,
    BadField,
}

fn put_str(out: &mut Vec<u8>, s: &str, max: usize) -> Result<(), ProtoErr> {
    if s.len() > max {
        return Err(ProtoErr::TooBig);
    }
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
    Ok(())
}

struct Rd<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Rd<'a> {
    fn new(b: &'a [u8]) -> Self {
        Rd { b, i: 0 }
    }
    fn u8(&mut self) -> Result<u8, ProtoErr> {
        let v = *self.b.get(self.i).ok_or(ProtoErr::Truncated)?;
        self.i += 1;
        Ok(v)
    }
    fn u16(&mut self) -> Result<u16, ProtoErr> {
        let s = self.b.get(self.i..self.i + 2).ok_or(ProtoErr::Truncated)?;
        self.i += 2;
        Ok(u16::from_be_bytes([s[0], s[1]]))
    }
    fn u32(&mut self) -> Result<u32, ProtoErr> {
        let s = self.b.get(self.i..self.i + 4).ok_or(ProtoErr::Truncated)?;
        self.i += 4;
        Ok(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn u64(&mut self) -> Result<u64, ProtoErr> {
        let s = self.b.get(self.i..self.i + 8).ok_or(ProtoErr::Truncated)?;
        self.i += 8;
        let mut a = [0u8; 8];
        a.copy_from_slice(s);
        Ok(u64::from_be_bytes(a))
    }
    fn str(&mut self, max: usize) -> Result<String, ProtoErr> {
        let n = self.u16()? as usize;
        if n > max {
            return Err(ProtoErr::TooBig);
        }
        let s = self.b.get(self.i..self.i + n).ok_or(ProtoErr::Truncated)?;
        self.i += n;
        std::str::from_utf8(s)
            .map(|x| x.to_string())
            .map_err(|_| ProtoErr::BadUtf8)
    }
    fn end(&self) -> Result<(), ProtoErr> {
        if self.i == self.b.len() {
            Ok(())
        } else {
            Err(ProtoErr::BadField)
        }
    }
}

pub const T_HELLO: u8 = 1;
pub const T_CREATE: u8 = 2;
pub const T_SET_TEXT: u8 = 3;
pub const T_SET_POS: u8 = 4;
pub const T_DESTROY: u8 = 5;
pub const T_ACK: u8 = 6;
pub const T_WELCOME: u8 = 101;
pub const T_DENIED: u8 = 102;
pub const T_FOCUS: u8 = 103;
pub const T_UNFOCUS: u8 = 104;
pub const T_POINTER: u8 = 105;
pub const T_KEY: u8 = 106;
pub const T_CLOSE: u8 = 107;
pub const T_SCROLL: u8 = 108;

impl ClientMsg {
    pub fn encode(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(32);
        match self {
            ClientMsg::Hello { name } => {
                o.push(T_HELLO);
                put_str(&mut o, name, 64).ok();
            }
            ClientMsg::Create { node, x, y, text } => {
                o.push(T_CREATE);
                o.extend_from_slice(&node.to_be_bytes());
                o.extend_from_slice(&x.to_be_bytes());
                o.extend_from_slice(&y.to_be_bytes());
                put_str(&mut o, text, MAX_TEXT).ok();
            }
            ClientMsg::SetText { node, text } => {
                o.push(T_SET_TEXT);
                o.extend_from_slice(&node.to_be_bytes());
                put_str(&mut o, text, MAX_TEXT).ok();
            }
            ClientMsg::SetPos { node, x, y } => {
                o.push(T_SET_POS);
                o.extend_from_slice(&node.to_be_bytes());
                o.extend_from_slice(&x.to_be_bytes());
                o.extend_from_slice(&y.to_be_bytes());
            }
            ClientMsg::Destroy { node } => {
                o.push(T_DESTROY);
                o.extend_from_slice(&node.to_be_bytes());
            }
            ClientMsg::Ack { seq } => {
                o.push(T_ACK);
                o.extend_from_slice(&seq.to_be_bytes());
            }
        }
        o
    }

    pub fn decode(b: &[u8]) -> Result<Self, ProtoErr> {
        if b.len() > MAX_MSG {
            return Err(ProtoErr::TooBig);
        }
        let mut r = Rd::new(b);
        let m = match r.u8()? {
            T_HELLO => ClientMsg::Hello { name: r.str(64)? },
            T_CREATE => ClientMsg::Create {
                node: r.u32()?,
                x: r.u64()? as i64,
                y: r.u64()? as i64,
                text: r.str(MAX_TEXT)?,
            },
            T_SET_TEXT => ClientMsg::SetText { node: r.u32()?, text: r.str(MAX_TEXT)? },
            T_SET_POS => ClientMsg::SetPos { node: r.u32()?, x: r.u64()? as i64, y: r.u64()? as i64 },
            T_DESTROY => ClientMsg::Destroy { node: r.u32()? },
            T_ACK => ClientMsg::Ack { seq: r.u64()? },
            _ => return Err(ProtoErr::UnknownTag),
        };
        r.end()?;
        Ok(m)
    }
}

impl ServerMsg {
    pub fn encode(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(16);
        match self {
            ServerMsg::Welcome { app } => {
                o.push(T_WELCOME);
                o.extend_from_slice(&app.to_be_bytes());
            }
            ServerMsg::Denied { code } => {
                o.push(T_DENIED);
                o.push(*code as u8);
            }
            ServerMsg::Focus { node } => {
                o.push(T_FOCUS);
                o.extend_from_slice(&node.to_be_bytes());
            }
            ServerMsg::Unfocus { node } => {
                o.push(T_UNFOCUS);
                o.extend_from_slice(&node.to_be_bytes());
            }
            ServerMsg::Pointer { world_x, world_y, down } => {
                o.push(T_POINTER);
                o.extend_from_slice(&world_x.to_be_bytes());
                o.extend_from_slice(&world_y.to_be_bytes());
                o.push(*down as u8);
            }
            ServerMsg::Key { code, down } => {
                o.push(T_KEY);
                o.extend_from_slice(&code.to_be_bytes());
                o.push(*down as u8);
            }
            ServerMsg::Close { node } => {
                o.push(T_CLOSE);
                o.extend_from_slice(&node.to_be_bytes());
            }
            ServerMsg::Scroll { world_x, world_y, notches } => {
                o.push(T_SCROLL);
                o.extend_from_slice(&world_x.to_be_bytes());
                o.extend_from_slice(&world_y.to_be_bytes());
                o.extend_from_slice(&notches.to_be_bytes());
            }
        }
        o
    }

    pub fn decode(b: &[u8]) -> Result<Self, ProtoErr> {
        if b.len() > MAX_MSG {
            return Err(ProtoErr::TooBig);
        }
        let mut r = Rd::new(b);
        let m = match r.u8()? {
            T_WELCOME => ServerMsg::Welcome { app: r.u16()? },
            T_DENIED => {
                let c = r.u8()?;
                let code = match c {
                    1 => DenyCode::NotOwner,
                    2 => DenyCode::NoSuchNode,
                    3 => DenyCode::NodeExists,
                    4 => DenyCode::TooBig,
                    _ => DenyCode::BadMsg,
                };
                ServerMsg::Denied { code }
            }
            T_FOCUS => ServerMsg::Focus { node: r.u32()? },
            T_UNFOCUS => ServerMsg::Unfocus { node: r.u32()? },
            T_POINTER => ServerMsg::Pointer { world_x: r.u64()? as i64, world_y: r.u64()? as i64, down: r.u8()? != 0 },
            T_KEY => ServerMsg::Key { code: r.u16()?, down: r.u8()? != 0 },
            T_CLOSE => ServerMsg::Close { node: r.u32()? },
            T_SCROLL => ServerMsg::Scroll {
                world_x: r.u64()? as i64,
                world_y: r.u64()? as i64,
                notches: r.u16()? as i16,
            },
            _ => return Err(ProtoErr::UnknownTag),
        };
        r.end()?;
        Ok(m)
    }
}

/// Серверная сторона: реестр владельцев узлов + применение команд.
/// Транспорт (UDP loopback / N-OSI капсулы) подключается снаружи.
pub struct SceneServer {
    pub scene: SceneGraph,
    /// node id → app id владельца.
    owners: std::collections::HashMap<u32, u16>,
    /// app id → фокусное окно.
    focus: std::collections::HashMap<u16, u32>,
    next_app: u16,
}

impl SceneServer {
    pub fn new() -> Self {
        Self { scene: SceneGraph::new(), owners: Default::default(), focus: Default::default(), next_app: 1 }
    }

    pub fn app_count(&self) -> usize {
        self.next_app.saturating_sub(1) as usize
    }

    pub fn owner_of(&self, node: u32) -> Option<u16> {
        self.owners.get(&node).copied()
    }

    /// Регистрация приложения. app_id строго возрастает (детерминизм журнала).
    pub fn hello(&mut self, _name: &str) -> ServerMsg {
        let app = self.next_app;
        self.next_app = self.next_app.wrapping_add(1).max(1);
        ServerMsg::Welcome { app }
    }

    /// Применить сообщение приложения. Изменения — только для своих узлов.
    pub fn apply(&mut self, app: u16, msg: &ClientMsg) -> ServerMsg {
        match msg {
            ClientMsg::Hello { .. } => ServerMsg::Denied { code: DenyCode::BadMsg },
            ClientMsg::Create { node, x, y, text } => {
                if self.scene.index_of(*node).is_some() {
                    return ServerMsg::Denied { code: DenyCode::NodeExists };
                }
                if text.len() > MAX_TEXT {
                    return ServerMsg::Denied { code: DenyCode::TooBig };
                }
                self.scene.add(*node, *x, *y, text);
                self.owners.insert(*node, app);
                self.focus.insert(app, *node);
                ServerMsg::Focus { node: *node }
            }
            ClientMsg::SetPos { node, x, y } => match self.owners.get(node) {
                Some(o) if *o == app => match self.scene.set_pos(*node, *x, *y) {
                    Some(_) => ServerMsg::Focus { node: *node },
                    None => ServerMsg::Denied { code: DenyCode::NoSuchNode },
                },
                Some(_) => ServerMsg::Denied { code: DenyCode::NotOwner },
                None => ServerMsg::Denied { code: DenyCode::NoSuchNode },
            },
            ClientMsg::SetText { node, text } => match self.owners.get(node) {
                Some(o) if *o == app => {
                    if text.len() > MAX_TEXT {
                        return ServerMsg::Denied { code: DenyCode::TooBig };
                    }
                    match self.scene.set_text(*node, text) {
                        Some(_) => ServerMsg::Focus { node: *node },
                        None => ServerMsg::Denied { code: DenyCode::NoSuchNode },
                    }
                }
                Some(_) => ServerMsg::Denied { code: DenyCode::NotOwner },
                None => ServerMsg::Denied { code: DenyCode::NoSuchNode },
            },
            ClientMsg::Destroy { node } => match self.owners.get(node) {
                Some(o) if *o == app => {
                    self.owners.remove(node);
                    self.scene.remove(*node);
                    ServerMsg::Close { node: *node }
                }
                Some(_) => ServerMsg::Denied { code: DenyCode::NotOwner },
                None => ServerMsg::Denied { code: DenyCode::NoSuchNode },
            },
            ClientMsg::Ack { .. } => ServerMsg::Focus { node: 0 },
        }
    }

    pub fn focused_of(&self, app: u16) -> Option<u32> {
        self.focus.get(&app).copied()
    }
}

impl Default for SceneServer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_msg_roundtrip_all_variants() {
        let msgs = vec![
            ClientMsg::Hello { name: "telemetry".into() },
            ClientMsg::Create { node: 7, x: -5_000_000_000, y: 9_000_000_000, text: "PUMP 1".into() },
            ClientMsg::SetText { node: 7, text: "PRESSURE 4.6".into() },
            ClientMsg::SetPos { node: 7, x: 123, y: -456 },
            ClientMsg::Destroy { node: 7 },
            ClientMsg::Ack { seq: 1 << 40 },
        ];
        for m in msgs {
            let b = m.encode();
            assert!(b.len() <= MAX_MSG);
            assert_eq!(ClientMsg::decode(&b), Ok(m), "roundtrip");
        }
    }

    #[test]
    fn server_msg_roundtrip_all_variants() {
        let msgs = vec![
            ServerMsg::Welcome { app: 3 },
            ServerMsg::Denied { code: DenyCode::NotOwner },
            ServerMsg::Focus { node: 7 },
            ServerMsg::Unfocus { node: 7 },
            ServerMsg::Pointer { world_x: -77, world_y: 88, down: true },
            ServerMsg::Key { code: 30, down: false },
            ServerMsg::Scroll { world_x: 12, world_y: -34, notches: -2 },
            ServerMsg::Close { node: 7 },
        ];
        for m in msgs {
            let b = m.encode();
            assert_eq!(ServerMsg::decode(&b), Ok(m), "roundtrip");
        }
    }

    #[test]
    fn decoder_rejects_garbage_without_panicking() {
        // все префиксы валидного пакета — ошибка, не паника
        let full = ClientMsg::Create { node: 1, x: 10, y: 20, text: "AB".into() }.encode();
        for cut in 0..full.len() {
            assert!(ClientMsg::decode(&full[..cut]).is_err(), "обрезано на {cut}");
        }
        assert_eq!(ClientMsg::decode(&[]), Err(ProtoErr::Truncated));
        assert_eq!(ClientMsg::decode(&[99]), Err(ProtoErr::UnknownTag));
        // лишние байты в конце
        let mut extra = full.clone();
        extra.push(0);
        assert_eq!(ClientMsg::decode(&extra), Err(ProtoErr::BadField));
        // гигантский пакет
        assert_eq!(ClientMsg::decode(&vec![1u8; MAX_MSG + 1]), Err(ProtoErr::TooBig));
        // невалидный UTF-8 в строке
        let mut bad = vec![T_HELLO, 0, 1, 0xff];
        assert_eq!(ClientMsg::decode(&bad), Err(ProtoErr::BadUtf8));
        bad[3] = b'a';
        assert!(ClientMsg::decode(&bad).is_ok());
    }

    #[test]
    fn ownership_is_enforced_fail_closed() {
        let mut srv = SceneServer::new();
        let a = match srv.hello("app-a") {
            ServerMsg::Welcome { app } => app,
            _ => panic!(),
        };
        let b = match srv.hello("app-b") {
            ServerMsg::Welcome { app } => app,
            _ => panic!(),
        };
        assert_ne!(a, b);

        let r = srv.apply(a, &ClientMsg::Create { node: 1, x: 0, y: 0, text: "A".into() });
        assert_eq!(r, ServerMsg::Focus { node: 1 });
        assert_eq!(srv.owner_of(1), Some(a));

        // чужое окно: ни позиция, ни текст, ни destroy не проходят
        let h0 = srv.scene.state_hash();
        assert_eq!(
            srv.apply(b, &ClientMsg::SetPos { node: 1, x: 999, y: 999 }),
            ServerMsg::Denied { code: DenyCode::NotOwner }
        );
        assert_eq!(
            srv.apply(b, &ClientMsg::SetText { node: 1, text: "hacked".into() }),
            ServerMsg::Denied { code: DenyCode::NotOwner }
        );
        assert_eq!(
            srv.apply(b, &ClientMsg::Destroy { node: 1 }),
            ServerMsg::Denied { code: DenyCode::NotOwner }
        );
        assert_eq!(srv.scene.state_hash(), h0, "сцена не изменилась");

        // дубликат id — отказ; несуществующий узел — отказ
        assert_eq!(
            srv.apply(b, &ClientMsg::Create { node: 1, x: 0, y: 0, text: "B".into() }),
            ServerMsg::Denied { code: DenyCode::NodeExists }
        );
        assert_eq!(
            srv.apply(b, &ClientMsg::SetPos { node: 404, x: 1, y: 1 }),
            ServerMsg::Denied { code: DenyCode::NoSuchNode }
        );

        // своё окно — разрешено
        let r = srv.apply(a, &ClientMsg::SetPos { node: 1, x: 40, y: 50 });
        assert!(matches!(r, ServerMsg::Focus { .. }));
        let i = srv.scene.index_of(1).unwrap();
        assert_eq!((srv.scene.x[i], srv.scene.y[i]), (40, 50));

        // destroy своим — узел исчез, владение снято
        assert_eq!(srv.apply(a, &ClientMsg::Destroy { node: 1 }), ServerMsg::Close { node: 1 });
        assert!(srv.scene.index_of(1).is_none());
        assert_eq!(srv.owner_of(1), None);
    }

    #[test]
    fn app_ids_are_monotonic_and_welcome_decodes() {
        let mut srv = SceneServer::new();
        let mut ids = Vec::new();
        for i in 0..3 {
            let m = srv.hello(&format!("app{i}"));
            let b = m.encode();
            assert_eq!(ServerMsg::decode(&b).unwrap(), m);
            if let ServerMsg::Welcome { app } = m {
                ids.push(app);
            }
        }
        assert_eq!(ids, vec![1, 2, 3]);
        assert_eq!(srv.app_count(), 3);
    }
}
