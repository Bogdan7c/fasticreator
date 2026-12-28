//! Открыли другой проект: выбранное и открытое в прежнем к нему не относится, даже когда номера объектов совпали.
use super::editing_tests::{Window, seconds};
use crate::{
    editor::{CopiesEdit, DocumentOrigin, EditorAction, EditorCommand, ParticlesEdit, PinEdit},
    model::{
        creative::{EffectKind, EffectPlacement},
        effects::BuiltInEffect,
        ids::ClipId,
        keyframe::{KeyframeParameter, StyleParameter},
        mask::MaskVector,
        shape::ShapeKind,
        simulation::{ForcePush, ParticlePreset},
        table::TableSpec,
        time::Time,
    },
    state::{
        EditorInputZone,
        effect_choice::ChosenEffect,
        key_desk::KeyframeSelection,
        player::{PlayOrder, PlayRate, TransportAction},
    },
};
use egui::{Key, Modifiers};

const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);

fn run(window: &mut Window, command: EditorCommand) {
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    window.settle();
}

/// Открывает точную копию проекта: номера в ней те же, а проект другой.
fn open_a_twin(window: &mut Window) {
    let twin = window.app().document().clone();
    window.app().replace_document(twin, DocumentOrigin::New);
    window.settle();
}

/// Клип с ключом и маркер рядом с ним.
fn with_a_key_and_a_marker() -> (Window, ClipId) {
    let mut window = Window::new();
    let clip = window.video(0);
    run(
        &mut window,
        EditorCommand::SetClipKeyframe {
            clip,
            parameter: OPACITY,
            at: seconds(1.0),
            value: 40.0.into(),
        },
    );
    run(&mut window, EditorCommand::AddMarker { at: seconds(2.0) });
    (window, clip)
}

/// В новом проекте человек ещё ничего не выбирал: Delete не стирает того, что было выбрано в прежнем.
#[test]
fn delete_in_a_new_project_never_acts_on_the_former_choice() {
    let (mut window, _) = with_a_key_and_a_marker();
    let marker = window.app().document().markers()[0].id();
    assert_eq!(window.app().state.marker.selected(), Some(marker));
    open_a_twin(&mut window);
    window.press(Modifiers::NONE, Key::Delete);
    let app = window.app();
    assert_eq!(app.document().markers().len(), 1, "маркер стёрт сам собой");
    assert_eq!(app.state.marker.selected(), None);
}

/// Взведённая запись движения, фигура в руке, булавка, зона, сила, ключ и открытая правка кончаются вместе с проектом.
#[test]
fn nothing_chosen_or_open_outlives_the_project() {
    let (mut window, clip) = with_a_key_and_a_marker();
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    for _ in 0..2 {
        let (kind, placement) = (blur.clone(), EffectPlacement::Last);
        run(
            &mut window,
            EditorCommand::AddClipEffect {
                clip,
                kind,
                placement,
            },
        );
    }
    let place = MaskVector::ZERO;
    let radius = 100.0;
    for edit in [CopiesEdit::Add(Box::default())]
        .into_iter()
        .chain([1, 2].map(|_| CopiesEdit::AddZone { place, radius }))
    {
        run(&mut window, EditorCommand::EditCopies { clip, edit });
    }
    let at = seconds(1.0);
    let edit = PinEdit::Add { place, at };
    run(&mut window, EditorCommand::EditPins { clip, edit });
    window.app().create_particles(ParticlePreset::all()[0].id());
    window.settle();
    let cloud = window.app().state.selection().clips()[0];
    for _ in 0..2 {
        let push = ForcePush::ALL[0];
        let edit = ParticlesEdit::AddForce {
            push,
            place,
            radius,
        };
        run(
            &mut window,
            EditorCommand::EditParticles { clip: cloud, edit },
        );
    }

    let app = window.app();
    let document = app.document().clone();
    let own = document.clip(clip).unwrap();
    let cloud = document.clip(cloud).unwrap();
    let effect = own.effects().instances()[1].id();
    let first_effect = app.state.effect_choice.of(own);
    let zone = own.copies().unwrap().zones().nth(1).unwrap();
    let force = cloud.simulation().unwrap().forces().nth(1).unwrap();
    let pin = own.pins().unwrap().numbers().next();
    app.state
        .effect_choice
        .choose(clip, ChosenEffect::Placed(effect));
    app.state.zones.choose(clip, zone);
    app.state.particles.choose(cloud.id(), force);
    app.state.pin_tool.open(clip);
    app.state.pin_tool.choose(pin);
    app.state.draw_tool.pick(ShapeKind::Rectangle);
    app.state.recording.arm(clip);
    app.state.timeline.keys.select(KeyframeSelection {
        clip,
        parameter: OPACITY,
        at,
    });

    // Смотрят сразу, до первого кадра: часть забытого окно убрало бы само, а часть успела бы подействовать.
    let twin = window.app().document().clone();
    window.app().replace_document(twin, DocumentOrigin::New);
    let state = &window.app().state;
    let first_zone = own.copies().unwrap().zones().next();
    let first_force = cloud.simulation().unwrap().forces().next();
    let left = [
        ("клип", !state.selection().clips().is_empty()),
        ("маркер", state.marker.selected().is_some()),
        ("ключ", !state.timeline.keys.selected().is_empty()),
        ("булавка", state.pin_tool != Default::default()),
        ("зона", state.zones.open_of(own) != first_zone),
        ("сила", state.particles.open_of(cloud) != first_force),
        ("правка", state.effect_choice.of(own) != first_effect),
        ("фигура в руке", state.draw_tool.kind().is_some()),
        ("взведённая запись", state.recording.armed().is_some()),
    ];
    let left = left.into_iter().filter(|(_, is_left)| *is_left);
    let left: Vec<_> = left.map(|(what, _)| what).collect();
    assert_eq!(left, [""; 0], "пережило смену проекта");
}

