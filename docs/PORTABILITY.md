# Переносимость: что зависит от ОС, а что нет

Короткий ответ: **ядро и протокол приложений уже не зависят от ОС**, Linux-специфичны
только два слоя — вывод на экран и Wayland-совместимость (это протокол Unix).

## Что от ОС НЕ зависит (собирается и тестируется на Windows)

| Слой | Крейт | Тесты |
|---|---|---|
| Сцена SoA, мир i64 | `nosi-l5-surface` | 6 |
| Камера, LOD, culling, хит-тест, WM, клавиатура, мультимонитор | `nosi-news-core` | 24 |
| Софтверный рендер RGBA, шрифт, Portal-пиксели, PNG | `nosi-news-render` | 9 |
| Протокол приложений (владение, fail-closed) | `nosi-news-proto` | 5 |
| Репликация сцены по N-OSI (дельты 22 Б) | `n-osi` | 72 |
| Абстракция seat (`SeatBackend`) | `nosi-news-display` | 3 |

Итого **47 тестов на Windows** + 72 на стеке — всё это переносимо как есть.

## Чем закрывается каждая ОС (слой seat)

`SeatBackend` — три метода: `size()`, `present(rgba)`, `poll() → Vec<RawInput>`.
Реализации:

| ОС | Вывод | Ввод | Статус |
|---|---|---|---|
| Linux (TTY) | DRM/KMS dumb-buffer + page flip | evdev (`InputHub`) | 🟡 код есть, на живом экране не запускался |
| Linux (X11/Wayland-сессия) | окно minifb | minifb | ✅ проверено |
| Windows / macOS | окно minifb | minifb | ✅ проверено (скриншот `screenshot-seat-crossplatform.png`) |
| headless (CI) | `NullSeat` — кадр в память | скрипт | ✅ тест |

Дальше по каждой ОС добавляются «родные» бэкенды, интерфейс не меняется:
Windows — DXGI/D3D-свопчейн или DIB + Raw Input + OLE-буфер; macOS — CGDisplay + CGEventTap.

## Мост к приложениям Windows (проверено)

`nosi-news-capture` снимает чужое окно через GDI `PrintWindow(PW_RENDERFULLCONTENT)`
и кладёт его Portal-узлом в сцену:

```bash
nosi-news --capture-demo "Chromium"
# мост: ОКНО «kostyk348/nosi-news - Chromium» 1295×687 → docs/capture-bridge.png
# (подойдёт любой заголовок: Chromium, Notepad, xterm — имя окна это просто строка)
```

Ограничение названо прямо: **ввод не пробрасывается** — смотреть можно, кликать в чужое
окно нельзя (для этого нужны хуки уровня ОС). Это следующий шаг моста.

## Что принципиально Linux-only

| Слой | Почему | Что вместо на других ОС |
|---|---|---|
| Wayland-эндпоинт (`wl_*`) | протокол требует unix-сокетов и передачи fd (`SCM_RIGHTS`); на Windows AF_UNIX есть, передачи fd нет | **наш протокол** `nosi-news-proto` поверх N-OSI-капсул — работает везде |
| Xwayland | это X-сервер под Wayland | Portal-узлы: буфер любого окна (DXGI Desktop Duplication / PrintWindow на Windows) |
| evdev/xkbcommon | интерфейсы Linux | Raw Input + своя раскладка; keymap отдаём клиентам только там, где есть `wl_seat` |

## Как это выглядит в коде

```rust
// одинаково на всех ОС:
let mut seat = MinifbSeat::open("N-OSI · NeWS desktop", SeatMode { width: 960, height: 600 })?;
loop {
    for ev in seat.poll() { /* Rel / Btn / Key → WM */ }
    seat.present(&frame.rgba)?;
}
```

Linux-сессия меняет только конструктор: `DrmSeat::open(..)` + `InputHub::open()`.

## Вывод

- **Полная замена X11/Wayland** — задача Linux (протоколы чужие).
- **Один и тот же десктоп/сцена/приложения** — кроссплатформенно, если приложения
  говорят нашим протоколом (L3-капсулы), а не `wl_shm`.
- Для чужих приложений на каждой ОС нужен свой мост к пиксельному буферу;
  Portal-узел — общая точка стыковки.
