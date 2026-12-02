<div align="center">

<img src="docs/icon.png" width="132" alt="N-OSI NeWS"/>

# N-OSI // NEWS

[![license](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-3fa66a.svg)](#лицензия)

**Свой десктоп-сервер и оконный менеджер поверх N-OSI.**<br/>
Бесконечный холст вместо буфера кадров · репликация сцены подписанными дельтами ·
чужие приложения через Wayland/X11-мост и пиксельные Portal-узлы.

</div>

![hero](docs/hero.png)

---

## Что это

- **Десктоп, а не картинка.** Приложение отдаёт узлы сцены (окно, карточку, панель), а композитор
  сам решает, как это нарисовать — текст, LOD, зум, отсечение.
- **Сеть вместо сокетов.** Состояние сцены расходится по N-OSI капсулами: дельта перемещения
  окна — **22 байта**, права — подписанные Capability на каждое окно.
- **Чужие приложения живут внутри.** X11-программы — через Xwayland (проверено: `xeyes`
  нарисован нашим рендерером), Windows-окна — через GDI-захват в Portal-узел.

## Смотреть

| Живая сессия: X11-приложение в нашем холсте | Мост: окно Windows внутри десктопа |
|---|---|
| ![session](docs/session-frame.png) | ![capture](docs/capture-bridge.png) |

---

## Возможности

### Десктоп и окна

| | |
|---|---|
| Мир | `i64`, бесконечный холст, камера `pan` / `zoom`-под-курсор |
| LOD | Full → Compact → Badge по масштабу, стабильно и воспроизводимо |
| Окна | фокус, z-order, перетаскивание по `xdg_toplevel.move`, плиты с засечками |
| Мультимонитор | выходы как прямоугольники мира, камера на каждый экран (`core::Layout`) |
| Детерминизм | golden-PNG в CI, байт-в-байт |

### Ввод

| | |
|---|---|
| Клавиатура | физические коды, модификаторы, CapsLock, раскладки **EN/RU**, биндинги |
| Биндинги | `Super+Esc`, `Alt+Tab`, `Ctrl+Shift+Q`, `Super+←/→`, `Ctrl+±`, `Super+Space` |
| Клиентам | `wl_seat`: XKB-keymap (xkbcommon), `repeat_info`, `evdev+8`, указатель |
| Буфер | `wl_data_device_manager`: selection и DnD — e2e A→B |

### Совместимость

| | |
|---|---|
| Wayland | `wl_compositor`, `wl_shm`, `xdg_shell`, `wl_output`, `wl_seat`, `wl_data_device_manager` |
| X11 | Xwayland поверх нашего сокета: `xdpyinfo` и окно `xeyes` в CI |
| Windows | GDI `PrintWindow` → Portal-узел (`--capture-demo "Google Chrome"`) |
| Ограничение | ввод в захваченное окно не пробрасывается (нужны хуки ОС) |

---

## Шелл: свой QuickShell

`nosi-shell` — панель, виджеты, уведомления и звук, целиком из конфига **`shell.ron`**:
палитра, состав панели (`left`/`center`/`right`), шрифтовой набор, политика уведомлений.
Меняешь файл — меняется интерфейс, пересборка не нужна.

```ron
bar: ( height: 40,
       left:   [ Icon, Brand, Node ],
       center: [ Label("СЕКТОР 07 / РЕАКТОРНЫЙ ОТСЕК") ],
       right:  [ Peers, Medium, Loss, Clock("%H:%M") ] )
```

| Шелл с уведомлениями | Мультимонитор: камера на каждый экран |
|---|---|
| ![shell](docs/shell.png) | ![duo](docs/multimonitor.png) |

Подробности и все ключи: [`docs/SHELL.md`](docs/SHELL.md). Проверка своего конфига:
`nosi-news --shell-check --config my.ron`.

Мир один, поэтому **экран может быть удалённым**: `Output::remote("node-b")` — часть
стола физически у другого узла, картинка приходит репликацией сцены (дельта окна — 22 Б).
Уже работает по UDP: `--serve-scene 0.0.0.0:7100` на одном узле, `--view <ip>:7100` на другом.

| Удалённый экран: сцена, принятая по UDP | |
|---|---|
| ![view](docs/view-remote.png) | |

## Быстрый старт

```bash
cargo test                                              # 50+ тестов, headless
cargo run -p nosi-news -- --hero                        # витринный кадр → docs/hero.png
cargo run -p nosi-news -- --session                     # сессия: Wayland + Xwayland (Linux)
cargo run -p nosi-news --features window -- --window    # живое окно на любой ОС
cargo run -p nosi-news -- --capture-demo "Google Chrome"  # Windows-мост
cargo run -p nosi-news -- --shell-demo                  # панель + уведомления
cargo run -p nosi-news -- --duo                         # мультимонитор
cargo run -p nosi-news -- --seat                        # DRM/KMS на TTY (docs/LINUX-SEAT.md)
```

## Архитектура

```
nosi-news-core      мир i64 · камера · LOD · отсечение · WM · клавиатура · мультимонитор
nosi-news-render    RGBA-рендер · TTF-шрифты · Portal-пиксели · минимап · CRT-эффекты
nosi-news-proto     протокол приложений: окна, ввод, владение (fail-closed)
nosi-news-display   SeatBackend: DRM/KMS+evdev (Linux) · minifb (любая ОС) · NullSeat (CI)
nosi-news-wayland   Wayland-эндпоинт (Linux): compositor / shm / xdg_shell / seat / data_device
nosi-news-capture   захват чужих окон: GDI PrintWindow (Windows)
nosi-news           бинарь: кадры, сессия, окно, мост, seat
```

Почему так — [`docs/X11-WAYLAND-REPLACEMENT.md`](docs/X11-WAYLAND-REPLACEMENT.md) (матрица паритета
и конфликты) и [`docs/PORTABILITY.md`](docs/PORTABILITY.md) (что переносимо, что Linux-only).

## Типографика и стиль

Индустриальная пара: **Stalinist One** (заголовки, тяжёлый конструктивизм) + **PT Mono**
(телеметрия, машинка). Обе OFL, с кириллицей, вшиты в бинарь.
Образец: [`docs/fonts.png`](docs/fonts.png).

## Статус

| Готово | Дальше |
|---|---|
| сцена, камера, WM, LOD, мультимонитор | DRM-запуск на живом TTY |
| Wayland-эндпоинт + Xwayland + буфер + DnD | GPU-плоскости (видео/3D) |
| клавиатура, keymap клиентам, перетаскивание окон | IME и доступность |
| Windows-мост (захват) | проброс ввода в захваченное окно |
| сессия одной командой · шелл-конфиг · уведомления | звук на Linux, лаунчер, сеть в панели |

## Лицензия

Двойная лицензия на выбор:

| Лицензия | Файл | Что даёт |
|---|---|---|
| MIT | [`LICENSE-MIT`](LICENSE-MIT) | можно всё, включая закрытые продукты; сохрани копирайт |
| Apache-2.0 | [`LICENSE-APACHE`](LICENSE-APACHE) | то же + явная патентная гарантия |

Почему не AGPL: сетевой копилефт для десктоп-сервера отпугивает разработчиков приложений,
а нам нужны чужие окна внутри. Композитор должен быть максимально встраиваемым.

Шрифты — SIL OFL 1.1 (`crates/nosi-news-render/assets/OFL.txt`). Протокол Wayland —
MIT (`wayland-protocols`). Вендорная копия `nosi-l5-surface` здесь под MIT/Apache;
её исходный проект `n-osi` остаётся под AGPL-3.0 — это два разных выпуска одного кода.
