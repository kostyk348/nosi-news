<div align="center">

<img src="docs/icon.png" width="120" alt="N-OSI NeWS"/>

# N-OSI // NEWS

**Сетевой десктоп-сервер и композитор вместо X11/Wayland.**<br/>
Один бесконечный `i64`-мир · окна как дельты 22 байта · чужие приложения внутри · шелл из конфига.

[![CI](https://github.com/kostyk348/nosi-news/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/kostyk348/nosi-news/actions/workflows/ci.yml)
[![License: MITPA-1.3](https://img.shields.io/badge/license-MITPA--1.3-red.svg)](LICENSE)
[![rust](https://img.shields.io/badge/rust-2021-CE422B.svg)](https://www.rust-lang.org/)
[![platform](https://img.shields.io/badge/platform-Linux%20%7C%20Windows-2f81f7.svg)](#совместимость)
[![wayland](https://img.shields.io/badge/Wayland-compositor-ffb454.svg)](#совместимость)
[![x11](https://img.shields.io/badge/X11-Xwayland-A42121.svg)](#совместимость)
[![tests](https://img.shields.io/badge/tests-148%20passing-3fa66a.svg)](#быстрый-старт)
[![release](https://img.shields.io/badge/release-v0.7.1-bb7125.svg)](https://github.com/kostyk348/nosi-news/releases/latest)

[Сайт](https://kostyk348.github.io/nosi-news/) · [Русский](README.md) · [English](README.en.md)

Текущая версия — **v0.7.1** · [все релизы](https://github.com/kostyk348/nosi-news/releases).

</div>

![hero](docs/hero.png)

---

## Что это

- **Десктоп, а не картинка.** Приложение отдаёт узлы сцены — окно, карточку, панель, — а
  композитор сам решает, как это нарисовать: текст, LOD, зум, отсечение.
- **Сеть вместо сокетов.** Мир расходится дельтами: перемещение окна — `22 байта`. Права на
  окно — подписанная `Capability`, отказ по умолчанию.
- **Чужие приложения внутри.** X11 — через Xwayland (в CI реальный `xeyes` рисуется нашим
  рендерером), Wayland-клиенты — по протоколу, окна Windows — GDI-захватом в Portal-узел.

> Экран — это камера в общий мир. Поэтому монитор может быть физически у другого человека:
> `--serve-scene` на одном узле, `--view` на другом.

---

## Смотреть

| Шелл: панель из конфига, уведомления, док | Удалённый экран: мир, принятый по UDP |
|---|---|
| ![shell](docs/shell.png) | ![view](docs/view-remote.png) |

| X11-приложение в нашем холсте | Окно Windows как Portal-узел |
|---|---|
| ![session](docs/session-frame.png) | ![capture](docs/capture-bridge.png) |

---

## Возможности

### Десктоп

| | |
|---|---|
| Мир | `i64`, бесконечный холст, камера `pan` / `zoom`-под-курсор |
| LOD | Full → Compact → Badge — только от масштаба, кадры стабильны |
| Окна | фокус, z-order, перетаскивание, плиты с засечками, ширина по тексту |
| Миникарта | карта мира в углу: клик переносит камеру в точку, перетаскивание — скраб по миру (обратное преобразование `MinimapGeometry::from_map`) |
| Перетаскивание | тень снаружи окна, сетка привязки во время таска; на отпускании окно привязывается к узлу сетки 8 px (`Wm::snap_grid`) |
| Мультимонитор | выходы как прямоугольники мира, камера на каждый экран, `Output::remote` |
| Детерминизм | рендер воспроизводим: проверки кадра побайтово в тестах |

### Ввод

| | |
|---|---|
| Клавиатура | физические коды, модификаторы, CapsLock, раскладки **EN/RU**, автоповтор |
| Биндинги | `Super+Esc` — выход, `Alt+Tab` / `Shift+Alt+Tab` — перебор всех окон, `Ctrl+Shift+Q` и `Alt+F4` — закрыть окно с фокусом, `Super+↑` — обзор всего мира, `Super+↓` — камера по умолчанию, `Super+←/→` — перебор, `Super+Shift+стрелки` — сдвинуть окно с фокусом на шаг сетки без мыши, `Ctrl+=`/`Ctrl+-` — зум, `Alt+Space` — раскладка, `Super+1..9` — лаунчер из `shell.ron` (пункт по номеру), `Super+L` — экранная блокировка (PIN через `NOSI_NEWS_PIN`, 4+ цифр), `Super+M` — максимизация окна, `Super+Ctrl+стрелки` — размер окна (край тянется мышью) |
| Клиентам | `wl_seat`: XKB-keymap (xkbcommon), `repeat_info`, `evdev+8`, `wl_pointer` |
| Буфер | `wl_data_device_manager`: selection и DnD — e2e A→B |

### Совместимость

| | |
|---|---|
| Wayland | `wl_compositor`, `wl_shm`, `xdg_shell`, `wl_output`, `wl_seat`, `wl_data_device_manager` |
| X11 | Xwayland поверх нашего сокета: `xdpyinfo` и окно `xeyes` в CI |
| Windows | GDI `PrintWindow` → Portal-узел (`--capture-demo "Chromium"`) |
| Ограничение | ввод в захваченное окно не пробрасывается (нужны хуки ОС) |

### Сеть и шелл

| | |
|---|---|
| Поток сцены | `HELLO` → `SNAPSHOT` → дельты; 24–26 дельт/с ≈ 0.6 КБ/с на движущееся окно |
| Удалённый экран | `--serve-scene 0.0.0.0:7100` / `--view <ip>:7100`, `state_hash` совпадает |
| Шелл | панель, виджеты, док, тема, шрифты, уведомления, звук — всё в `shell.ron` |
| Проверка | `--shell-check` находит опечатки и предупреждает о странном конфиге |

---

## Скачать

Готовые бинари — в [релизах](https://github.com/kostyk348/nosi-news/releases/latest):

| Платформа | Файл |
|---|---|
| Windows | `nosi-news-v0.6.1-win64.zip` (`nosi-news.exe`) |
| Linux | `nosi-news-v0.6.1-linux-x86_64.tar.gz` |

Проверка после скачивания: `nosi-news --version` → `nosi-news 0.6.1 (N-OSI NeWS)`.

## Скачать и запустить

1. Взять `nosi-news-vX.Y.Z-win64.zip` (или `linux-x86_64.tar.gz`) из релизов.
2. Распаковать в любую папку, запустить `run.cmd` (Linux — `./run.sh`).
3. Меню: демо-кадры, живое окно, проверка окружения.

```text
nosi-news.exe --demo      → demo/1-desktop.png … 6-hdr-vrr.png
nosi-news.exe --window    → живое окно: перетаскивание, зум, фокус
nosi-news.exe --doctor    → EGL, D-Bus, Wayland, DRM: что доступно здесь
nosi-news.exe --help      → все режимы
```

## Сборка из исходников

```bash
cargo test                                               # 65 тестов, headless
cargo run -p nosi-news -- --hero                         # витринный кадр → docs/hero.png
cargo run -p nosi-news -- --shell-demo                   # панель + уведомления
cargo run -p nosi-news -- --shell-check                  # проверить shell.ron

### Сессия при входе (GDM/LightDM/SDDM)

```bash
cargo build --release -p nosi-news --features session
sudo install -Dm755 target/release/nosi-news /usr/local/bin/nosi-news
sudo install -Dm644 assets/wayland-sessions/nosinews.desktop /usr/share/wayland-sessions/nosinews.desktop
```

После перелогина выберите «N-OSI NeWS» в списке сессий экрана входа. Композитор
возьмёт DRM/KMS на своём VT, поднимет Wayland-сокет в `XDG_RUNTIME_DIR` и
Xwayland (DISPLAY=:0) — X11-приложения (xterm из лаунчера) работают. Внутри:
`Super+1..9` — лаунчер, `Super+M` — максимизация, `Super+Ctrl+стрелки` — размер
окна (край окна тянется мышью), `Super+L` — блокировка (PIN из `NOSI_NEWS_PIN`),
`Super+Esc` — выход из сессии в гритер. Вид (`--state`) переживает рестарт.
cargo run -p nosi-news -- --duo                          # два экрана, камера на каждый
cargo run -p nosi-news -- --a11y-dump                    # дерево доступности в JSON
cargo run -p nosi-news --features a11y -- --a11y-serve    # дерево на шине D-Bus (AT-SPI)
cargo run -p nosi-news --features egl -- --gpu-probe     # EGL: текстура плоскости, round-trip
cargo run -p nosi-news -- --lock-demo                    # экран блокировки
cargo run -p nosi-news -- --planes-demo                  # модель плоскостей (GPU-путь)
cargo run -p nosi-news -- --hdr-demo                     # PQ/HLG, тонмаппинг, политика VRR
cargo run -p nosi-news -- --view-demo                    # удалённый экран по UDP
cargo run -p nosi-news -- --session                      # Wayland + Xwayland (Linux)
cargo run -p nosi-news --features window -- --window     # живое окно на любой ОС
cargo run -p nosi-news -- --capture-demo "Chromium"  # мост к окну Windows
cargo run -p nosi-news -- --seat                         # DRM/KMS на TTY (docs/LINUX-SEAT.md)
```

| Режим | Что делает |
|---|---|
| `--hero`, `--duo`, `--shell-demo`, `--view-demo` | собрать кадр или демо и сохранить PNG |
| `--window` | живой десктоп в окне (minifb): панорама, зум, перетаскивание |
| `--session` | Wayland-эндпоинт + Xwayland + сцена одной командой |
| `--serve-scene`, `--view` | раздать и принять мир по UDP |
| `--seat` | реальный DRM/KMS-выход (Linux, нужен TTY) |
| `--input-demo` | показать цепочку ввода: действие WM → сообщение протокола → TCP → состояние портала |
| `--pointer-gain N` | усиление указателя для `--seat`/`--window`: 1.0 — как отдаёт evdev, 2.0 — вдвое быстрее (на 4K почти обязательно) |

---

## Замеры

Горячий путь (отсечение → LOD → растеризация), 1920×1080, release-сборка,
одно ядро, кадр целиком готов за `p50`:

```
./target/release/nosi-news --probe
probe полный LOD: видно 72/1000,   p50 2.76 мс, p95 3.28 мс, max 10.36 мс, ≈363 fps
probe обзор:      видно 1000/1000, p50 1.25 мс, p95 1.37 мс, max  1.42 мс, ≈800 fps
probe LOD Badge:  видно 1000/1000, p50 0.91 мс, p95 0.96 мс, max  0.97 мс, ≈1099 fps
```

Машина замера: AMD Ryzen 7 7840HS, ядро 7.0.0, rustc 1.99.0.
Цифры сняты моим прогоном; на вашей машине они будут другими — команда та же.
Полный LOD — самый дорогой случай: видимых узлов мало, но каждый рисуется
плитой с засечками и текстом; обзор дешевле, потому что LOD уходит в значок.

## Ввод до приложения

Протокол `nosi-news-proto` — это не только `encode`/`decode`: у него есть транспорт
(кадры `u32`-длина + тело поверх TCP, жёсткий предел кадра) и потребитель —
`client::PortalState`, состояние окна приложения. Цепочка проверяется одной командой
без дисплея:

```
$ ./target/release/nosi-news --input-demo
портал: Hello { name: "TERM" }
=== ЧТО ДОШЛО ДО ПОРТАЛА ===
сообщений применено: 5
фокус:              Some(11)
курсор:             (2500, 900) (кнопка false)
прокрутка, строк:   -6
клавиш принято:     1 (последняя 30)
закрытие:           Some(11)
ответы портала:     [Ack { seq: 0 }]
```

Колесо маршрутизируется по смыслу: над окном и без `Ctrl` — прокрутка приложению,
с `Ctrl` или над пустым местом — масштаб мира (`Wm::wheel_routed`). Если приложение
не подключено, листать некому, поэтому колесо остаётся зумом — поведение не хуже
прежнего, а не «колесо в пустоту».

## Архитектура

```
nosi-news-core      мир i64 · камера · LOD · отсечение · WM · клавиатура · выходы
nosi-news-render    RGBA-рендер · TTF-шрифты · Portal-пиксели · миникарта · CRT
nosi-news-proto     протокол приложений (окна, ввод, владение) · поток сцены (feed)
nosi-shell          конфиг RON · панель · виджеты · уведомления · звук
nosi-news-display   SeatBackend: DRM/KMS+evdev · minifb · NullSeat
nosi-news-wayland   Wayland-эндпоинт: compositor / shm / xdg_shell / seat / data_device
nosi-news-capture   захват чужих окон: GDI PrintWindow (Windows)
nosi-news           бинарь: кадры, сессия, окно, мост, сервер и зритель сцены
```

Ядро не зависит от ОС: ОС-специфичны только `SeatBackend` и протокол приложений.
Разбор решений и конфликтов — [`docs/X11-WAYLAND-REPLACEMENT.md`](docs/X11-WAYLAND-REPLACEMENT.md),
переносимость — [`docs/PORTABILITY.md`](docs/PORTABILITY.md).

## Шелл

```ron
bar: ( height: 40,
       left:   [ Icon, Brand, Sep, Section ],
       center: [ Layout ],
       right:  [ Notifications, Sep, Peers, Medium, Loss, Temp, Battery, Clock("%H:%M") ] ),
dock: Some(( height: 44, items: [ "ТЕРМИНАЛ", "СХЕМЫ", "ТЕЛЕМЕТРИЯ" ] )),
```

Полный справочник: [`docs/SHELL.md`](docs/SHELL.md).

## Документы

| Файл | О чём |
|---|---|
| [`docs/SHELL.md`](docs/SHELL.md) | конфиг, виджеты, уведомления, удалённые экраны |
| [`docs/X11-WAYLAND-REPLACEMENT.md`](docs/X11-WAYLAND-REPLACEMENT.md) | матрица паритета с X11/Wayland |
| [`docs/PORTABILITY.md`](docs/PORTABILITY.md) | что переносимо, что Linux-only |
| [`docs/LINUX-SEAT.md`](docs/LINUX-SEAT.md) | запуск DRM/KMS-сессии на TTY |

## Типографика и цвет

**Stalinist One** (заголовки, тяжёлый конструктивизм) + **PT Mono** (телеметрия, машинка).
Обе OFL, с кириллицей, вшиты в бинарь. Образец: [`docs/fonts.png`](docs/fonts.png).

Палитра — по Сандзо Ваде (`配色事典`, 1933): чёрный `#111314`, слоновая кость `#ebd3a2`
(12.8:1), тёплый серый `#a1a39a` (7.3:1), одна сиена `#bb7125` (4.9:1), мята и ржавчина
для статусов. Правило — 60/30/10 и не больше трёх хроматических цветов на экран.

## Статус

| Готово | Дальше |
|---|---|
| сцена, камера, WM, LOD, мультимонитор | DRM-запуск на живом TTY |
| Wayland-эндпоинт, Xwayland, буфер, DnD | GPU-плоскости (видео/3D) |
| клавиатура, keymap клиентам, move/resize | IME и доступность |
| Windows-мост (захват) | проброс ввода в захваченное окно |
| шелл из конфига, уведомления, звук | звук на Linux, лаунчер |
| удалённый экран по N-OSI + ввод (`--click`) | по-оконные права, полный ввод (мышь/клавиатура) |
| паритет с X11: **17 / 28** (5 частично, 6 нет) | DRM на TTY, GPU, IME, доступность |

## Лицензия

MITPA-1.3 (source-available, не OSI open source) — см. [`LICENSE`](LICENSE).
Бесплатно для физических лиц, некоммерческих академических организаций, ИИ-сервисов
(для работы их сервисов) и агентов этих пользователей; коммерческие организации и
Anthropic, PBC — нет.

Шрифты — SIL OFL 1.1 (`crates/nosi-news-render/assets/OFL.txt`), протокол Wayland — MIT.
