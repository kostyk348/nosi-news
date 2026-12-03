//! Транспорт протокола: кадры с префиксом длины поверх `std::net::TcpStream`.
//!
//! Зачем свой транспорт: без него протокол — это только `encode`/`decode`, и
//! «сообщения ходят» проверить нечем. Здесь ровно один формат кадра —
//! `u32` длина (big-endian) + тело — и жёсткий предел, чтобы поток не мог
//! попросить гигабайт памяти под кадр.

use crate::{ClientMsg, ProtoErr, ServerMsg, MAX_MSG};
use std::io::{Error, ErrorKind, Read, Write};
use std::net::TcpStream;

/// Максимальный кадр: сообщение плюс небольшой запас на служебные поля.
pub const MAX_FRAME: usize = MAX_MSG + 64;

/// Записать кадр: длина + тело.
pub fn write_frame(s: &mut TcpStream, payload: &[u8]) -> std::io::Result<()> {
    if payload.len() > MAX_FRAME {
        return Err(Error::new(ErrorKind::InvalidInput, "кадр больше предела"));
    }
    s.write_all(&(payload.len() as u32).to_be_bytes())?;
    s.write_all(payload)?;
    s.flush()
}

/// Прочитать кадр целиком. Обрезанный или чрезмерный кадр — ошибка, не паника.
pub fn read_frame(s: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut hdr = [0u8; 4];
    s.read_exact(&mut hdr)?;
    let n = u32::from_be_bytes(hdr) as usize;
    if n == 0 || n > MAX_FRAME {
        return Err(Error::new(
            ErrorKind::InvalidData,
            format!("кадр недопустимой длины: {n} (предел {MAX_FRAME})"),
        ));
    }
    let mut buf = vec![0u8; n];
    s.read_exact(&mut buf)?;
    Ok(buf)
}

fn bad(e: ProtoErr) -> Error {
    Error::new(ErrorKind::InvalidData, format!("{e:?}"))
}

/// Отправить сообщение клиента (приложение → композитор).
pub fn send_client(s: &mut TcpStream, msg: &ClientMsg) -> std::io::Result<()> {
    write_frame(s, &msg.encode())
}

/// Отправить сообщение сервера (композитор → приложение).
pub fn send_server(s: &mut TcpStream, msg: &ServerMsg) -> std::io::Result<()> {
    write_frame(s, &msg.encode())
}

/// Принять сообщение клиента.
pub fn recv_client(s: &mut TcpStream) -> std::io::Result<ClientMsg> {
    let frame = read_frame(s)?;
    ClientMsg::decode(&frame).map_err(bad)
}

/// Принять сообщение сервера.
pub fn recv_server(s: &mut TcpStream) -> std::io::Result<ServerMsg> {
    let frame = read_frame(s)?;
    ServerMsg::decode(&frame).map_err(bad)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use std::thread;

    fn pair() -> (TcpStream, TcpStream) {
        let l = TcpListener::bind("127.0.0.1:0").expect("слушатель на loopback");
        let addr = l.local_addr().unwrap();
        let client = TcpStream::connect(addr).expect("подключение");
        let (server, _) = l.accept().expect("принят");
        (client, server)
    }

    #[test]
    fn server_messages_round_trip_over_a_real_socket() {
        let (mut client, mut server) = pair();
        let msgs = [
            ServerMsg::Focus { node: 42 },
            ServerMsg::Pointer { world_x: -7, world_y: 900, down: true },
            ServerMsg::Scroll { world_x: 120, world_y: -300, notches: -3 },
            ServerMsg::Key { code: 30, down: true },
            ServerMsg::Close { node: 42 },
        ];
        let to_send = msgs.to_vec();
        let t = thread::spawn(move || {
            for m in &to_send {
                send_server(&mut server, m).expect("отправка");
            }
        });
        for ожидание in &msgs {
            let got = recv_server(&mut client).expect("приём");
            assert_eq!(&got, ожидание, "сообщение не совпало");
        }
        t.join().unwrap();
    }

    #[test]
    fn client_messages_round_trip_over_a_real_socket() {
        let (mut client, mut server) = pair();
        let t = thread::spawn(move || {
            let hello = recv_client(&mut server).expect("hello");
            assert_eq!(hello, ClientMsg::Hello { name: "TERM".into() });
            let ack = recv_client(&mut server).expect("ack");
            assert_eq!(ack, ClientMsg::Ack { seq: 9 });
        });
        send_client(&mut client, &ClientMsg::Hello { name: "TERM".into() }).unwrap();
        send_client(&mut client, &ClientMsg::Ack { seq: 9 }).unwrap();
        t.join().unwrap();
    }

    #[test]
    fn oversized_frame_is_an_error_not_an_allocation() {
        let (mut client, mut server) = pair();
        // вручную объявляем кадр больше предела
        let n = (MAX_FRAME + 1) as u32;
        std::io::Write::write_all(&mut client, &n.to_be_bytes()).unwrap();
        let err = read_frame(&mut server).expect_err("должно быть ошибкой");
        assert_eq!(err.kind(), ErrorKind::InvalidData);
    }

    #[test]
    fn truncated_frame_is_an_error() {
        let (mut client, mut server) = pair();
        // обещали 10 байт, отдали 3 и закрыли
        std::io::Write::write_all(&mut client, &10u32.to_be_bytes()).unwrap();
        std::io::Write::write_all(&mut client, b"abc").unwrap();
        drop(client);
        let err = read_frame(&mut server).expect_err("обрезанный кадр — ошибка");
        assert_eq!(err.kind(), ErrorKind::UnexpectedEof);
    }
}
