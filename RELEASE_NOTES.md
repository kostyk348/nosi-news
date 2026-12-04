# N-OSI NeWS v0.7.0 — юзабельность: демо, диагностика, лаунчер

## Новое

- **`--help` / `--version`**: полный список режимов с примерами; неизвестный
  аргумент больше не молчит, а печатает справку (раньше было «неизвестный аргумент --help»).
- **`--doctor`**: проверяет EGL, сессионную шину D-Bus, `/dev/dri`, `WAYLAND_DISPLAY`,
  наличие `Xwayland`, шрифты — и говорит, какие режимы заработают именно здесь.
- **`--demo`**: шесть кадров одним запуском в `demo/` (стол, панель, два экрана,
  блокировка, плоскости, HDR/VRR) — «скачал и увидел», без сборки из исходников.
- **Лаунчер в архиве**: `run.cmd` (Windows) и `run.sh` (Linux) с меню +
  `QUICKSTART.txt` с требованиями по каждому режиму.

## Проверено

- Скачанный `nosi-news-v0.7.0-win64.zip`: `--version`, `--doctor`, `--demo`,
  `--help` — все отвечают, кадры появляются в `demo/`.
- 97 тестов, CI (test ubuntu/windows, xwayland, session, atspi, egl) — success.

## Артефакты

`nosi-news-v0.7.0-win64.zip` (exe, run.cmd, QUICKSTART.txt, README),
`nosi-news-v0.7.0-linux-x86_64.tar.gz` (+ run.sh, docs/), `SHA256SUMS.txt`.
