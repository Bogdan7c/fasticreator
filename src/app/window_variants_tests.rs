//! Ветки в живом окне: человек переходит между ними, правит, сравнивает, принимает, отменяет чужое, сохраняет и открывает
//! заново. Ответы служб ложатся в ту ветку, из которой их просили, даже если показана уже другая.
use super::{editing_tests::Window, window_controller::NotShown, *};
use crate::{
    editor::{EditorCommand, SaveState},
    model::{clip_style::StyleEdit, ids::ClipId, keyframe::StyleParameter},
    project_file::{AtomicProjectWriter, load_document},
    saving::Autosaving,
    session::project::{Destination, Next},
    test_support::TempDir,
};
use egui::{Key, Modifiers};
use kernel::{Arrival, DiskFiles, Link, Rights, Session, Standing};
use protocol::{
    AcceptWork, Choice, ClientKind, ClientName, CompareVariants, ConnectorId, Decision, EditMode,
    Grant, Greeting, MakeVariant, Pick, Reach, RefusalCode, RemoveVariant, RevertWork, Right,
    Scope, Side, Unit, VariantId,
};

const UNTOUCHED: f32 = 100.0;

fn styled(clip: ClipId, parameter: StyleParameter, value: f64) -> EditorCommand {
    let edits = vec![StyleEdit::Number(parameter, value)];
    EditorCommand::EditClipStyle { clip, edits }
}

fn fading(clip: ClipId, opacity: f32) -> EditorCommand {
    styled(clip, StyleParameter::Opacity, opacity.into())
}

fn turn(window: &mut Window, clip: ClipId, angle: f64) {
    let command = styled(clip, StyleParameter::Rotation, angle);
    window.app().apply_command(command);
    window.settle();
}

fn rotation(window: &mut Window, clip: ClipId) -> f64 {
    let document = window.app().document();
    document.clip(clip).unwrap().style().rotation.into()
}

fn fade(window: &mut Window, clip: ClipId, opacity: f32) {
    window.app().apply_command(fading(clip, opacity));
    window.settle();
}

fn opacity(window: &mut Window, clip: ClipId) -> f32 {
    window.app().document().clip(clip).unwrap().style().opacity
}

/// Убрать ветку в той версии, какая у неё сейчас: окно о своих же правках узнаёт только со следующим кадром.
pub(super) fn removal(session: &Session, link: Link, variant: VariantId) -> RemoveVariant {
    let known = session.variants(link).unwrap().into_iter();
    let mut found = known.filter(|own| own.id == variant);
    let at = found.next().expect("ветка на месте").revision;
    RemoveVariant {
        variant,
        at,
        into_at: None,
    }
}

/// Всё из ветки — в той версии, какой окно видит её сейчас.
fn everything_of(window: &WindowController, from: VariantId) -> AcceptWork {
    AcceptWork {
        from,
        into: None,
        at: window.removal_of(from).at,
        choice: Choice::Everything,
        prevails: Vec::new(),
        into_at: None,
        mode: EditMode::Apply,
        label: None,
    }
}

/// Окно с заведённой веткой и клипом, который есть в обеих.
fn two() -> (Window, ClipId, VariantId) {
    let mut window = Window::new();
    let clip = window.video(0);
    let made = window.app().controller.make_variant("Bright").unwrap();
    (window, clip, made)
}

/// Чужая программа рядом с окном, которой доверили править.
fn neighbour(window: &mut Window) -> (Session, Link) {
    neighbour_of(window.app())
}

pub(super) fn neighbour_of(app: &EditorApp) -> (Session, Link) {
    let host = app.controller.host();
    let connector = ConnectorId::new("helper").unwrap();
    let grants = Right::ALL.iter().map(|right| Grant {
        right: *right,
        decision: Decision::Allow,
        scope: Scope::default(),
    });
    host.set_rights(&connector, Rights::read(&DiskFiles, grants.collect()));
    let arrival = Arrival {
        greeting: Greeting {
            version: protocol::VERSION,
            name: ClientName::new("Helper").unwrap(),
            resume: None,
            deliveries: Vec::new(),
        },
        standing: Standing::Guest(connector),
        kind: ClientKind::Program,
        deliveries: Vec::new(),
    };
    let session = host.session();
    let link = session.connect(arrival).unwrap().link;
    (session, link)
}

