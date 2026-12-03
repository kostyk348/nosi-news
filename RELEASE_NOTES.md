# N-OSI NeWS v0.3.0 — первый скачиваемый бинарь

## Что внутри

- **`nosi-news --window`** — живой десктоп в окне: панорама, зум, перетаскивание, шелл из конфига.
- **Удалённый экран:** `--serve-scene` / `--push-scene` (через N-OSI-капсулы) / `--view`, ввод `--click`.
- **X11 и Wayland:** `--session` поднимает Wayland-эндпоинт и Xwayland (Linux).
- **Снимки и витрины:** `--hero`, `--shell-demo`, `--duo`, `--view-demo`, `--capture-demo "<окно Windows>"`.
- **`--version`** — теперь бинарь сообщает свою версию.

## Артефакты

- `nosi-news-v0.3.0-linux-x86_64.tar.gz` — `nosi-news`, `SHA256SUMS.txt`, `README.md`, `docs/`
- `nosi-news-v0.3.0-win64.zip` — `nosi-news.exe`, `SHA256SUMS.txt`, `README.md`

## Быстрый старт

```bash
nosi-news --version
nosi-news --window                      # живой десктоп
nosi-news --hero                        # витринный кадр → docs/hero.png
nosi-news --serve-scene 0.0.0.0:7100    # раздать мир
nosi-news --view 192.168.1.5:7100       # смотреть чужой мир
```

Через N-OSI: `nosi-tund --scene 127.0.0.1:7201` на обоих узлах,
`nosi-news --push-scene 127.0.0.1:7201` у хоста, `nosi-news --view 127.0.0.1:7202` у зрителя.

## Проверено

- CI: `test (ubuntu)`, `test (windows)`, `xwayland-e2e`, `session-e2e` — `success`.
- 65 тестов в 9 крейтах.
- Локально: сцена по капсулам — 11 объектов, 240 дельт за 6 с; ввод `--click 400,300` доехал и вернулся.
