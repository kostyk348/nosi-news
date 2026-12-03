# Доступность и GPU: что именно работает

## Доступность (`nosi-news-a11y`)

Сцена NeWS семантическая, поэтому дерево строится без пиксельного анализа:
`core::a11y::tree` даёт роль, имя, границы и фокус.

| Что | Как |
|---|---|
| Дерево | `--a11y-dump` → JSON (`{"nodes":[...]}`) |
| Шина | `--a11y-serve` (feature `a11y`) публикует `org.a11y.atspi.Accessible` на сессионной шине |
| Корень | `/org/a11y/atspi/accessible/root`, `GetRoleName` → `desktop frame`, `GetChildCount` → N |
| Узел | `/org/a11y/atspi/accessible/<id>`, `GetName`, `GetRoleName` (`window` → `frame`) |
| Проверка | CI-джоб `atspi-e2e`: `dbus-run-session -- cargo test -p nosi-news-a11y` — клиент реально зовёт методы |

**Чего нет:** регистрации в `at-spi2-registryd` (`RegisterApplication`), событий
`StateChanged`/`Focus`, текста внутри окна приложения. Это следующий шаг и он
требует живого registryd, а не только шины.

## GPU (`nosi-news-gpu`)

Контракт один — `Plane` (буфер, прямоугольник, альфа, z) из `nosi-news-render`.

| Что | Как |
|---|---|
| Контекст | EGL pbuffer, `khronos-egl` (динамическая загрузка libEGL) |
| Плоскость | `glTexImage2D` RGBA → FBO → `glReadPixels` |
| Проверка | `cargo test -p nosi-news-gpu --features egl`: байты возвращаются побитово |
| Бинарь | `--gpu-probe` печатает строку рендерера и результат round-trip |
| CI | джоб `egl-plane`: Mesa llvmpipe под Xvfb → `EGL renderer: llvmpipe` |

**Чего нет:** DRM-скан-аут (плоскость в CRTC), видео-дека (VA-API), выбор форматов
и многоплоскостной композитинг на GPU. Сейчас GPU — ускоритель буфера, а не экрана.