#[test]
fn the_window_moves_between_branches() {
    let (mut window, clip, made) = two();
    let names: Vec<_> = {
        let variants = window.app().controller.variants().iter();
        variants.map(|own| own.name.clone()).collect()
    };
    assert_eq!(names, [None, Some("Bright".to_owned())]);
    let controller = &mut window.app().controller;
    let renamed = controller.renaming_of(made, "Warm");
    controller.rename_variant(renamed).unwrap();
    assert_eq!(controller.variants()[1].name.as_deref(), Some("Warm"));
    let main = controller.renaming_of(VariantId::MAIN, "Main");
    assert!(controller.rename_variant(main).is_err());
    // Завели — ещё не показали.
    assert_eq!(window.app().controller.variant(), VariantId::MAIN);
    window.app().controller.show_variant(made).unwrap();
    window.settle();
    fade(&mut window, clip, 40.0);
    assert_eq!(opacity(&mut window, clip), 40.0);
    window
        .app()
        .controller
        .show_variant(VariantId::MAIN)
        .unwrap();
    window.settle();
    assert_eq!(opacity(&mut window, clip), UNTOUCHED);
    // Ctrl+Z здесь отменяет своё, а не сделанное в другой ветке.
    window.press(Modifiers::CTRL, Key::Z);
    window.app().controller.show_variant(made).unwrap();
    window.settle();
    assert_eq!(opacity(&mut window, clip), 40.0);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(opacity(&mut window, clip), UNTOUCHED);
}

/// Пока рука ведёт вещь, документ под ней не подменяют.
#[test]
fn a_hand_keeps_the_branch() {
    let (mut window, clip, made) = two();
    let app = window.app();
    app.apply_actions(vec![EditorAction::BeginGesture]);
    app.apply_actions(vec![EditorAction::Preview(fading(clip, 40.0))]);
    let refused = app.controller.show_variant(made).unwrap_err();
    assert_eq!(refused, NotShown::GestureOpen);
    app.apply_actions(vec![EditorAction::CommitGesture]);
    assert_eq!(opacity(&mut window, clip), 40.0);
    window.app().controller.show_variant(made).unwrap();
    assert_eq!(opacity(&mut window, clip), UNTOUCHED);
}

/// Файл разобрался, предмет нашёлся, а человек уже в другой ветке: ответ ложится туда, откуда просили.
#[test]
fn a_late_answer_lands_where_it_was_asked() {
    let (mut window, clip, made) = two();
    let asked = window.app().controller.seat();
    let since = window.app().controller.revision();
    window.app().controller.show_variant(made).unwrap();
    let controller = &mut window.app().controller;
    let read = controller.read_from(asked).unwrap();
    assert!(read.clip(clip).is_some());
    controller
        .apply_beside_gesture(asked, fading(clip, 30.0))
        .unwrap();
    controller
        .complete(since, asked, fading(clip, 20.0))
        .unwrap();
    assert_eq!(opacity(&mut window, clip), UNTOUCHED, "показанная цела");
    let controller = &mut window.app().controller;
    controller.show_variant(VariantId::MAIN).unwrap();
    assert_eq!(opacity(&mut window, clip), 20.0);

    // Ветку убрали — ложиться ответу некуда, и ни одна другая не страдает.
    let controller = &mut window.app().controller;
    controller.show_variant(made).unwrap();
    let asked = controller.seat();
    let wanted = controller.removal_of(made);
    controller.remove_variant(wanted).unwrap();
    assert_eq!(controller.variant(), VariantId::MAIN, "окно в родителе");
    assert!(!controller.has_variant(made));
    assert!(controller.read_near(asked).is_err());
    assert!(controller.apply_at(asked, fading(clip, 1.0)).is_err());
    window.settle();
    assert_eq!(opacity(&mut window, clip), 20.0);
}

