//! Четвёртый перебор: часть выбрали, а потом человек сам снял выбор. Подсвечен остался только клип, и Delete о нём. Стёртая часть цели не
//! возвращает: это проверяет первая таблица вторым нажатием.
use super::{Bench, Kind, TABLE, kind_of};
use crate::{app::editing_tests::Window, state::last_choice::LastChoice};
use egui::{Key, Modifiers};

/// Как человек снимает выбор. `None` — снять его, оставив клип подсвеченным, нельзя.
fn road(kind: Kind) -> Option<fn(&mut Window)> {
    match kind {
        // Снимать нечего.
        Kind::Nothing => None,
        // Сам клип. Переход и клипы вместе не подсвечены.
        Kind::Clips | Kind::Transition => None,
        // Отметили отрезок — клипы погасли, и после него не подсвечено ничего.
        Kind::Range => None,
        // Одна из них открыта всегда: можно только выбрать другую.
        Kind::Effect | Kind::Zone | Kind::Force => None,
        // Точку оставляют, взявшись за сам клип, а это уже выбор клипа.
        Kind::Knot => None,
        // Слова и карточки снимаются, только когда выбирают другое.
        Kind::Words => None,
        Kind::Card | Kind::TableCard | Kind::CompoundCard | Kind::ImportCard => None,
        Kind::Marker => Some(|window| window.app().state.leave_marker()),
        Kind::Keys => Some(|window| window.app().state.leave_keys()),
        Kind::Notes => Some(|window| window.app().state.leave_notes()),
        // Из двух точек Escape сделал бы готовую фигуру. Одна пропадает вместе с пером.
        Kind::PenPath => Some(|window| {
            window.app().state.draw_tool.undo_point();
            window.press(Modifiers::NONE, Key::Escape);
        }),
        Kind::Mask | Kind::MaskPoint | Kind::Contour | Kind::Pin => {
            Some(|window| window.press(Modifiers::NONE, Key::Escape))
        }
        Kind::Tracked => Some(|window| window.app().state.leave_tracked()),
        Kind::TableCells => Some(|window| window.app().close_table()),
    }
}

#[test]
fn delete_is_about_the_clip_again_when_the_person_lets_the_part_go() {
    let mut bench = Bench::new();
    let before = bench.app().document().clone();
    let mut wrong = Vec::new();
    for (kind, own) in TABLE {
        let Some(let_go) = road(*kind) else { continue };
        bench.on_path();
        (own.choose)(&mut bench);
        bench.window.settle();
        // Маркер, который выбирают в таблице, снимает клипы. Здесь он только что поставлен, и клип подсвечен.
        if let LastChoice::Marker(marker) = bench.app().state.last_choice() {
            bench.on_path();
            bench.app().state.choose_new_marker(marker);
        }
        let last = bench.app().state.last_choice();
        assert_eq!(kind_of(last), *kind);
        let lit = bench.app().state.selection().clips().to_vec();
        assert!(!lit.is_empty(), "{kind:?}: клип не подсвечен");
        let_go(&mut bench.window);
        bench.window.settle();
        let last = bench.app().state.last_choice();
        bench.window.press(Modifiers::NONE, Key::Delete);
        let document = bench.app().document();
        let is_gone = lit.iter().all(|clip| document.clip(*clip).is_none());
        if last != LastChoice::Clips || !is_gone {
            wrong.push(format!(
                "{kind:?}: выбрано {last:?}, стёрт ли клип: {is_gone}"
            ));
        }
        bench.undo_all(&before);
        bench.put_away();
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
