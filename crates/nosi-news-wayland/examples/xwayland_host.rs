//! Хост Wayland-эндпоинта для смоук-теста с Xwayland.
//!
//! ```text
//! cargo build -p nosi-news-wayland --example xwayland_host
//! ./target/debug/examples/xwayland_host /tmp/nosi-wl.sock 25
//! WAYLAND_DISPLAY=/tmp/nosi-wl.sock Xwayland :99 -ac &
//! DISPLAY=:99 xeyes
//! ```
//!
//! Печатает `surfaces`/`portals`, чтобы скрипт мог проверить, что окно
//! X-приложения доехало до нашей сцены.

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("Xwayland-хост доступен только на Linux");
    std::process::exit(2);
}

#[cfg(target_os = "linux")]
fn main() {
    use std::time::{Duration, Instant};
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "/tmp/nosi-wayland.sock".to_string());
    let secs: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(20);

    let _ = std::fs::remove_file(&path);
    let mut host = nosi_news_wayland::Host::listen(std::path::Path::new(&path)).expect("listen");
    println!("listening {path}");

    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut last = (usize::MAX, usize::MAX);
    let mut last_save = Instant::now();
    while Instant::now() < deadline {
        host.accept_pending();
        let _ = host.dispatch();
        let now = (host.state.surface_count(), host.state.portals.len());
        if now != last {
            println!("surfaces={} portals={}", now.0, now.1);
            last = now;
            // первый кадр чужого окна — сохраняем как доказательство
            if now.1 > 0 {
                if let Some(node) = host.state.portals.node_ids().first().copied() {
                    if let Some(surf) = host.state.portals.get(node) {
                        let path = std::path::Path::new("portal-window.png");
                        if nosi_news_render::save_rgba_png(path, surf.w, surf.h, &surf.rgba).is_ok() {
                            println!("saved {}x{} -> {}", surf.w, surf.h, path.display());
                        }
                    }
                }
            }
        }
        if !host.state.portals.is_empty() && last_save.elapsed() >= Duration::from_millis(500) {
            last_save = Instant::now();
            if let Some(node) = host.state.portals.node_ids().first().copied() {
                if let Some(surf) = host.state.portals.get(node) {
                    let _ = nosi_news_render::save_rgba_png(
                        std::path::Path::new("portal-window.png"),
                        surf.w,
                        surf.h,
                        &surf.rgba,
                    );
                }
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    println!(
        "FINAL surfaces={} portals={}",
        host.state.surface_count(),
        host.state.portals.len()
    );
}