/// Помощник убрал свою ветку, пока на неё смотрел человек: окно оказывается в той, откуда она выросла, и правит уже её.
#[test]
fn a_branch_removed_beside_the_window_leaves_it_in_the_parent() {
    let (mut window, clip, _) = two();
    let (session, link) = neighbour(&mut window);
    let wanted = MakeVariant {
        name: "Helper's".to_owned(),
        parent: VariantId::MAIN,
        at: None,
    };
    let made = session.make_variant(link, &wanted).unwrap().id;
    window.settle();
    window.app().controller.show_variant(made).unwrap();
    fade(&mut window, clip, 40.0);
    window.app().apply_actions(vec![EditorAction::BeginGesture]);
    assert!(
        session
            .remove_variant(link, removal(&session, link, made))
            .is_err(),
        "рука ещё ведёт"
    );
    window
        .app()
        .apply_actions(vec![EditorAction::CommitGesture]);
    let wanted = removal(&session, link, made);
    session.remove_variant(link, wanted).unwrap();
    // Кадра с тех пор не было: нажатое сейчас метило в убранную.
    window.app().apply_command(fading(clip, 10.0));
    assert!(window.app().state.last_notice.is_some());
    window.settle();
    assert_eq!(window.app().controller.variant(), VariantId::MAIN);
    assert!(!window.app().controller.has_variant(made));
    assert_eq!(opacity(&mut window, clip), UNTOUCHED);
    fade(&mut window, clip, 70.0);
    assert_eq!(opacity(&mut window, clip), 70.0);
}

/// Сравнить, посмотреть, что вошло бы, взять часть, отменить — всё тем же Ctrl+Z.
#[test]
fn the_window_compares_and_accepts() {
    let (mut window, clip, made) = two();
    window.app().controller.show_variant(made).unwrap();
    fade(&mut window, clip, 40.0);
    turn(&mut window, clip, 15.0);
    let controller = &mut window.app().controller;
    let found = controller
        .compare_variants(made, &CompareVariants::default())
        .unwrap()
        .differences;
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|one| one.side == Side::Theirs));
    assert!(found.iter().all(|one| one.title.is_some()));
    let unit: Unit = found
        .iter()
        .find(|one| one.unit.part.as_deref() == Some("look.opacity"))
        .unwrap()
        .unit
        .clone();
    controller.show_variant(VariantId::MAIN).unwrap();
    let work = AcceptWork {
        choice: Choice::Only(vec![Pick::Part(unit)]),
        mode: EditMode::DryRun,
        ..everything_of(controller, made)
    };
    let told = controller.accept_work(&work).unwrap();
    assert_eq!(told.taken.len(), 1);
    assert_eq!(opacity(&mut window, clip), UNTOUCHED);
    let work = AcceptWork {
        mode: EditMode::Apply,
        ..work
    };
    window.app().controller.accept_work(&work).unwrap();
    window.settle();
    assert_eq!(opacity(&mut window, clip), 40.0);
    assert_eq!(rotation(&mut window, clip), 0.0, "этого не брали");
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(opacity(&mut window, clip), UNTOUCHED);
}

/// Непрозрачность поменяли и там и там: «Take theirs» из макета берёт сделанное в ветке, «Keep mine» оставляет своё, а Ctrl+Z
/// возвращает сделанное рукой.
#[test]
fn a_dispute_is_settled_either_way() {
    let (mut window, clip, made) = two();
    window.app().controller.show_variant(made).unwrap();
    fade(&mut window, clip, 40.0);
    turn(&mut window, clip, 15.0);
    let controller = &mut window.app().controller;
    controller.show_variant(VariantId::MAIN).unwrap();
    fade(&mut window, clip, 70.0);
    let controller = &mut window.app().controller;
    let found = controller.compare_variants(made, &CompareVariants::default());
    let found = found.unwrap();
    let (at, into_at) = (found.theirs.revision, found.ours.revision);
    let disputed = found.differences.into_iter();
    let disputed = disputed.filter(|one| one.side == Side::Dispute);
    let disputed: Vec<_> = disputed.map(|one| Pick::Part(one.unit)).collect();
    assert_eq!(disputed.len(), 1);
    let refused = controller
        .accept_work(&everything_of(controller, made))
        .unwrap_err();
    assert_eq!(refused.code, RefusalCode::Conflict);
    let mine = AcceptWork {
        choice: Choice::Except(disputed.clone()),
        mode: EditMode::DryRun,
        ..everything_of(controller, made)
    };
    assert_eq!(controller.accept_work(&mine).unwrap().overruled, []);
    let theirs = AcceptWork {
        prevails: disputed,
        at,
        into_at: Some(into_at),
        ..everything_of(controller, made)
    };
    assert_eq!(controller.accept_work(&theirs).unwrap().overruled.len(), 1);
    window.settle();
    assert_eq!(opacity(&mut window, clip), 40.0);
    assert_eq!(rotation(&mut window, clip), 15.0);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(opacity(&mut window, clip), 70.0);
    assert_eq!(rotation(&mut window, clip), 0.0);
}

