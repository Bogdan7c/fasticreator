//! Delete глазами человека: щёлкнул по одному, потом по другому, нажал клавишу. Все пары без щелчков перебирает `delete_tests`.
use super::{
    EditorApp,
    editing_tests::{PRIMARY, Window, seconds},
    pin_tests::{places, with_a_chosen_pin},
};
use crate::{
    editor::{CompoundEdit, EditorAction, EditorCommand},
    library::{CardKey, LibraryTab},
    media::{
        MediaPath, MediaService, MockMediaProvider, MockScenario, capability::MediaFeature,
        mock::MockOutcome,
    },
    model::{
        creative::{EffectKind, EffectPlacement},
        effects::BuiltInEffect,
        ids::ClipId,
        keyframe::{KeyframeParameter, StyleParameter},
        media::{MediaSourceSpec, MediaStreams},
        project::{LinkPolicy, TrackKind},
        table::TableSpec,
        time::TimeRange,
    },
    state::last_choice::LastChoice,
};
use egui::{Key, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::kittest::Queryable as _;

const NONE: Modifiers = Modifiers::NONE;
const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);

fn run(window: &mut Window, command: EditorCommand) {
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    window.settle();
}

/// Середина самой нижней вещи с такой подписью: на таймлайне она ниже, чем в библиотеке и в инспекторе.
fn lowest(window: &Window, label: &str) -> Pos2 {
    let named = window.harness.get_all_by_label_contains(label);
    let places = named.map(|node| node.rect().center());
    places.max_by(|one, two| one.y.total_cmp(&two.y)).unwrap()
}

fn is_there(window: &mut Window, clip: ClipId) -> bool {
    window.app().document().clip(clip).is_some()
}

fn notice(window: &mut Window) -> String {
    let notice = window.app().state.last_notice.clone();
    notice.unwrap_or_default()
}

/// Прямоугольник с булавкой и ключ непрозрачности на нём. Ряды ключей раскрыты, выбрана булавка.
fn with_a_pin_and_a_key() -> (Window, ClipId) {
    let (mut window, clip) = with_a_chosen_pin();
    run(
        &mut window,
        EditorCommand::SetClipKeyframe {
            clip,
            parameter: OPACITY,
            at: seconds(1.0),
            value: 40.0.into(),
        },
    );
    window.app().state.toggle_key_panel();
    window.settle();
    (window, clip)
}

fn keys(window: &mut Window, clip: ClipId) -> usize {
    let clip = window.app().document().clip(clip).unwrap();
    let track = clip.keyframe_track(OPACITY);
    track.map_or(0, |track| track.keys().len())
}

const KEY: &str = "Keyframe: Opacity at 1.00 s";

/// Выбрана булавка, а потом к клипу с Shift добавили звук другого. Стираются выделенные клипы, а не булавка в одном из них.
#[test]
fn a_clip_added_with_shift_takes_delete_from_the_pin() {
    let (mut window, clip) = with_a_chosen_pin();
    window.app().state.timeline.toggle_linked_tracks();
    let sound = window.clips(TrackKind::Audio)[0].id();
    let at = lowest(&window, "talk.mp4");
    window.click_at(at, PRIMARY, Modifiers::SHIFT);
    assert_eq!(window.app().state.selection().clips(), [clip, sound]);
    window.press(NONE, Key::Delete);
    assert!(!is_there(&mut window, sound), "звук цел: стёрто другое");
    assert!(!is_there(&mut window, clip));
}

/// Выбрана булавка, потом щелчком — ключ. Стирается ключ. Дальше Delete не ищет ни булавку, ни клип.
#[test]
fn a_clicked_key_takes_delete_from_the_pin() {
    let (mut window, clip) = with_a_pin_and_a_key();
    let key = lowest(&window, KEY);
    window.click_at(key, PRIMARY, NONE);
    window.press(NONE, Key::Delete);
    assert_eq!(
        (keys(&mut window, clip), places(&window, clip).len()),
        (0, 1)
    );
    window.press(NONE, Key::Delete);
    assert!(is_there(&mut window, clip), "вторым нажатием стёрт клип");
    assert_eq!(places(&window, clip).len(), 1, "вторым — булавка");
    assert!(!notice(&mut window).is_empty());
}

/// Правка эффекта, по которой щёлкнули в инспекторе, — тоже выбор.
#[test]
fn a_clicked_effect_is_deleted_and_not_its_clip() {
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    for effect in [BuiltInEffect::GaussianBlur, BuiltInEffect::Vignette] {
        run(
            &mut window,
            EditorCommand::AddClipEffect {
                clip,
                kind: EffectKind::from(effect),
                placement: EffectPlacement::Last,
            },
        );
    }
    window.open_inspector_tab("Color");
    window.click("Vignette");
    window.press(NONE, Key::Delete);
    let effects = window.app().document().clip(clip).unwrap().effects();
    let left: Vec<_> = effects.instances().iter().map(|own| own.title()).collect();
    assert_eq!(left, ["Gaussian blur"]);
    let chip = lowest(&window, "talk.mp4");
    window.click_at(chip, PRIMARY, NONE);
    window.press(NONE, Key::Delete);
    assert!(!is_there(&mut window, clip));
}

