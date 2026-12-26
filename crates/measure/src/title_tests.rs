use super::*;
use lettering::Fonts;

const FRAME: [f64; 2] = [1920.0, 1080.0];

fn wording(text: &str, alignment: TextAlignment, placement: TextPlacement) -> Wording<'_> {
    Wording {
        text,
        font: Cow::Owned(TextFont::default()),
        parts: Vec::new(),
        alignment,
        placement,
        digits: Digits::AsDrawn,
    }
}

fn setting(room: TextRoom) -> Setting {
    Setting {
        size: 100.0,
        room,
        letter_spacing: 0.0,
        line_spacing: 1.0,
    }
}

/// Края букв в кадре: левый, верхний, правый, нижний.
fn seen(wording: &Wording<'_>, setting: &Setting) -> [f64; 4] {
    let set = Fonts::shared().typeset(&wording.block(setting, FRAME));
    let [left, top] = wording.placement.origin(wording.alignment, &set, FRAME);
    let bounds = set.bounds().unwrap();
    [
        left + f64::from(bounds.left),
        top + f64::from(bounds.top),
        left + f64::from(bounds.right),
        top + f64::from(bounds.bottom),
    ]
}

/// Заголовок держат за точку строк: выровненный влево растёт вправо от середины кадра, и наоборот.
#[test]
fn a_title_grows_from_the_held_point() {
    let at = |alignment, across| {
        let placement = TextPlacement::Held([across, 0.5]);
        seen(
            &wording("Anna", alignment, placement),
            &setting(TextRoom::default()),
        )
    };
    let [left, _, right, _] = at(TextAlignment::Center, 0.5);
    assert!((left + right - FRAME[0]).abs() < 0.01, "{left} и {right}");
    let [left, ..] = at(TextAlignment::Left, 0.0);
    assert!((left - FRAME[0] / 2.0).abs() < 0.01, "{left}");
    let [_, _, right, _] = at(TextAlignment::Right, 1.0);
    assert!((right - FRAME[0] / 2.0).abs() < 0.01, "{right}");
}

/// Субтитр стоит у нижнего края рамки, сколько бы в нём ни было строк, и за поля не выходит.
#[test]
fn a_subtitle_keeps_its_bottom_and_its_margins() {
    let at = |text, alignment| {
        seen(
            &wording(text, alignment, TextPlacement::Bottom),
            &setting(TextRoom::default()),
        )
    };
    let one = at("Anna", TextAlignment::Left);
    let two = at("Anna\nAnna", TextAlignment::Left);
    assert!((one[3] - two[3]).abs() < 0.01, "{one:?} и {two:?}");
    assert!(two[1] < one[1]);
    assert!(one[0] >= FRAME[0] * SAFE_MARGIN && one[3] <= FRAME[1] * (1.0 - SAFE_MARGIN));
    let right = at("Anna", TextAlignment::Right);
    assert!((right[2] - FRAME[0] * (1.0 - SAFE_MARGIN)).abs() < 0.01);
}

/// Место считают от ширины кадра: в узком строка переносится, а с `Shrink` остаётся одной и становится мельче.
#[test]
fn letters_wrap_or_shrink_to_their_room() {
    let words = "Anna works here";
    let title = wording(words, TextAlignment::Center, TextPlacement::MIDDLE);
    let set = |room| Fonts::shared().typeset(&title.block(&setting(room), FRAME));
    let width = 0.2;
    assert_eq!(set(TextRoom::Free).lines.len(), 1);
    assert!(set(TextRoom::Wrap { width }).lines.len() > 1);
    let shrunk = set(TextRoom::Shrink {
        width,
        least: 0.1,
        lines: 1,
    });
    assert_eq!(shrunk.lines.len(), 1);
    assert!(shrunk.scale() < 1.0);
    assert!(f64::from(shrunk.bounds().unwrap().width()) <= FRAME[0] * width);
}

/// Крупная часть занимает больше места, и считают её от общего кегля.
#[test]
fn a_larger_part_widens_the_line() {
    let plain = wording("Anna Lee", TextAlignment::Center, TextPlacement::MIDDLE);
    let part = WordingPart {
        range: 0..4,
        font: Cow::Owned(TextFont::default()),
        size_ratio: 2.0,
    };
    let dressed = Wording {
        parts: vec![part],
        ..plain.clone()
    };
    let width = |title: &Wording<'_>| {
        let [left, _, right, _] = seen(title, &setting(TextRoom::Free));
        right - left
    };
    // «Anna» — половина строки без пробела: вдвое крупнее она прибавит почти половину.
    let grown = width(&dressed) / width(&plain);
    assert!((1.4..1.6).contains(&grown), "{grown}");
}

/// Пустой титр: курсор стоит там, где появится первая буква.
#[test]
fn an_empty_title_still_has_a_place() {
    let left = wording("", TextAlignment::Left, TextPlacement::Held([0.0, 0.5]));
    let set = Fonts::shared().typeset(&left.block(&setting(TextRoom::default()), FRAME));
    assert!(set.bounds().is_none());
    let [x, _] = left.placement.origin(left.alignment, &set, FRAME);
    assert_eq!(x, FRAME[0] / 2.0);
}
