# N-OSI NeWS v0.5.1 — AT-SPI на шине и EGL-путь

## Новое

- **Доступность:** крейт `nosi-news-a11y` публикует `org.a11y.atspi.Accessible`
  на сессионной шине D-Bus: корень `desktop frame`, `GetChildren`, `GetChildCount`,
  `GetName`, `GetRoleName`, свойства `Name`/`Focused`. Запуск — `--a11y-serve`
  (feature `a11y`).
- **GPU:** крейт `nosi-news-gpu` — EGL-контекст (pbuffer), загрузка плоскости
  текстурой и чтение обратно; `--gpu-probe` (feature `egl`) печатает строку
  рендерера и результат round-trip.
- **Замок и плоскости** (из 0.4.0) — без изменений, в сборке.

## Проверено

- CI: `atspi-e2e` — клиент реально зовёт методы на шине под `dbus-run-session`;
  `egl-plane` — `EGL renderer: llvmpipe (LLVM 22.1.2)`, текстура возвращается побитово.
- 82 теста, джобов CI — 6 (test ubuntu/windows, xwayland, session, atspi, egl).
- Паритет с X11: **20 ✅ / 6 🟡 / 2 ⬜ из 28** (детали — `docs/A11Y-AND-GPU.md`).

## Чего в этом релизе нет

- Регистрации в `at-spi2-registryd` и событий фокуса — дерево пассивное.
- DRM-скан-аута плоскостей, видео-деки VA-API.

## Сборка

Релизные бинари собираются с фичами `window,a11y,egl`: `--a11y-serve` и
`--gpu-probe` есть в архиве; без видеодрайвера `--gpu-probe` честно скажет,
что EGL недоступен.

## Артефакты

`nosi-news-v0.5.1-linux-x86_64.tar.gz`, `nosi-news-v0.5.1-win64.zip`, `SHA256SUMS.txt`.