/// Файл, который молчит, пока его не дочитают.
fn hold_the_analysis(window: &mut Window) {
    let silent = MockScenario::default()
        .with_outcome(MediaFeature::SourceAnalysis, MockOutcome::PendingForever);
    window.app().media = MediaService::new(Box::new(MockMediaProvider::new(silent)));
}

/// Выбран клип, а потом карточка файла, который ещё читают. Удалить её нельзя, и клип вместо неё не стирается.
#[test]
fn an_unfinished_import_is_not_replaced_by_the_clip() {
    let mut window = Window::new();
    hold_the_analysis(&mut window);
    window.app().state.library.select_tab(LibraryTab::Media);
    let path = MediaPath::new("/tmp/slow.mp4").unwrap();
    window.app().enqueue_imports(&[path]);
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.settle();
    window.click("slow.mp4");
    for keys in [NONE, Modifiers::SHIFT] {
        window.app().state.last_notice = None;
        window.press(keys, Key::Delete);
        assert!(is_there(&mut window, clip), "{keys:?}: стёрт клип");
        assert!(notice(&mut window).contains("not in the project"));
    }
    assert_eq!(window.app().imports().jobs().len(), 1);
}

/// Ввоз начал человек, и дальше Delete о новом файле. Но если, пока файл читался, выбрали клип, готовый файл цель не отнимает.
#[test]
fn a_finished_import_takes_delete_only_if_nothing_was_chosen_since() {
    for chooses in [false, true] {
        let mut window = Window::new();
        let clip = window.video(0);
        window.app().state.select_clip(clip);
        window.settle();
        let known = window.app().document().media_sources().len();
        let path = MediaPath::new("/tmp/quick.mp4").unwrap();
        window.app().enqueue_imports(&[path]);
        if chooses {
            window.app().state.select_clip(clip);
        }
        for _ in 0..20 {
            window.settle();
        }
        assert_eq!(window.app().document().media_sources().len(), known + 1);
        window.press(NONE, Key::Delete);
        let left = window.app().document().media_sources().len();
        assert_eq!(is_there(&mut window, clip), !chooses);
        assert_eq!(left, known + usize::from(chooses));
    }
}

/// Таблица открыта, а на кадре снова выбрали булавку: Delete о ней. Щёлкнули по таблице мимо ячеек — уже не о ней.
#[test]
fn a_click_on_the_table_takes_delete_from_the_pin() {
    let (mut window, clip) = with_a_chosen_pin();
    let pin = window.app().state.pin_tool.chosen();
    let sheet = sheets::read_cells("Name\nOne").unwrap().sheet;
    let spec = TableSpec {
        name: "People".to_owned(),
        sheet,
        file: None,
        mark: None,
    };
    window.app().add_table(spec).unwrap();
    window.settle();
    let frame = window.harness.get_by_label("Pins on the frame").rect();
    let pinned = frame.center() - Vec2::new(40.0, 0.0);
    let cell = window.harness.get_by_label("Cell 1:1").rect();
    let beside = cell.right_center() + Vec2::new(300.0, 30.0);
    for (last, left) in [(beside, 1), (pinned, 0)] {
        window.click_at(pinned, PRIMARY, NONE);
        assert_eq!(window.app().state.pin_tool.chosen(), pin);
        if last == beside {
            window.click_at(beside, PRIMARY, NONE);
        }
        window.press(NONE, Key::Delete);
        assert_eq!(places(&window, clip).len(), left);
    }
    assert_eq!(window.app().document().tables().iter().count(), 1);
    assert!(is_there(&mut window, clip));
}

/// Кнопка корзины и удаление со сдвигом спрашивают о том же, что и Delete.
#[test]
fn the_bin_and_shift_delete_are_about_the_same_choice() {
    let press: [fn(&mut Window); 3] = [
        |window| {
            let bin = window.harness.get_by_label_contains("Delete (");
            bin.click();
            window.settle();
        },
        |window| window.press(Modifiers::SHIFT, Key::Delete),
        |window| window.press(NONE, Key::Backspace),
    ];
    for (road, press) in press.into_iter().enumerate() {
        let (mut window, clip) = with_a_chosen_pin();
        press(&mut window);
        assert!(is_there(&mut window, clip), "{road}: стёрт клип");
        assert_eq!(places(&window, clip).len(), 0, "{road}");
    }
}

/// Меню открыли на самом клипе: его Delete о клипе, хотя выбрана на нём была булавка.
#[test]
fn the_menu_of_a_clip_is_about_the_clip() {
    let (mut window, clip) = with_a_chosen_pin();
    let chip = lowest(&window, "Rectangle");
    window.click_at(chip, PointerButton::Secondary, NONE);
    window.click("Delete");
    assert!(!is_there(&mut window, clip), "стёрта булавка");
}

