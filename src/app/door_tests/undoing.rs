//! Отмена сделанного программой со страницы Connections: одна правка, всё начиная с неё и отказ, когда на ней уже стоит чужое.
use super::*;
use crate::editor::EditorCommand;

fn marks(bench: &mut Bench) -> Vec<f64> {
    let markers = bench.window.app().document().markers().iter();
    markers.map(|marker| marker.at().as_secs_f64()).collect()
}

/// Окно, где программа поставила три метки, а человек между ними — свою, и раскрыт список её правок.
fn opened() -> (Bench, Client, Vec<f64>) {
    let mut bench = Bench::new();
    let helper = bench.helper();
    let before = marks(&mut bench);
    mark(&helper, "1s").unwrap();
    bench.window.settle();
    let own = EditorCommand::AddMarker {
        at: super::super::editing_tests::seconds(1.5),
    };
    bench.window.app().apply_command(own);
    mark(&helper, "2s").unwrap();
    mark(&helper, "3s").unwrap();
    bench.window.settle();
    open_page(&mut bench.window);
    press(&mut bench.window, "Undo its changes…");
    (bench, helper, before)
}

/// Кнопки списка сверху вниз.
fn buttons(window: &Window, label: &str) -> Vec<egui::Pos2> {
    let nodes = window.harness.get_all_by_label(label);
    let mut places: Vec<_> = nodes.map(|node| node.rect().center()).collect();
    places.sort_by(|one, other| one.y.total_cmp(&other.y));
    places
}

fn press_at(window: &mut Window, at: egui::Pos2) {
    let primary = super::super::editing_tests::PRIMARY;
    window.click_at(at, primary, egui::Modifiers::NONE);
}

#[test]
fn one_edit_of_a_program_is_undone_from_the_list() {
    let (mut bench, _helper, before) = opened();
    let window = &mut bench.window;
    assert_eq!(
        buttons(window, "Marker added").len(),
        3,
        "своей метки в списке нет"
    );
    // Названы метки одинаково, а различить их можно: под каждой сказано, когда её поставили и где она.
    for at in ["0:01", "0:02", "0:03"] {
        let details = format!("just now · Marker at {at}");
        assert_eq!(buttons(window, &details).len(), 1, "{details}");
    }
    let undo = buttons(window, "Undo");
    assert_eq!(undo.len(), 3);
    // Вторая сверху — вторая с конца.
    press_at(window, undo[1]);
    assert_eq!(marks(&mut bench), [&before[..], &[1.0, 1.5, 3.0]].concat());
    let notice = bench.window.app().state.last_notice.clone().unwrap();
    assert!(notice.contains("Undid 1 change of “"), "{notice}");
    assert_eq!(buttons(&bench.window, "Undo").len(), 2);
}

/// Программа уходила и вернулась под новым номером: для человека это всё та же программа.
#[test]
fn everything_from_one_edit_on_is_undone_at_once() {
    let (mut bench, helper, before) = opened();
    drop(helper);
    let connector = bench.window.app().door_view().connectors[0]
        .connector
        .clone();
    let renewed = bench
        .window
        .app()
        .door
        .carry_out(DoorAction::ReplaceSecret(connector.id.clone()));
    let Ok(DoorAnswer::Secret { secret, .. }) = renewed else {
        panic!("секрет не сменился: {renewed:?}");
    };
    let GateView::Open(path) = bench.window.app().door_view().local else {
        panic!("дверь закрыта");
    };
    let entrance = Entrance::knock(connector.id.as_str(), secret.reveal()).unwrap();
    let again = Client::connect(
        Local::at(path),
        entrance,
        Settings::named("Helper").unwrap(),
    );
    let again = again.unwrap();
    mark(&again, "4s").unwrap();
    // Чья это работа, окно узнаёт от сторожа двери: он живёт в своём потоке.
    while !bench.window.app().door_view().connectors[0]
        .people
        .contains(&again.id())
    {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    drop(again);
    bench.window.settle();
    let from_here = buttons(&bench.window, "Undo from here on");
    assert_eq!(from_here.len(), 3, "после последней правки снимать нечего");
    // Вторая правка программы: первая, старшая, остаётся.
    press_at(&mut bench.window, from_here[1]);
    assert_eq!(marks(&mut bench), [&before[..], &[1.0, 1.5]].concat());
    assert_eq!(buttons(&bench.window, "Undo").len(), 1);
}

/// Список бывает длинным: листать его до самой старой правки, чтобы снять всё, не нужно.
#[test]
fn everything_is_undone_by_one_button_above_the_list() {
    let (mut bench, helper, before) = opened();
    for at in 4..16 {
        mark(&helper, &format!("{at}s")).unwrap();
    }
    bench.window.settle();
    let all = buttons(&bench.window, "Undo all 15");
    let first = buttons(&bench.window, "Undo")[0];
    assert!(all[0].y < first.y, "кнопка стоит над списком");
    press_at(&mut bench.window, all[0]);
    assert_eq!(marks(&mut bench), [&before[..], &[1.5]].concat());
    let notice = bench.window.app().state.last_notice.clone().unwrap();
    assert!(notice.contains("Undid 15 changes of “"), "{notice}");
    // Одна отмена окна возвращает всё снятое.
    bench.window.press(egui::Modifiers::NONE, egui::Key::Escape);
    bench.window.press(egui::Modifiers::CTRL, egui::Key::Z);
    assert_eq!(marks(&mut bench).len(), before.len() + 16);
}

/// Единственную правку снимает её строка: второй кнопки о том же нет.
#[test]
fn one_edit_needs_no_button_for_all() {
    let (mut bench, _helper, _) = opened();
    assert_eq!(buttons(&bench.window, "Undo all 3").len(), 1);
    for _ in 0..2 {
        let undo = buttons(&bench.window, "Undo");
        press_at(&mut bench.window, undo[0]);
    }
    let mut nodes = bench.window.harness.query_all_by_label_contains("Undo all");
    assert!(nodes.next().is_none());
}

#[test]
fn an_edit_someone_built_on_is_not_undone_and_says_why() {
    let (mut bench, _helper, before) = opened();
    let named = {
        let markers = bench.window.app().document().markers();
        let first = markers
            .iter()
            .find(|marker| marker.at().as_secs_f64() == 1.0);
        first.unwrap().id()
    };
    let rename = EditorCommand::RenameMarker {
        marker: named,
        name: "Chorus".to_owned(),
    };
    bench.window.app().apply_command(rename);
    bench.window.settle();
    let undo = buttons(&bench.window, "Undo");
    press_at(&mut bench.window, undo[2]);
    let expected = "Not undone: later changes stand on it in “Chorus”.";
    assert!(bench.window.harness.query_by_label(expected).is_some());
    assert_eq!(
        marks(&mut bench),
        [&before[..], &[1.0, 1.5, 2.0, 3.0]].concat()
    );
    // Удалась другая отмена — старая причина больше не висит.
    let undo = buttons(&bench.window, "Undo");
    press_at(&mut bench.window, undo[0]);
    assert!(bench.window.harness.query_by_label(expected).is_none());
}

#[test]
fn a_program_with_nothing_left_says_so() {
    let (mut bench, _helper, _) = opened();
    let from_here = buttons(&bench.window, "Undo from here on");
    press_at(&mut bench.window, *from_here.last().unwrap());
    let nothing = "Nothing of its own is left in “Main”.";
    assert!(bench.window.harness.query_by_label(nothing).is_some());
    press(&mut bench.window, "Hide its changes");
    assert!(bench.window.harness.query_by_label(nothing).is_none());
}