/// Таблица прежнего проекта закрылась вместе с ним, и клавиши снова у монтажа: Ctrl+A выделяет клипы.
#[test]
fn an_open_table_does_not_keep_the_keys_of_a_new_project() {
    let mut window = Window::new();
    let sheet = sheets::read_cells("Name\nOne").unwrap().sheet;
    let table = window.app().add_table(TableSpec {
        name: "People".to_owned(),
        sheet,
        file: None,
        mark: None,
    });
    assert!(table.is_some());
    window.settle();
    assert_eq!(window.app().state.input_zone(), EditorInputZone::Table);
    open_a_twin(&mut window);
    window.press(Modifiers::CTRL, Key::A);
    assert_eq!(window.app().state.selection().clips().len(), 2);
}

/// Настройки человека и вид окна принадлежат не проекту: они остаются.
#[test]
fn the_ways_of_the_person_stay() {
    let mut window = Window::new();
    let app = window.app();
    app.state.timeline.toggle_linked_tracks();
    app.state.timeline.toggle_snapping();
    app.state.timeline.toggle_main_magnet();
    app.state.player.monitor_audio = false;
    app.state.timeline.keys.toggle();
    let was = app.state.timeline.clone();
    open_a_twin(&mut window);
    let state = &window.app().state;
    assert_eq!(state.timeline.linked_tracks, was.linked_tracks);
    assert_eq!(state.timeline.snapping, was.snapping);
    assert_eq!(state.timeline.main_magnet, was.main_magnet);
    assert_eq!(state.timeline.keys.is_open(), was.keys.is_open());
    assert!(!state.player.monitor_audio);
}

/// Показ прежнего проекта шёл вдвое быстрее и до своей границы: новый стоит в начале, с обычной скоростью и без чужой границы.
#[test]
fn playback_of_the_former_project_ends_with_it() {
    let mut window = Window::new();
    let order = PlayOrder {
        from: Some(seconds(1.0)),
        until: Some(seconds(6.0)),
        rate: PlayRate::new(2.0),
    };
    window
        .app()
        .apply_transport_action(TransportAction::Play(order));
    window.settle();
    assert!(window.app().state.player.is_playing());
    let twin = window.app().document().clone();
    window.app().replace_document(twin, DocumentOrigin::New);
    let is_at_rest = |window: &mut Window, when: &str| {
        let app = window.app();
        let player = &app.state.player;
        assert!(!player.is_playing(), "{when}: играет");
        assert_eq!(player.playhead(), Time::ZERO, "{when}");
        assert_eq!(player.rate(), 1.0, "{when}");
        assert_eq!(app.playback.stops_at(), None, "{when}");
    };
    is_at_rest(&mut window, "сразу");
    window.settle();
    is_at_rest(&mut window, "через кадр");
    // Обычный пуск доходит до конца монтажа, а не до прежней границы.
    window
        .app()
        .apply_transport_action(TransportAction::Play(PlayOrder {
            from: Some(seconds(5.5)),
            ..PlayOrder::FROM_HERE
        }));
    while window.app().state.player.is_playing() {
        window.harness.step();
    }
    assert_eq!(window.app().state.player.playhead(), seconds(8.0));
}