/// Владелец отменяет сделанное рядом, хотя после этого правил и сам.
#[test]
fn the_window_takes_back_the_work_of_another() {
    let (mut window, clip, _) = two();
    let (session, link) = neighbour(&mut window);
    session
        .apply(link, Default::default(), fading(clip, 40.0))
        .unwrap();
    window.settle();
    turn(&mut window, clip, 15.0);
    let controller = &mut window.app().controller;
    let past = controller.past().unwrap();
    let whose: Vec<_> = past.iter().map(|edit| edit.is_yours).collect();
    assert_eq!(whose, [true, false]);
    let work = RevertWork {
        variant: VariantId::MAIN,
        edit: past[1].revision,
        reach: Reach::ThisEdit,
        mode: EditMode::Apply,
    };
    controller.revert_work(work).unwrap();
    window.settle();
    assert_eq!(opacity(&mut window, clip), UNTOUCHED);
    assert_eq!(rotation(&mut window, clip), 15.0, "своё осталось");
}

/// Окно пишет файл и открывает его заново: ветки, их работа и показанная — те же. Перешли в другую — файл это запомнит.
#[test]
fn branches_and_the_shown_one_survive_the_file() {
    let folder = TempDir::new("window-variants");
    let path = folder.file("project.fcreator");
    let (mut window, clip, made) = two();
    let app = window.app();
    // Иначе проверку решало бы, успело ли сработать автосохранение.
    let off = Autosaving {
        is_on: false,
        every: std::time::Duration::MAX,
    };
    app.save.save_itself(off);
    let save = |window: &mut Window, to: Destination<'_>| {
        let controller = &mut window.app().controller;
        let saving = controller.begin_save(to).ok().unwrap();
        let writer = AtomicProjectWriter::new();
        saving.carry_out(controller.host(), &writer).unwrap();
        controller.look();
    };
    save(&mut window, Destination::FreeFile(&path));
    assert!(!window.app().controller.home().has_unkept_view());
    window.app().controller.show_variant(made).unwrap();
    assert!(window.app().controller.home().has_unkept_view());
    assert_eq!(window.app().controller.save_state(), SaveState::Saved);
    fade(&mut window, clip, 40.0);
    assert_eq!(window.app().controller.save_state(), SaveState::Dirty);
    save(&mut window, Destination::OwnFile);
    assert_eq!(window.app().controller.save_state(), SaveState::Saved);
    assert!(!window.app().controller.home().has_unkept_view());

    let mut again = Window::new();
    let app = again.app();
    let file = app.controller.home().read(path.clone()).unwrap();
    let next = Next::File(Box::new(file));
    let event = crate::session::project::coming(next, app.controller.host().parting_with_all());
    app.apply_save_events(&mut vec![event]);
    again.settle();
    assert_eq!(again.app().controller.variant(), made);
    assert_eq!(opacity(&mut again, clip), 40.0);
    assert!(!again.app().controller.home().has_unkept_view());
    assert_eq!(again.app().controller.save_state(), SaveState::Saved);
    let controller = &mut again.app().controller;
    controller.show_variant(VariantId::MAIN).unwrap();
    assert_eq!(opacity(&mut again, clip), UNTOUCHED);
    assert_eq!(load_document(&path).unwrap().variants.list.len(), 1);
}
