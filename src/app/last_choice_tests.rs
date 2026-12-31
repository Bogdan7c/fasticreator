//! Delete глазами человека: щёлкнул по одному, потом по другому, нажал клавишу. Все пары без щелчков перебирает `delete_tests`.
use super::{
    EditorApp,
    editing_tests::{PRIMARY, Window, seconds},
    pin_tests::{places, with_a_chosen_pin},
    tests::ruler_band,
};
use crate::{
    editor::{CompoundEdit, EditorAction, EditorCommand},
    library::{CardKey, LibraryTab},
    media::{
        MediaService, MockMediaProvider, MockScenario, capability::MediaFeature, mock::MockOutcome,
    },
    model::{
        creative::{EffectKind, EffectPlacement},
        effects::BuiltInEffect,
        ids::{ClipId, MediaId},
        keyframe::{KeyframeParameter, StyleParameter},
        media::{MediaSourceSpec, MediaStreams},
        project::{LinkPolicy, TrackKind, TrackState},
        table::TableSpec,
        time::TimeRange,
    },
    state::{effect_choice::ChosenEffect, last_choice::LastChoice},
};
use egui::{Key, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::kittest::Queryable as _;
use std::path::Path;

mod interrupted;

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

/// Ролик со звуком, разрезанный пополам.
fn with_two_clips() -> (Window, [ClipId; 2]) {
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.seek(4.0);
    window.press(Modifiers::CTRL, Key::B);
    let clips = [0, 1].map(|index| window.video(index));
    (window, clips)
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

/// Коррекцию предложили, и она легла на клип от первой ручки: выбрана она же, уже под своим номером. Убрали её другой дорогой — вторая коррекция под Delete не попадает.
#[test]
fn a_second_correction_does_not_stand_in_for_the_chosen_one() {
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    let offered = ChosenEffect::Offered;
    window.app().state.choose_effect(clip, offered);
    window.settle();
    let add = |placement| EditorCommand::AddClipEffect {
        clip,
        kind: EffectKind::from(BuiltInEffect::Correction),
        placement,
    };
    run(&mut window, add(EffectPlacement::First));
    let known = window.app().document().clip(clip).unwrap();
    let effect = ChosenEffect::Placed(known.effects().instances()[0].id());
    let last = window.app().state.last_choice();
    assert_eq!(last, LastChoice::Effect { clip, effect });
    run(&mut window, add(EffectPlacement::Last));
    let count = |window: &mut Window| {
        let clip = window.app().document().clip(clip).unwrap();
        clip.effects().instances().len()
    };
    let known = window.app().document().clip(clip).unwrap();
    let effect = known.effects().instances()[0].id();
    run(
        &mut window,
        EditorCommand::RemoveClipEffect { clip, effect },
    );
    assert_eq!(count(&mut window), 1);
    window.press(NONE, Key::Delete);
    assert_eq!(count(&mut window), 1, "стёрта вторая");
    assert!(!notice(&mut window).is_empty());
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
    window.app().import_files(&["/tmp/slow.mp4".into()]);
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

/// Чем занялись, пока файл читался.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Meanwhile {
    Nothing,
    Clip,
    AnotherCard,
}

/// Ввоз начал человек, и дальше Delete о новом файле. Но если, пока файл читался, выбрали клип или другую карточку, готовый файл цель
/// не отнимает и сам под Delete не попадает.
#[test]
fn a_finished_import_takes_delete_only_if_nothing_was_chosen_since() {
    for meanwhile in [Meanwhile::Nothing, Meanwhile::Clip, Meanwhile::AnotherCard] {
        let mut window = Window::new();
        let clip = window.video(0);
        window.app().state.select_clip(clip);
        window.app().state.library.select_tab(LibraryTab::Media);
        let streams = MediaStreams {
            video: true,
            audio: false,
        };
        let spec = MediaSourceSpec::new("spare.mp4", streams, seconds(3.0));
        run(&mut window, EditorCommand::AddMediaSource { spec });
        window.app().import_files(&["/tmp/quick.mp4".into()]);
        match meanwhile {
            Meanwhile::Nothing => {}
            Meanwhile::Clip => window.app().state.select_clip(clip),
            Meanwhile::AnotherCard => {
                let sources = window.app().document().media_sources();
                let spare = sources.iter().last().unwrap().id();
                window.app().state.choose_card(CardKey::Source(spare));
            }
        }
        for _ in 0..20 {
            window.settle();
        }
        let is_known = |window: &mut Window, name: &str| {
            let mut sources = window.app().document().media_sources().iter();
            sources.any(|source| source.name() == name)
        };
        assert!(is_known(&mut window, "quick.mp4"), "файл не дочитан");
        window.press(NONE, Key::Delete);
        let left = (
            is_known(&mut window, "quick.mp4"),
            is_there(&mut window, clip),
            is_known(&mut window, "spare.mp4"),
        );
        let expected = match meanwhile {
            Meanwhile::Nothing => (false, true, true),
            Meanwhile::Clip => (true, false, true),
            Meanwhile::AnotherCard => (true, true, false),
        };
        assert_eq!(left, expected, "{meanwhile:?}");
    }
}

/// Файл уже в проекте, или он нужен не библиотеке, а частицам. Выбранное остаётся выбранным.
#[test]
fn an_import_of_nothing_new_takes_nothing_away() {
    let roads: [fn(&mut EditorApp, ClipId); 3] = [
        |app, _| app.import_files(&["/tmp/talk.mp4".into()]),
        |app, _| app.import_files(&[]),
        |app, clip| app.import_particle_picture(clip, Path::new("/tmp/spark.png")),
    ];
    for (road, import) in roads.into_iter().enumerate() {
        let mut window = Window::new();
        let clip = window.video(0);
        window.app().state.select_clip(clip);
        window.settle();
        import(window.app(), clip);
        for _ in 0..20 {
            window.settle();
        }
        let last = window.app().state.last_choice();
        assert_eq!(last, LastChoice::Clips, "дорога {road}");
        window.press(NONE, Key::Delete);
        assert!(!is_there(&mut window, clip), "дорога {road}");
    }
}

/// Ключ выбран, а потом щёлкнули по линейке. Подсвечен остался только клип, и Delete о нём.
#[test]
fn a_click_on_the_ruler_returns_delete_to_the_clip() {
    let (mut window, clip) = with_a_pin_and_a_key();
    let key = lowest(&window, KEY);
    window.click_at(key, PRIMARY, NONE);
    assert_eq!(window.app().state.last_choice(), LastChoice::Keys);
    let shapes = window.harness.output().shapes.clone();
    let config = window.app().config.clone();
    let (left, right, middle) = ruler_band(&shapes, &config).expect("линейки нет");
    let quiet = Pos2::new(left.midpoint(right), middle);
    window.click_at(quiet, PRIMARY, NONE);
    assert_eq!(window.app().state.last_choice(), LastChoice::Clips);
    window.press(NONE, Key::Delete);
    assert!(!is_there(&mut window, clip), "ключ погас, а клип не цель");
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

/// Удалили клип, выбрали другое и отменили удаление. Клип вернулся выделенным, и Delete о нём: значит, другое погасло.
#[test]
fn what_undo_brings_back_is_the_only_thing_lit() {
    let choose: [fn(&mut Window); 3] = [
        |window| {
            let clip = window.video(0);
            window.app().state.select_clip(clip);
        },
        |window| {
            let marker = window.app().document().markers()[0].id();
            window.app().state.select_marker(marker);
        },
        |window| {
            let source = window.app().document().media_sources()[0].id();
            window.app().state.choose_card(CardKey::Source(source));
        },
    ];
    for choose in choose {
        let (mut window, [clip, other]) = with_two_clips();
        run(&mut window, EditorCommand::AddMarker { at: seconds(1.0) });
        window.app().state.select_clip(clip);
        window.press(NONE, Key::Delete);
        choose(&mut window);
        window.settle();
        let last = window.app().state.last_choice();
        assert_ne!(last, LastChoice::Nothing);
        window.press(Modifiers::CTRL, Key::Z);
        let app = window.app();
        assert!(app.state.is_clip_selected(clip), "{last:?}");
        assert_eq!(app.state.last_choice(), LastChoice::Clips);
        let is_lit = match last {
            LastChoice::Clips => app.state.is_clip_selected(other),
            LastChoice::Marker(marker) => app.state.marker.is_selected(marker),
            LastChoice::Card(card) => app.state.library.is_card_selected(card),
            _ => unreachable!("{last:?}"),
        };
        assert!(!is_lit, "{last:?} всё ещё подсвечено");
    }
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

/// У каждого монтажа отрезок свой, и он ждёт на линейке. Вернулись — он виден, но выбирали последним не его: Delete не режет ни
/// его, ни того, что отметили в другом монтаже.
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
    let range = |from, to| TimeRange::assume(seconds(from), seconds(to));
    let (inside, outside) = (range(0.5, 1.0), range(1.0, 3.0));
    window.app().open_compound_clip(folded);
    window.settle();
    window.app().state.select_range(inside);
    window.app().close_compound();
    window.settle();
    window.app().state.select_range(outside);
    let before = window.app().controller.revision();
    for marked in [inside, outside] {
        if marked == inside {
            window.app().open_compound_clip(folded);
        } else {
            window.app().close_compound();
        }
        window.settle();
        assert_eq!(window.app().selected_range(), Some(marked), "забыт");
        window.app().state.last_notice = None;
        window.press(NONE, Key::Delete);
        assert_eq!(window.app().controller.revision(), before, "{marked:?}");
        assert!(!notice(&mut window).is_empty());
    }
    // Отметили снова — снова о нём.
    window.app().state.select_range(outside);
    window.press(NONE, Key::Delete);
    assert_ne!(window.app().controller.revision(), before);
}

/// Видео выбрали, пока связь была выключена, а потом её включили. Вырезается и копируется то, что уйдёт с дорожек: картинка со звуком.
#[test]
fn a_cut_clip_comes_back_with_its_sound() {
    let mut window = Window::new();
    let count =
        |window: &Window| [TrackKind::Video, TrackKind::Audio].map(|kind| window.clips(kind).len());
    let stood = count(&window);
    let choose = |window: &mut Window| {
        window.app().state.timeline.toggle_linked_tracks();
        let clip = window.video(0);
        window.app().state.select_clip(clip);
        window.app().state.timeline.toggle_linked_tracks();
        window.settle();
        assert_eq!(window.app().state.selection().clips(), [clip]);
    };
    choose(&mut window);
    window.press(Modifiers::CTRL, Key::X);
    assert_eq!(count(&window), stood.map(|clips| clips - 1), "вырезано");
    // Место паре нужно на обеих дорожках.
    window.press(Modifiers::CTRL, Key::V);
    assert_eq!(count(&window), stood, "вернулось не всё");
    for keys in [&[Key::D][..], &[Key::C, Key::V]] {
        let stood = count(&window);
        choose(&mut window);
        for key in keys {
            window.press(Modifiers::CTRL, *key);
        }
        assert_eq!(count(&window), stood.map(|clips| clips + 1), "{keys:?}");
        window.press(Modifiers::CTRL, Key::Z);
    }
}

/// Музыка связана с группой, а у ролика в группе есть свой звук. Уходят все четверо, и вернуться должны все.
#[test]
fn a_cut_clip_brings_back_the_partners_of_its_partner() {
    let (mut window, [grouped, freed]) = with_two_clips();
    let audio = |window: &Window| window.clips(TrackKind::Audio).len();
    let music = window.clips(TrackKind::Audio)[1].id();
    let clips = vec![freed, music];
    run(&mut window, EditorCommand::UnlinkClips { clips });
    window.app().state.select_clip(grouped);
    window.seek(1.0);
    window.app().group_selection();
    window.settle();
    let group = window.app().state.selection().clips()[0];
    assert!(window.app().document().clip(group).unwrap().is_group());
    let clips = vec![group, music];
    run(&mut window, EditorCommand::LinkClips { clips });
    let stood = window.app().document().clip_count();
    window.app().state.select_clip(music);
    window.press(Modifiers::CTRL, Key::X);
    let left = window.app().document().clip_count();
    assert_eq!((left, audio(&window)), (stood - 4, 0));
    // За оставшимся клипом: посреди него вставка разрезала бы его.
    window.seek(4.0);
    window.press(Modifiers::CTRL, Key::V);
    let back = window.app().document().clip_count();
    assert_eq!((back, audio(&window)), (stood, 2), "вернулись не все");
}

/// Вырезать не вышло: дорожка пары заперта. На дорожках всё цело, а в буфере то, что лежало в нём раньше.
#[test]
fn a_refused_cut_keeps_what_was_copied() {
    let (mut window, [first, second]) = with_two_clips();
    window.app().state.select_clip(second);
    window.press(Modifiers::CTRL, Key::C);
    let copied = format!("{:?}", window.app().clipboard);
    window.app().state.select_clip(first);
    let sound = window.clips(TrackKind::Audio)[0].id();
    let track = window.app().document().track_of_clip(sound).unwrap().id();
    let state = TrackState::Lock(true);
    run(&mut window, EditorCommand::SetTrackState { track, state });
    window.press(Modifiers::CTRL, Key::X);
    assert!(is_there(&mut window, first));
    assert_eq!(format!("{:?}", window.app().clipboard), copied);
    assert!(!notice(&mut window).contains("Copied"));
}

/// Вырезают только клипы. Выбран ключ — раньше в буфер уходил клип, а стирался ключ.
#[test]
fn cut_is_about_the_last_choice_and_copy_about_what_is_lit() {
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

    // Копия и повтор ничего не стирают: они о клипе, который подсвечен, даже если последними были карточка или маркер.
    let clip = window.app().state.selection().clips()[0];
    let source = window.app().document().media_sources()[0].id();
    let elsewhere: [fn(&mut Window, MediaId); 2] = [
        |window, source| window.app().state.choose_card(CardKey::Source(source)),
        |window, _| window.press(NONE, Key::M),
    ];
    for (road, choose) in elsewhere.into_iter().enumerate() {
        window.app().state.select_clip(clip);
        window.app().clipboard = None;
        choose(&mut window, source);
        let last = window.app().state.last_choice();
        assert_ne!(last, LastChoice::Clips, "дорога {road}");
        let clips = window.app().document().clip_count();
        window.app().state.last_notice = None;
        window.press(Modifiers::CTRL, Key::X);
        assert!(window.app().clipboard.is_none(), "вырезан клип");
        assert!(notice(&mut window).contains("whole clips"));
        window.press(Modifiers::CTRL, Key::C);
        assert!(window.app().clipboard.is_some(), "дорога {road}");
        assert_eq!(window.app().document().clip_count(), clips);
        choose(&mut window, source);
        window.press(Modifiers::CTRL, Key::D);
        assert!(window.app().document().clip_count() > clips, "{road}");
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
    app.state.library.select_tab(LibraryTab::Media);
    let spare = app.document().media_sources().iter().last().unwrap().id();
    app.state.select_clip(clip);
    app.state.choose_card(CardKey::Source(spare));
    app.state.clear_selection();
    window.press(NONE, Key::Delete);
    assert!(window.app().document().media_source(spare).is_none());
}
