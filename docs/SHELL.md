# Шелл: полная кастомизация

`nosi-shell` — слой интерфейса поверх сцены: панель, виджеты, уведомления, звук.
Всё описывается конфигом `shell.ron`; код только исполняет.

## Конфиг по умолчанию

```ron
(
    font_set: "stalinist",              // id из набора шрифтов
    theme: (
        bg:         "#07090b",
        panel:      "#161b22",
        panel_dark: "#080a0d",
        border:     "#222b34",
        text:      "#cfd6dd",
        muted:      "#6c7a88",
        accent:     "#ffb454",
        ok:         "#6fd3a6",
        warn:       "#ffb454",
        danger:     "#e8532f",
    ),
    bar: (
        height: 40,
        left:   [ Icon, Brand, Node ],
        center: [ Spacer, Label("СЕКТОР 07 / РЕАКТОРНЫЙ ОТСЕК"), Spacer ],
        right:  [ Peers, Medium, Loss, Clock("%H:%M") ],
    ),
    notifications: ( max: 4, ttl_ms: 8000, width: 320 ),
)
```

## Виджеты

| Виджет | Что показывает |
|---|---|
| `Icon` | иконка продукта (изометрический стек) |
| `Brand` | надпись `N-OSI // NEWS` |
| `Node` | идентификатор узла N-OSI |
| `Peers` | число пиров |
| `Medium` | носитель (`UDP` / `ETH`) |
| `Loss` | потери, краснеют при > 5% |
| `Clock("%H:%M")` | часы (строку заполняет цикл сессии) |
| `Label("…")` | статическая подпись |
| `Spacer` | растяжка между блоками |
| `Sep` | вертикальный разделитель |
| `Section` | сектор/зона (из состояния) |
| `Notifications` | счётчик уведомлений |
| `Layout` | номер выхода (монитора) |
| `Battery` / `Temp` | заряд, температура узла |
| `Hint("…")` | подсказка по клавишам |

Порядок в `left` / `center` / `right` — и есть раскладка панели. Меняешь местами —
меняется интерфейс, пересборка не нужна.

## Шрифты

`font_set` — id одного из наборов в `nosi-news-render::typeface::SETS`:

| id | заголовки | тело |
|---|---|---|
| `stalinist` | Stalinist One | PT Mono |
| `tektur` | Tektur | Fira Mono |
| `unbounded` | Unbounded | Fira Mono |
| `ptm` | PT Mono | PT Mono |

## Док и проверка конфига

```ron
dock: Some(( height: 44, items: [ "ТЕРМИНАЛ", "СХЕМЫ", "ТЕЛЕМЕТРИЯ" ] )),
```

```bash
nosi-news --shell-check                      # что понял шелл + предупреждения
nosi-news --shell-demo --config my.ron       # посмотреть свой конфиг
```

`--shell-check` печатает разобранную панель, док, политику уведомлений и предупреждает,
если нет часов, слишком много уведомлений или высота панели вне 28..80 px.

## Мониторы по сети

Мир один: экран — это камера в общий `i64`-мир, а не отдельный буфер. Поэтому «монитор»
может быть локальным (DRM/KMS) или удалённым — физически у другого узла N-OSI:

```rust
let mut layout = Layout::single(1280, 720);
layout.add(Output::new(1, 1280, 0, 1920, 1080).remote("node-b"));  // экран у друга
```

Что это значит по данным:

| Что | Объём | Механизм |
|---|---|---|
| перемещение окна | 22 Б дельта | `SCENE_DELTA` капсула, сходимость по `state_hash` |
| права на окно/зону | подписанная Capability | L3, fail-closed |
| свой экран | локальный DRM | `SeatBackend` |

Готово: единый мир, камера на выход, репликация дельт и права (тесты сходимости в `n-osi`),
пометка `Output::remote` в модели. Не готово: клиент `--view <peer>`, который подписывается
на чужой узел и рисует его мир (следующий шаг — нужен `nosi-tund` в роли транспорта).

## Уведомления

```rust
let mut notes = NotificationCenter::new(cfg.notifications.max);
notes.push(Notification::new("Давление", "4.6 → 5.2 бар", Level::Warn).at(now_ms));
let removed = notes.expire(now_ms, cfg.notifications.ttl_ms); // просрочка
```

- уровни: `Info` (мята), `Warn` (янтарь), `Critical` (ржавчина) — цвет полосы и полоски TTL;
- новые сверху, лимит `max` вытесняет старые;
- транспорт не привязан: D-Bus, N-OSI-капсула или собственный демон наполняют очередь.

## Звук

```rust
use nosi_shell::sound::{SoundBackend, SystemSound, Sound};
let mut snd = SystemSound;
snd.play(Sound::Warn);      // Windows: MessageBeep; Linux/CI: тишина
```

Заглушка `NullSound` пишет вызовы в вектор — так звук проверяется в тестах без динамика.

## Мультимонитор

Выходы — прямоугольники мира (`core::output::Layout`), у каждого своя камера:

```rust
let mut layout = Layout::single(1280, 720);
layout.add(Output::new(1, 1280, 0, 1280, 720));   // второй экран справа
let cam1 = layout.camera_for(1, &base_cam).unwrap();
```

Кадр на экран рендерится отдельно и склеивается `render::blit_scaled` — именно так
сделан `docs/multimonitor.png` (`cargo run -p nosi-news -- --duo`).

## Что ещё нужно для «полного шелла»

| Возможность | Состояние |
|---|---|
| панель, виджеты, тема, шрифты | готово (9 тестов) |
| уведомления (модель, TTL, уровни) | готово |
| звук | Windows системный, Linux — заглушка |
| часы | строка из состояния (источник времени — вызывающий цикл) |
| сеть в панели | поля `peers`/`medium`/`loss` есть; наполнять из `nosi-tund --ui` — следующий шаг |
| лаунчер/док | нет |
| горячие клавиши шелла | базовые в `core::keys` |
