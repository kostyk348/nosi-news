//! Образец шрифтовых наборов: один кадр, четыре варианта типографики в контексте
//! интерфейса (заголовок, телеметрия, маркировка зоны). Нужен, чтобы выбрать
//! гарнитуру глазами, а не по названию.

use crate::typeface::{self, FontSet, TextStyle, Weight, SETS};
use crate::Frame;

const BG: [u8; 3] = [7, 9, 11];
const PANEL: [u8; 3] = [11, 14, 18];
const LINE: [u8; 3] = [28, 36, 44];
const TEXT: [u8; 3] = [207, 214, 221];
const MUTED: [u8; 3] = [108, 122, 136];
const RUST: [u8; 3] = [232, 83, 47];
const AMBER: [u8; 3] = [255, 180, 84];
const MINT: [u8; 3] = [111, 211, 166];

fn block(f: &mut Frame, set: usize, y0: i32, fs: &FontSet) {
    // панель
    f.rect(24, y0, f.w as i32 - 48, 168, PANEL);
    f.rect(24, y0, f.w as i32 - 48, 1, LINE);
    f.rect(24, y0 + 167, f.w as i32 - 48, 1, LINE);
    // угловые засечки
    let marks: [(i32, i32, i32, i32); 4] = [
        (24, y0, 1, 1),
        (f.w as i32 - 25, y0, -1, 1),
        (24, y0 + 167, 1, -1),
        (f.w as i32 - 25, y0 + 167, -1, -1),
    ];
    for (x, y, dx, dy) in marks {
        f.rect(x, y, 12 * dx.abs(), 1, AMBER);
        f.rect(x, y, 1, 12 * dy.abs(), AMBER);
    }

    // индекс + название набора
    typeface::draw_in(set, f, 40, y0 + 12, &format!("0{}", set + 1), &TextStyle::mono(11.0, AMBER));
    typeface::draw_in(set, f, 68, y0 + 10, fs.label, &TextStyle::mono(11.0, MUTED).tracking(0.6));

    // заголовок интерфейса
    typeface::draw_in(
        set,
        f,
        40,
        y0 + 34,
        "N-OSI // NEWS DESK",
        &TextStyle::display(30.0, TEXT).tracking(1.0),
    );

    // телеметрия (моно)
    typeface::draw_in(
        set,
        f,
        40,
        y0 + 78,
        "НАСОС 1  РАБОТА     ДАВЛЕНИЕ 4.6 БАР     ТЕМП 61 C",
        &TextStyle::mono(13.0, TEXT),
    );
    typeface::draw_in(
        set,
        f,
        40,
        y0 + 98,
        "NODE 3475F98BD59FCFC   CREDITS 8000000   LOSS 0.0%",
        &TextStyle::mono(13.0, MUTED),
    );

    // маркировка/акценты
    typeface::draw_in(
        set,
        f,
        40,
        y0 + 126,
        "ШКАФ 07 / РЕАКТОРНЫЙ ОТСЕК",
        &TextStyle::display(16.0, MINT).tracking(1.6),
    );
    let w = typeface::measure_in(
        set,
        "АВАРИЯ",
        &TextStyle::display(16.0, RUST).tracking(1.6),
    );
    typeface::draw_in(
        set,
        f,
        f.w as i32 - 40 - w as i32,
        y0 + 126,
        "АВАРИЯ",
        &TextStyle::display(16.0, RUST).tracking(1.6),
    );

    // тонкая строка-шкала
    f.rect(40, y0 + 150, 220, 2, LINE);
    f.rect(40, y0 + 150, 96, 2, AMBER);
}

/// Отрисовать образец всех наборов. `path` — куда сохранить PNG.
pub fn render_specimen(path: &std::path::Path) -> std::io::Result<()> {
    let mut f = Frame::new(1280, 872);
    f.rect(0, 0, 1280, 872, BG);
    // едва заметная сетка
    for x in (0..1280).step_by(40) {
        f.rect(x, 0, 1, 872, [12, 16, 20]);
    }
    for y in (0..872).step_by(40) {
        f.rect(0, y, 1280, 1, [12, 16, 20]);
    }
    // шапка образца
    crate::typeface::draw(
        &mut f,
        24,
        14,
        "TYPOGRAPHY CANDIDATES",
        &TextStyle::display(20.0, AMBER).tracking(2.0),
    );
    crate::typeface::draw(
        &mut f,
        24,
        40,
        "выбери набор цифрой — остальные удалю; сейчас активен 01",
        &TextStyle::mono(11.0, MUTED),
    );

    let mut y = 64;
    for (i, set) in SETS.iter().enumerate() {
        block(&mut f, i, y, set);
        y += 180;
    }

    // сноска
    crate::typeface::draw(
        &mut f,
        24,
        848,
        "Все гарнитуры OFL, вшиты в бинарь. Выбранный набор станет основным в HUD и сессии.",
        &TextStyle::mono(10.0, MUTED),
    );

    f.save_png(path)
}

/// Хелпер: доступ к весу для подсветки выбранного набора.
pub fn highlight(selected: usize) -> TextStyle {
    if selected == typeface::ACTIVE {
        TextStyle::mono(11.0, MINT).weight(Weight::Bold)
    } else {
        TextStyle::mono(11.0, MUTED)
    }
}
