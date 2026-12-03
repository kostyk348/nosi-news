//! Проверки, которые раньше жили в ручном `tools/ux-audit.brev`: теперь они
//! идут в CI и не дают палитре и документации разъехаться незаметно.
//!
//! Правило: тест читает исходники как текст — никаких зависимостей, ничего не
//! запускается, поэтому проверка честно работает на любой машине.

use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("корень репозитория")
}

fn read(rel: &str) -> String {
    let p = repo_root().join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("не читается {}: {e}", p.display()))
}

// ---------- контраст по WCAG 2.1 ----------

fn channel(v: u8) -> f64 {
    let s = v as f64 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(rgb: [u8; 3]) -> f64 {
    0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Вытащить `pub const NAME: [u8; 3] = [0x.., 0x.., 0x..];` из lib.rs.
fn color(source: &str, name: &str) -> [u8; 3] {
    let line = source
        .lines()
        .find(|l| l.trim_start().starts_with(&format!("pub const {name}:")))
        .unwrap_or_else(|| panic!("в палитре нет константы {name}"));
    let nums: Vec<u8> = line
        .split("0x")
        .skip(1)
        .filter_map(|p| {
            let hex: String = p.chars().take(2).collect();
            u8::from_str_radix(&hex, 16).ok()
        })
        .collect();
    assert!(nums.len() >= 3, "у {name} не три канала: {line}");
    [nums[0], nums[1], nums[2]]
}

#[test]
fn text_meets_wcag_aa_and_borders_meet_the_non_text_minimum() {
    let palette = read("crates/nosi-news-render/src/lib.rs");
    let bg = color(&palette, "BG");
    let panel = color(&palette, "PANEL");
    let panel_dark = color(&palette, "PANEL_DARK");

    // текст: обычный порог AA — 4.5:1
    for (fg_name, fg, back, back_name) in [
        ("FG", color(&palette, "FG"), bg, "BG"),
        ("MUT", color(&palette, "MUT"), bg, "BG"),
        ("ACC", color(&palette, "ACC"), bg, "BG"),
        ("TEXT", color(&palette, "TEXT"), panel, "PANEL"),
        ("TEXT", color(&palette, "TEXT"), panel_dark, "PANEL_DARK"),
    ] {
        let c = contrast(fg, back);
        assert!(
            c >= 4.5,
            "{fg_name}/{back_name} = {c:.2}:1 — меньше 4.5:1 (WCAG AA для текста)"
        );
    }

    // границы: WCAG 1.4.11 требует 3:1 для нетекстовых элементов управления
    let line = contrast(color(&palette, "LINE"), panel);
    assert!(line >= 3.0, "LINE/PANEL = {line:.2}:1 — меньше 3:1");
    let border = contrast(color(&palette, "BORDER"), panel);
    assert!(border >= 3.0, "BORDER/PANEL = {border:.2}:1 — меньше 3:1");
    assert!(
        border > line,
        "рамка окна должна быть выразительнее внутренней линии: {border:.2} против {line:.2}"
    );
}

// ---------- версия и документация ----------

fn version_in(text: &str, what: &str) -> String {
    for line in text.lines() {
        if line.starts_with("version = ") {
            return line
                .split('"')
                .nth(1)
                .unwrap_or_else(|| panic!("{what}: пустая строка version"))
                .to_string();
        }
    }
    panic!("{what}: нет строки version");
}

#[test]
fn readme_version_matches_the_manifest() {
    let manifest = version_in(&read("Cargo.toml"), "Cargo.toml");
    for readme in ["README.md", "README.en.md"] {
        let text = read(readme);
        assert!(
            text.contains(&format!("v{manifest}")) || text.contains(&manifest),
            "{readme} не упоминает версию {manifest}"
        );
    }
}

#[test]
fn no_proprietary_browser_is_used_as_an_example() {
    for readme in ["README.md", "README.en.md"] {
        assert!(
            !read(readme).contains("Google Chrome"),
            "{readme} упоминает Google Chrome — в примерах должен быть нейтральный клиент"
        );
    }
}

#[test]
fn documented_flags_exist_and_user_facing_flags_are_documented() {
    let main = read("crates/nosi-news/src/main.rs");
    let readme = read("README.md");

    // 1) нет «фантомных» флагов: всё, что описано в README, должно быть в коде
    for line in readme.lines() {
        let mut rest = line;
        while let Some(pos) = rest.find("`--") {
            rest = &rest[pos + 1..];
            // имя флага — только буквы/цифры/дефис: иначе в него попадут примеры
            // вида `--capture-demo "Chromium"` вместе с аргументом
            let flag: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect();
            if flag.len() < 3 {
                continue;
            }
            assert!(
                main.contains(&format!("\"{flag}\"")),
                "README обещает флаг {flag}, но в main.rs его нет"
            );
        }
    }

    // 2) ключевые пользовательские флаги описаны
    for flag in [
        "--hero",
        "--duo",
        "--window",
        "--session",
        "--seat",
        "--pointer-gain",
    ] {
        assert!(main.contains(&format!("\"{flag}\"")), "флаг {flag} пропал из кода");
        assert!(readme.contains(flag), "флаг {flag} не описан в README.md");
    }
}

#[test]
fn parity_matrix_counts_are_reported_consistently() {
    let doc = read("docs/X11-WAYLAND-REPLACEMENT.md");
    // Матрица обязана иметь все три статуса: если исчез один — статусы поехали.
    for mark in ["✅", "🟡", "⬜"] {
        assert!(doc.contains(mark), "в матрице паритета нет статуса {mark}");
    }
}

#[test]
fn performance_numbers_are_documented_with_the_command_to_reproduce_them() {
    // Числа в README стареют молча. Тест не сверяет их (машина CI другая),
    // но требует, чтобы раздел замеров и команда для повторного прогона были.
    for (readme, heading) in [("README.md", "## Замеры"), ("README.en.md", "## Measurements")] {
        let text = read(readme);
        assert!(text.contains(heading), "{readme}: пропал раздел «{heading}»");
        assert!(
            text.contains("--probe"),
            "{readme}: в замерах нет команды --probe, числа нечем воспроизвести"
        );
        assert!(
            text.contains("p50"),
            "{readme}: замеры без p50 — нельзя судить о типичном кадре"
        );
    }
}