/// Отменили то, что выбрали последним. Цели нет: клип, выделенный раньше, под Delete не попадает, и повтор её не возвращает.
#[test]
fn an_undone_choice_leaves_no_target() {
    let (mut window, clip) = with_a_chosen_pin();
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(places(&window, clip).len(), 0);
    window.press(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    assert_eq!(places(&window, clip).len(), 1);
    assert_eq!(window.app().state.last_choice(), LastChoice::Nothing);
    assert_eq!(window.app().state.pin_tool.chosen(), None, "подсвечена");
    window.press(Modifiers::CTRL, Key::Z);
    window.press(NONE, Key::Delete);
    assert!(is_there(&mut window, clip), "стёрт клип");
    window.press(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    window.press(NONE, Key::Delete);
    assert_eq!(places(&window, clip).len(), 1, "стёрта вернувшаяся");
    assert!(is_there(&mut window, clip));
}

/// Ушли в другую ветку: выбранное там здесь может быть другим.
#[test]
fn another_variant_leaves_no_target() {
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    let other = window.app().controller.make_variant("Try").unwrap();
    assert!(window.app().show_variant(other));
    window.settle();
    window.press(NONE, Key::Delete);
    assert!(is_there(&mut window, clip));
    window.app().state.select_clip(clip);
    window.press(NONE, Key::Delete);
    assert!(!is_there(&mut window, clip));
}

/// Отрезок выбрали в одном монтаже и открыли другой: там под Delete не попадает ничего.
#[test]
fn another_montage_leaves_no_target() {
    let mut window = Window::new();
    let clips = vec![window.video(0)];
    let fold = CompoundEdit::Fold {
        clips,
        links: LinkPolicy::IgnoreLinks,
        center: None,
    };
    run(&mut window, EditorCommand::Compound(fold));
    let folded = window.app().state.selection().clips()[0];
    let marked = TimeRange::assume(seconds(1.0), seconds(3.0));
    window.app().state.select_range(marked);
    window.app().open_compound_clip(folded);
    window.settle();
    let before = window.app().controller.revision();
    window.press(NONE, Key::Delete);
    assert_eq!(window.app().controller.revision(), before);
    assert!(!notice(&mut window).is_empty());
}

/// Вырезают только клипы. Выбран ключ — раньше в буфер уходил клип, а стирался ключ.
#[test]
fn cutting_and_copying_are_about_the_last_choice_too() {
    let (mut window, clip) = with_a_pin_and_a_key();
    let key = lowest(&window, KEY);
    window.click_at(key, PRIMARY, NONE);
    window.press(Modifiers::CTRL, Key::X);
    assert_eq!(
        (keys(&mut window, clip), places(&window, clip).len()),
        (1, 1)
    );
    assert!(window.app().clipboard.is_none(), "скопирован клип");
    assert!(notice(&mut window).contains("whole clips"));
    // Копия ничего не отнимает: с выбранной частью выделен и сам клип, и его эффекты берут именно так.
    window.press(Modifiers::CTRL, Key::C);
    assert!(window.app().clipboard.is_some());

    let source = window.app().document().media_sources()[0].id();
    window.app().state.choose_card(CardKey::Source(source));
    window.app().clipboard = None;
    let clips = window.app().document().clip_count();
    for key in [Key::C, Key::X, Key::D] {
        window.app().state.last_notice = None;
        window.press(Modifiers::CTRL, key);
        assert!(window.app().clipboard.is_none(), "{key:?}: взят клип");
        assert_eq!(window.app().document().clip_count(), clips, "{key:?}");
        assert!(!notice(&mut window).is_empty(), "{key:?}: промолчали");
    }
}

/// Щелчок по пустому месту дорожек снимает выделение клипов вместе с целью внутри них, а выбранной карточки не касается.
#[test]
fn deselected_clips_leave_no_target_inside() {
    let (mut window, clip) = with_a_chosen_pin();
    window.app().state.clear_selection();
    assert_eq!(window.app().state.last_choice(), LastChoice::Nothing);
    window.press(NONE, Key::Delete);
    assert!(is_there(&mut window, clip));

    let streams = MediaStreams {
        video: true,
        audio: false,
    };
    let spec = MediaSourceSpec::new("spare.mp4", streams, seconds(3.0));
    run(&mut window, EditorCommand::AddMediaSource { spec });
    let app: &mut EditorApp = window.app();
    let spare = app.document().media_sources().iter().last().unwrap().id();
    app.state.select_clip(clip);
    app.state.choose_card(CardKey::Source(spare));
    app.state.clear_selection();
    window.press(NONE, Key::Delete);
    assert!(window.app().document().media_source(spare).is_none());
}
