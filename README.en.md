<div align="center">

<img src="docs/icon.png" width="120" alt="N-OSI NeWS"/>

# N-OSI // NEWS

**A network-native desktop server and compositor instead of X11/Wayland.**<br/>
One infinite `i64` world · windows as 22-byte deltas · foreign apps inside · shell from a config file.

[![CI](https://github.com/kostyk348/nosi-news/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/kostyk348/nosi-news/actions/workflows/ci.yml)
[![License: MITPA-1.3](https://img.shields.io/badge/license-MITPA--1.3-red.svg)](LICENSE)
[![rust](https://img.shields.io/badge/rust-2021-CE422B.svg)](https://www.rust-lang.org/)
[![platform](https://img.shields.io/badge/platform-Linux%20%7C%20Windows-2f81f7.svg)](#compatibility)
[![wayland](https://img.shields.io/badge/Wayland-compositor-ffb454.svg)](#compatibility)
[![x11](https://img.shields.io/badge/X11-Xwayland-A42121.svg)](#compatibility)
[![tests](https://img.shields.io/badge/tests-148%20passing-3fa66a.svg)](#quick-start)

[Site](https://kostyk348.github.io/nosi-news/) · [Русский](README.md) · [English](README.en.md)

Current version — **v0.7.1** · [all releases](https://github.com/kostyk348/nosi-news/releases).

</div>

![hero](docs/hero.png)

---

## What it is

- **A desktop, not a picture.** An app publishes scene nodes — a window, a card, a panel — and the
  compositor decides how to draw them: text, LOD, zoom, culling.
- **Network instead of sockets.** The world replicates as deltas: moving a window is `22 bytes`.
  Access to a window is a signed `Capability`, deny by default.
- **Foreign apps live inside.** X11 runs through Xwayland (CI paints a real `xeyes` with our own
  renderer), Wayland clients speak the protocol, Windows windows are captured by GDI into a Portal node.

> A screen is a camera into the shared world, so a monitor may sit on someone else's machine:
> `--serve-scene` on one node, `--view` on another.

---

## Screens

| Shell: bar from config, notifications, dock | Remote screen: world received over UDP |
|---|---|
| ![shell](docs/shell.png) | ![view](docs/view-remote.png) |

| An X11 app inside our canvas | A Windows window as a Portal node |
|---|---|
| ![session](docs/session-frame.png) | ![capture](docs/capture-bridge.png) |

---

## Features

### Desktop

| | |
|---|---|
| World | `i64`, infinite canvas, `pan` / zoom-under-cursor camera |
| LOD | Full → Compact → Badge, scale only — frames stay stable |
| Windows | focus, z-order, dragging, ticked plates, width follows the text |
| Minimap | world map in the corner: a click moves the camera to that point, dragging scrubs the world (`MinimapGeometry::from_map` is the inverse of the drawing scale) |
| Dragging | shadow outside the window, snap grid while dragging; on release the window snaps to the 8 px grid (`Wm::snap_grid`) |
| Multi-monitor | outputs as world rectangles, a camera per screen, `Output::remote` |
| Determinism | reproducible frames, byte-level render checks in tests |

### Input

| | |
|---|---|
| Keyboard | physical codes, modifiers, CapsLock, **EN/RU** layouts, auto-repeat; the same command path drives `--window` and `--seat` |
| Bindings | `Super+Esc` — quit, `Alt+Tab` / `Shift+Alt+Tab` — cycle every window, `Ctrl+Shift+Q` and `Alt+F4` — close the focused window, `Super+↑` — fit the whole world, `Super+↓` — default camera, `Super+←/→` — cycle, `Super+Shift+arrows` — nudge the focused window by one grid step without a mouse, `Ctrl+=`/`Ctrl+-` — zoom, Alt+Space` — layout, `Super+1..9` — launcher items from `shell.ron`, `Super+L` — screen lock (PIN via `NOSI_NEWS_PIN`), `Super+M` — maximize window, `Super+Ctrl+arrows` — window resize (drag the edge) |
| For clients | `wl_seat`: XKB keymap (xkbcommon), `repeat_info`, `evdev+8`, `wl_pointer` |
| Clipboard | `wl_data_device_manager`: selection and DnD, e2e A→B |

### Compatibility

| | |
|---|---|
| Wayland | `wl_compositor`, `wl_shm`, `xdg_shell`, `wl_output`, `wl_seat`, `wl_data_device_manager` |
| X11 | Xwayland on top of our socket: `xdpyinfo` and an `xeyes` window in CI |
| Windows | GDI `PrintWindow` → Portal node (`--capture-demo "Chromium"`) |
| Limitation | input is not forwarded into a captured window (needs OS hooks) |

### Network and shell

| | |
|---|---|
| Scene feed | `HELLO` → `SNAPSHOT` → deltas; 24–26 deltas/s ≈ 0.6 KB/s for a moving window |
| Remote screen | `--serve-scene 0.0.0.0:7100` / `--view <ip>:7100`, `state_hash` matches |
| Shell | bar, widgets, dock, palette, fonts, notifications, sound — all in `shell.ron` |
| Linting | `--shell-check` catches typos and warns about a strange config |

---

## Download

Prebuilt binaries live in [releases](https://github.com/kostyk348/nosi-news/releases/latest):

| Platform | File |
|---|---|
| Windows | `nosi-news-v0.6.1-win64.zip` (`nosi-news.exe`) |
| Linux | `nosi-news-v0.6.1-linux-x86_64.tar.gz` |

Check after download: `nosi-news --version` → `nosi-news 0.6.1 (N-OSI NeWS)`.

## Quick start

```bash
cargo test                                               # 65 tests, headless
cargo run -p nosi-news -- --hero                         # show frame → docs/hero.png
cargo run -p nosi-news -- --shell-demo                   # bar + notifications
cargo run -p nosi-news -- --shell-check                  # validate shell.ron
cargo run -p nosi-news -- --duo                          # two screens, a camera each
cargo run -p nosi-news -- --view-demo                    # remote screen over UDP
cargo run -p nosi-news -- --session                      # Wayland + Xwayland (Linux)
cargo run -p nosi-news --features window -- --window     # live desktop on any OS
cargo run -p nosi-news -- --capture-demo "Chromium"  # bridge to a Windows window
cargo run -p nosi-news -- --seat                         # DRM/KMS session (docs/LINUX-SEAT.md)
```

| Mode | What it does |
|---|---|
| `--hero`, `--duo`, `--shell-demo`, `--view-demo` | build a frame or demo and save a PNG |
| `--window` | live desktop in a window (minifb): pan, zoom, drag |
| `--session` | Full login session: DRM output + Wayland socket + Xwayland; selectable in GDM/LightDM/SDDM via `assets/wayland-sessions/nosinews.desktop` (see RU README «Сессия при входе») |
| `--serve-scene`, `--view` | serve and receive the world over UDP |
| `--seat` | real DRM/KMS output (Linux, needs a TTY) |
| `--input-demo` | show the input chain: a WM action → protocol message → TCP → portal state |
| `--pointer-gain N` | pointer gain for `--seat`/`--window`: 1.0 = raw evdev deltas, 2.0 = twice as fast (on 4K it is close to mandatory) |

---

## Measurements

Hot path (culling → LOD → rasterisation), 1920×1080, release build, single core,
whole frame ready at `p50`:

```
./target/release/nosi-news --probe
probe full LOD:   72/1000 visible,   p50 2.76 ms, p95 3.28 ms, max 10.36 ms, ≈363 fps
probe overview:   1000/1000 visible, p50 1.25 ms, p95 1.37 ms, max  1.42 ms, ≈800 fps
probe LOD Badge:  1000/1000 visible, p50 0.91 ms, p95 0.96 ms, max  0.97 ms, ≈1099 fps
```

Measured on: AMD Ryzen 7 7840HS, kernel 7.0.0, rustc 1.99.0.
These numbers are from my run; yours will differ — the command is the same.

## Input reaching the app

`nosi-news-proto` is not just `encode`/`decode`: it has a transport (frames of
`u32` length + body over TCP, with a hard frame cap) and a consumer —
`client::PortalState`, the window state of an application. The chain is checked by one
command, no display needed:

```
$ ./target/release/nosi-news --input-demo
portal: Hello { name: "TERM" }
=== WHAT REACHED THE PORTAL ===
messages applied:   5
focus:              Some(11)
cursor:             (2500, 900) (button false)
scroll, lines:      -6
keys accepted:      1 (last 30)
close:              Some(11)
portal replies:     [Ack { seq: 0 }]
```

The wheel is routed by intent: over a window without `Ctrl` it scrolls the app; with
`Ctrl` or over empty space it zooms the world (`Wm::wheel_routed`). With no app attached
there is nobody to scroll, so the wheel stays a zoom — not "a wheel into the void".

## Architecture

```
nosi-news-core      i64 world · camera · LOD · culling · WM · keyboard · outputs
nosi-news-render    RGBA renderer · TTF fonts · Portal pixels · minimap · CRT
nosi-news-proto     app protocol (windows, input, ownership) · scene feed
nosi-shell          RON config · bar · widgets · notifications · sound
nosi-news-display   SeatBackend: DRM/KMS+evdev · minifb · NullSeat
nosi-news-wayland   Wayland endpoint: compositor / shm / xdg_shell / seat / data_device
nosi-news-capture   foreign window capture: GDI PrintWindow (Windows)
nosi-news           binary: frames, session, window, bridge, scene server/viewer
```

The core is OS-agnostic: only `SeatBackend` and the app protocol are platform specific.
Design notes and trade-offs — [`docs/X11-WAYLAND-REPLACEMENT.md`](docs/X11-WAYLAND-REPLACEMENT.md),
portability — [`docs/PORTABILITY.md`](docs/PORTABILITY.md).

## Shell

```ron
bar: ( height: 40,
       left:   [ Icon, Brand, Sep, Section ],
       center: [ Layout ],
       right:  [ Notifications, Sep, Peers, Medium, Loss, Temp, Battery, Clock("%H:%M") ] ),
dock: Some(( height: 44, items: [ "TERMINAL", "SCHEMES", "TELEMETRY" ] )),
```

Full reference: [`docs/SHELL.md`](docs/SHELL.md) (Russian).

## Documents

| File | About |
|---|---|
| [`docs/SHELL.md`](docs/SHELL.md) | config, widgets, notifications, remote screens |
| [`docs/X11-WAYLAND-REPLACEMENT.md`](docs/X11-WAYLAND-REPLACEMENT.md) | parity matrix with X11/Wayland |
| [`docs/PORTABILITY.md`](docs/PORTABILITY.md) | what is portable, what is Linux-only |
| [`docs/LINUX-SEAT.md`](docs/LINUX-SEAT.md) | running a DRM/KMS session on a TTY |

## Type and colour

**Stalinist One** (headlines, heavy constructivism) + **PT Mono** (telemetry, typewriter).
Both OFL, with Cyrillic, embedded in the binary. Sample: [`docs/fonts.png`](docs/fonts.png).

Palette follows Sanzo Wada's `配色事典` (1933): black `#111314`, ivory `#ebd3a2` (12.8:1),
warm grey `#a1a39a` (7.3:1), a single raw sienna accent `#bb7125` (4.9:1), mint and rust
for status. Rule: 60/30/10 areas and at most three chromatic colours per screen.

## Status

| Done | Next |
|---|---|
| scene, camera, WM, LOD, multi-monitor | DRM session on a real TTY |
| Wayland endpoint, Xwayland, clipboard, DnD | GPU planes (video/3D) |
| keyboard, client keymaps, move/resize | IME and accessibility |
| Windows bridge (capture) | input forwarding into captured windows |
| configurable shell, notifications, sound | sound on Linux, launcher |
| remote screen over N-OSI + input (`--click`) | per-window rights, full mouse/keyboard capture |
| X11 parity: **17 / 28** (5 partial, 6 missing) | DRM on TTY, GPU, IME, accessibility |

## License

MITPA-1.3 (source-available, not OSI open source) — see [`LICENSE`](LICENSE).
Free for natural persons, non-commercial academic institutions, AI service providers
(for their services) and their agents; commercial organizations and Anthropic, PBC
are not permitted.

Fonts are SIL OFL 1.1 (`crates/nosi-news-render/assets/OFL.txt`), the Wayland protocol is MIT.
