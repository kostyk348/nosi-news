//! Центр уведомлений: очередь с ограничением, TTL и уровнями.
//!
//! Не привязан ни к D-Bus, ни к Windows toast: это модель, которую любой
//! транспорт (N-OSI-капсула, D-Bus, собственный демон) наполняет снаружи.

/// Уровень: цвет и звук зависят от него.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Critical,
}

#[derive(Debug, Clone)]
pub struct Notification {
    pub title: String,
    pub body: String,
    pub level: Level,
    /// Когда создано (в миллисекундах от старта сессии).
    pub created_ms: u64,
}

impl Notification {
    pub fn new(title: &str, body: &str, level: Level) -> Self {
        Self { title: title.into(), body: body.into(), level, created_ms: 0 }
    }

    pub fn at(mut self, now_ms: u64) -> Self {
        self.created_ms = now_ms;
        self
    }

    /// Сколько ещё жить (0 — пора убирать).
    pub fn life_left(&self, now_ms: u64, ttl_ms: u64) -> u64 {
        let age = now_ms.saturating_sub(self.created_ms);
        ttl_ms.saturating_sub(age)
    }
}

/// Очередь уведомлений: новые сверху, старые вытесняются по лимиту.
#[derive(Debug, Default)]
pub struct NotificationCenter {
    items: Vec<Notification>,
    max: usize,
}

impl NotificationCenter {
    pub fn new(max: usize) -> Self {
        Self { items: Vec::new(), max: max.max(1) }
    }

    pub fn push(&mut self, n: Notification) {
        // новые показываем первыми
        self.items.insert(0, n);
        self.items.truncate(self.max);
    }

    /// Убрать просроченные; вернуть, сколько удалено.
    pub fn expire(&mut self, now_ms: u64, ttl_ms: u64) -> usize {
        let before = self.items.len();
        self.items.retain(|n| n.life_left(now_ms, ttl_ms) > 0);
        before - self.items.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Notification> {
        self.items.iter()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn max(&self) -> usize {
        self.max
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_on_top_and_limit_enforced() {
        let mut c = NotificationCenter::new(3);
        for i in 0..5 {
            c.push(Notification::new(&format!("t{i}"), "b", Level::Info));
        }
        assert_eq!(c.len(), 3);
        assert_eq!(c.iter().next().unwrap().title, "t4", "новые сверху");
    }

    #[test]
    fn ttl_expires_only_old_ones() {
        let mut c = NotificationCenter::new(4);
        c.push(Notification::new("старое", "b", Level::Info).at(0));
        c.push(Notification::new("новое", "b", Level::Warn).at(9_000));
        assert_eq!(c.expire(9_500, 8_000), 1, "старое умерло");
        assert_eq!(c.len(), 1);
        assert_eq!(c.iter().next().unwrap().title, "новое");
        assert_eq!(c.expire(20_000, 8_000), 1, "и новое тоже");
        assert!(c.is_empty());
    }

    #[test]
    fn life_left_is_clamped() {
        let n = Notification::new("x", "y", Level::Critical).at(1_000);
        assert_eq!(n.life_left(1_000, 8_000), 8_000);
        assert_eq!(n.life_left(9_000, 8_000), 0);
        assert_eq!(n.life_left(20_000, 8_000), 0);
    }
}
