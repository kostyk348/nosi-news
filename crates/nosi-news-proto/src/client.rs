//! Потребитель `ServerMsg`: состояние портала (окно приложения-клиента).
//!
//! Это вторая половина протокола. Без неё сообщения композитора — просто
//! байты: проверить, что фокус/указатель/колесо/клавиши действительно доходят
//! и меняют картинку у приложения, было нечем. Здесь ровно то состояние,
//! которое портал ведёт по входящим сообщениям, и ответы, которые он шлёт.

use crate::{ClientMsg, ServerMsg};

/// Состояние портала: что видит и помнит приложение-клиент.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PortalState {
    /// Узел в фокусе (если композитор его дал).
    pub focused: Option<u32>,
    /// Указатель в мировых координатах.
    pub cursor: (i64, i64),
    /// Кнопка мыши нажата.
    pub down: bool,
    /// Накопленная прокрутка в строках: > 0 — вверх.
    pub scroll_lines: i32,
    /// Сколько клавиш принято и какая была последней.
    pub keys: u32,
    pub last_key: Option<u16>,
    /// Композитор попросил закрыть окно.
    pub closed: Option<u32>,
    /// Сколько сообщений применено (для журнала).
    pub applied: u32,
}

impl PortalState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Применить сообщение композитора. Возвращает ответ клиента, если он нужен.
    pub fn apply(&mut self, msg: &ServerMsg) -> Option<ClientMsg> {
        self.applied += 1;
        match msg {
            ServerMsg::Focus { node } => {
                self.focused = Some(*node);
                None
            }
            ServerMsg::Unfocus { node } => {
                if self.focused == Some(*node) {
                    self.focused = None;
                }
                None
            }
            ServerMsg::Pointer { world_x, world_y, down } => {
                self.cursor = (*world_x, *world_y);
                self.down = *down;
                None
            }
            ServerMsg::Scroll { notches, .. } => {
                // Три строки на щелчок колеса — как в большинстве терминалов.
                self.scroll_lines = (self.scroll_lines + *notches as i32 * 3).clamp(-10_000, 10_000);
                None
            }
            ServerMsg::Key { code, down } => {
                if *down {
                    self.keys += 1;
                    self.last_key = Some(*code);
                }
                None
            }
            ServerMsg::Close { node } => {
                self.closed = Some(*node);
                // Приложение подтверждает: оно приняло просьбу закрыться.
                Some(ClientMsg::Ack { seq: 0 })
            }
            ServerMsg::Welcome { .. } | ServerMsg::Denied { .. } => None,
        }
    }

    /// Прокрутка до конца вниз (частый жест пользователя — «в конец журнала»).
    pub fn scroll_to_bottom(&mut self) {
        self.scroll_lines = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_and_pointer_reach_the_portal() {
        let mut st = PortalState::new();
        st.apply(&ServerMsg::Focus { node: 7 });
        assert_eq!(st.focused, Some(7));
        st.apply(&ServerMsg::Pointer { world_x: 120, world_y: -40, down: true });
        assert_eq!(st.cursor, (120, -40));
        assert!(st.down);
        st.apply(&ServerMsg::Pointer { world_x: 121, world_y: -41, down: false });
        assert!(!st.down, "кнопка отпущена");
        st.apply(&ServerMsg::Unfocus { node: 7 });
        assert_eq!(st.focused, None, "фокус снят");
    }

    #[test]
    fn wheel_scrolls_the_content_and_signs_are_opposite() {
        let mut st = PortalState::new();
        st.apply(&ServerMsg::Scroll { world_x: 0, world_y: 0, notches: 2 });
        assert_eq!(st.scroll_lines, 6, "два щелчка вверх — шесть строк");
        st.apply(&ServerMsg::Scroll { world_x: 0, world_y: 0, notches: -1 });
        assert_eq!(st.scroll_lines, 3, "вниз уменьшает прокрутку");
    }

    #[test]
    fn keys_are_counted_and_close_asks_for_an_ack() {
        let mut st = PortalState::new();
        st.apply(&ServerMsg::Key { code: 30, down: true });
        st.apply(&ServerMsg::Key { code: 31, down: true });
        st.apply(&ServerMsg::Key { code: 31, down: false }); // отпускание не считается
        assert_eq!(st.keys, 2);
        assert_eq!(st.last_key, Some(31));

        let reply = st.apply(&ServerMsg::Close { node: 5 });
        assert_eq!(st.closed, Some(5));
        assert_eq!(reply, Some(ClientMsg::Ack { seq: 0 }), "закрытие подтверждается");
    }

    #[test]
    fn junk_state_is_bounded_not_unbounded() {
        let mut st = PortalState::new();
        for _ in 0..5_000 {
            st.apply(&ServerMsg::Scroll { world_x: 0, world_y: 0, notches: 32000 });
        }
        assert!(st.scroll_lines <= 10_000, "прокрутка обязана быть ограничена");
    }
}
