# NeWS desktop для N-OSI

<div align="center">

**Клиент поверхности L5, бесконечный холст и каркас оконного менеджера для стека [N-OSI](https://github.com/kostyk348/n-osi)**

Сцена N-OSI → пиксели · камера/зум/LOD локально · сеть — только капсулы L3/L4

![canvas](docs/screenshot-canvas.png)
![overview](docs/screenshot-overview.png)
![live window](docs/screenshot-window.png)
![portal](docs/screenshot-portal.png)
![xeyes on our compositor](docs/xwayland-xeyes.png)
![session](docs/session-frame.png)

</div>

## Сессия одной командой

```bash
cargo run -p nosi-news --features session -- --session
# session: WAYLAND_DISPLAY=/tmp/nosi-news-wayland-0
# session: Xwayland pid 3455
# session: кадров 39, поверхностей 2, порталов 1, цветов 57
```

Поднимает Wayland-эндпоинт, запускает Xwayland и держит сцену: любое X11-приложение
(`DISPLAY=:7 xeyes`) появляется в нашем холсте. На скриншоте выше — кадр этой сессии,
сохранённый нашим рендерером, а не снимок X-сервера.

## Живое X11-приложение на нашем композиторе

Кадр выше — **не скриншот X-сервера**, а буфер, который мы сняли из Portal-узла:
`xeyes` (X11) → Xwayland → наш Wayland-сервер → wl_shm → сцена → PNG.
CI-задача `xwayland-e2e` поднимает Xwayland поверх нашего сокета, запускает `xdpyinfo`
и `xeyes`, и проверяет, что окно доехало до сцены (`surfaces=2 portals=1`).

## Иконка и стиль

Иконка продукта — изометрический стек слоёв (5 уровней N-OSI, окна на верхнем):
`docs/icon.png`, вшита в рендер (`assets/icon-256.rgba`).
Типографика: **Stalinist One** (заголовки) + **PT Mono** (телеметрия), обе OFL и с кириллицей.

## Переносимость

Ядро (сцена, WM, рендер, протокол приложений, репликация) не зависит от ОС — 47 тестов на Windows.
От платформы зависит только `SeatBackend` (экран + ввод): DRM/evdev на Linux, окно minifb на
Windows/macOS, `NullSeat` в CI. Подробности: [`docs/PORTABILITY.md`](docs/PORTABILITY.md).

![seat](docs/screenshot-seat-crossplatform.png)

## Замена X11/Wayland

Что уже закрыто, чего не хватает и в каком порядке это делается — документ
[`docs/X11-WAYLAND-REPLACEMENT.md`](docs/X11-WAYLAND-REPLACEMENT.md): матрица паритета
по 25 возможностям, названные конфликты (пиксельный стриминг ↔ чужие приложения,
детерминизм ↔ GPU), фазы P0–P6 с критериями приёмки.

Замер софт-рендера (один поток, 1920×1080): p50 **1.07 мс** при 72 видимых узлах,
**2.17 мс** при всех 1000 узлах в кадре — 60 Гц с запасом ×15.

## Структура (по ТЗ)

| Крейт | Что внутри |
|---|---|
| `nosi-news-core` | мир i64, камера (pan/zoom_at), хит-тест, frustum culling, семантический LOD |
| `nosi-news-render` | софтверный RGBA-рендер: карточки, HUD, миникарта, PNG (5×7 шрифт) |
| `nosi-news-proto` | клиентский протокол приложений: окна, ввод, владение узлами (fail-closed) |
| `nosi-news-render::portal` | Portal-узлы: пиксельная поверхность (чужое окно/видео) внутри сцены |
| `nosi-news-core::keys` | клавиатура: коды, модификаторы, раскладки EN/RU, реестр биндингов |
| `nosi-news-display` | seat: DRM/KMS, evdev, VT (Linux), заглушка на прочих ОС |
| `nosi-news-wayland` | Wayland-эндпоинт: `wl_compositor`, `wl_shm`, `xdg_shell`, `wl_output`, `wl_seat`, `wl_data_device_manager` (Linux) |
| `nosi-news` | демо-бинарь: сцена → кадр (`--out`, `--zoom`, `--pan`, `--wm-demo`, `--probe`) |
| `nosi-l5-surface` (vendored) | SoA `SceneGraph` из стека n-osi; здесь координаты расширены до i64 |

## Что это

Отдельный репозиторий для «верхнего уровня» N-OSI (L5 — NeWS Spatial & Reactive Surface).
В самом стеке S уровень — это данные: SoA-граф сцены и дельты; здесь — то, что превращает
граф в рабочее окружение:

- **рендер сцены** `SceneGraph` → RGBA → PNG (чистая функция, O(узлов), без скрытого состояния);
- **экранный шелл**: верхняя панель (узел/статус/индикатор связи), «окна» = узлы сцены;
- **каркас DE/оконного менеджера**: окна, фокус, дельты — в следующих итерациях.

Источник истины для `nosi-l5-surface` — репозиторий [n-osi](https://github.com/kostyk348/n-osi);
здесь он вендорится, чтобы клиент собирался независимо (обновляется синхронно со стеком).

## Запуск

```bash
cargo test                        # 19 тестов: камера, culling, LOD, хит-тест, WM, рендер, шрифт
cargo run -p nosi-news --features window -- --window   # живое окно 60 fps
cargo run --release -p nosi-news -- --probe            # замер: p50/p95 кадра 1920x1080
cargo run -p nosi-news -- --portal-demo                # портал: пиксельное «чужое окно» в сцене
cargo run -p nosi-news -- --out canvas.png                            # полный рендер (zoom 1.0)
cargo run -p nosi-news -- --out overview.png --zoom 0.12 --pan -20 -40  # обзор: LOD-плашки + миникарта
```

Управление в окне: ЛКМ по пустому месту — панорама, ЛКМ по карточке — фокус+перетаскивание
(дельта к сети ≤25 Гц, финал уходит на отпускании), колесо — зум под курсором, `Home` — сброс.

`кадр 640x400 @ zoom 1.00: видно 8 из 11 узлов` — это frustum culling в действии
(далёкие зоны не доходят до растеризации; на обзоре `zoom 0.12` видно 10 из 11).

## Как это связано со стеком

| N-OSI (L5) | Здесь |
|---|---|
| `SceneGraph` (SoA: ids/x/y/binding/texts) | рендерится в окна-карточки |
| `set_text` / `apply_delta` (дельты 1..n байт) | меняют только содержимое окна, без перерисовки сети |
| `Event` (pointer/key/focus) | будущие события ОС-шелла → в песочницу сцены |
| капсулы L3 (Capability+replay) | единственный транспорт данных сцены |

Идеologiя: приложение не «рисует по сети пиксели», а присылает **дельту графа**;
клиент рендерит локально. Это и есть NeWS-модель: минимум трафика, локальная реакция.

## Дорожная карта

- [x] **M1**: рендер сцены в PNG (headless, CI-friendly), 5×7 шрифт, дельта текста
- [x] **M2 (ядро)**: бесконечный холст (i64), камера pan/zoom-under-cursor, frustum culling,
      semantic LOD (Full/Compact/Badge), хит-тест с учётом зума, миникарта, HUD;
      тесты: roundtrip трансформаций на zoom 0.05…8, culling 1000 узлов
- [x] **M2 (окно)**: `minifb` backend за feature `window` — 60 fps, панорама мышью,
      зум колесом под курсором, `Home` — сброс камеры (окно на скриншоте выше — живой кадр)
- [x] **M3**: WM-ядро — фокус, z-order с поднятием по клику, drag окна; троттлинг
      координатных дельт 25 Гц + обязательная финальная дельта на отпускании;
      фон — панорама, колесо — `zoom_at`. Всё покрыто headless-тестами с явными часами
- [x] **протокол приложений** (`nosi-news-proto`): окна, владение, ввод, fail-closed
- [x] **клавиатура**: коды, модификаторы, EN/RU, биндинги, XKB-keymap клиентам
- [x] **Wayland-эндпоинт**: compositor, shm, xdg_shell, output, seat, data_device (буфер + DnD)
- [x] **Xwayland**: X11-приложения запускаются и живут в сцене (e2e + кадр `xeyes`)
- [x] **сессия**: `--session` — Wayland + Xwayland + сцена одной командой
- [ ] **оконный менеджер**: титлбары, ресайз рамками, раскладка окон
- [ ] **связка с демоном**: сцена приходит капсулами `SCHEMA_SCENE` из `nosi-tund`,
      события уходят капсулами обратно (L3-права на каждый поток)
- [ ] **DE-оболочка**: панель задач, лаунчер, уведомления — всё на сцене, без syscalls у кода сцены

## Лицензия

AGPL-3.0-or-later (как и стек N-OSI).
