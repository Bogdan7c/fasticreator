//! Работа ветки глазами человека: меню в шапке, панель на месте инспектора, галочки, споры, принятие одной отменой. А рядом
//! ту же ветку правят и убирают.
use super::{
    EditorApp,
    editing_tests::{PRIMARY, Window, seconds},
    variant_comparer::Comparer,
};
use crate::{
    editor::EditorCommand,
    model::{
        clip_style::StyleEdit,
        ids::ClipId,
        keyframe::StyleParameter,
        project::{Caption, CaptionDress, GapPolicy, LinkPolicy, TrackKind, TrackState},
        sound_mix::Volume,
        text::{SubtitleOrigin, TextPresentation},
        time::TimeRange,
    },
    state::{timeline::TimelineTool, variants::ClipMark},
    test_support::{cut, transition},
    ui::variants::VariantWish,
    workspace::PanelId,
};
use egui::{Key, Modifiers, Vec2, accesskit::Role};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use kernel::{Arrival, DiskFiles, Link, Rights, Session, Standing, names_a_place};
use protocol::{
    ClientKind, ClientName, ConnectorId, Decision, Grant, Greeting, MakeVariant, RemoveVariant,
    Right, Scope, VariantId,
};
use std::{
    path::Path,
    time::{Duration, Instant},
};

/// Дольше этого сравнения не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);
const NONE: Modifiers = Modifiers::NONE;
const UNTOUCHED: f32 = 100.0;
/// Сорок процентов, какими их видит движок.
const PEEKED: f64 = 0.4_f32 as f64;

/// Ждёт, пока поток сравнит всё, что изменилось, и окно это покажет.
pub(super) fn wait(window: &mut Window) {
    let until = Instant::now() + PATIENCE;
    let mut still = 0;
    // Первый спокойный кадр мог только что попросить о новом сравнении.
    while still < 3 {
        window.harness.step();
        still = if window.app().variants.is_waiting() {
            std::thread::sleep(Duration::from_millis(1));
            0
        } else {
            still + 1
        };
        assert!(Instant::now() < until, "ветки так и не сравнили");
    }
}

pub(super) fn style(clip: ClipId, parameter: StyleParameter, value: f64) -> EditorCommand {
    EditorCommand::EditClipStyle {
        clip,
        edits: vec![StyleEdit::Number(parameter, value)],
    }
}

pub(super) fn fading(clip: ClipId, opacity: f64) -> EditorCommand {
    style(clip, StyleParameter::Opacity, opacity)
}

pub(super) fn edit(window: &mut Window, command: EditorCommand) {
    window.app().apply_command(command);
    window.settle();
}

fn look(window: &mut Window, clip: ClipId) -> (f32, f64) {
    let style = window.app().document().clip(clip).unwrap().style().clone();
    (style.opacity, style.rotation.into())
}

/// Непрозрачность, с которой клип рисует плеер.
fn played(window: &mut Window, clip: ClipId) -> f64 {
    let timeline = window.app().fake_playback().state().timeline.clone();
    let shown = timeline.visual_clip(clip.value()).unwrap();
    shown.style.visual_at(shown.range.start.into()).opacity
}

fn primary(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: PRIMARY,
        pressed,
        modifiers: NONE,
    }
}

pub(super) fn is_shown(window: &Window, words: &str) -> bool {
    let mut nodes = window.harness.query_all_by_label_contains(words);
    nodes.next().is_some()
}

pub(super) fn is_ticked(window: &Window, label: &str) -> bool {
    let node = window.harness.get_by_role_and_label(Role::CheckBox, label);
    let toggled = node.accesskit_node().toggled();
    toggled == Some(egui::accesskit::Toggled::True)
}

pub(super) fn tick(window: &mut Window, label: &str) {
    let node = window.harness.get_by_role_and_label(Role::CheckBox, label);
    node.click();
    wait(window);
}

fn shown(window: &mut Window) -> VariantId {
    window.app().controller.variant()
}

fn notice(window: &mut Window) -> String {
    window.app().state.last_notice.clone().unwrap_or_default()
}

/// Заводит ветку так, как это сделает человек, и остаётся в ней.
pub(super) fn make(window: &mut Window, name: &str) -> VariantId {
    window.click("File");
    window.click("New Variant…");
    window.harness.get_by_label("Variant name").type_text(name);
    window.settle();
    window.click("Create");
    wait(window);
    shown(window)
}

pub(super) fn open_menu(window: &mut Window) {
    let node = window.harness.get_by_label_contains("Variant: ");
    node.click();
    window.settle();
}

/// Меню шапки → «…» у ветки → «Take changes…».
pub(super) fn open_changes(window: &mut Window, name: &str) {
    open_menu(window);
    window.click(&format!("More about {name}"));
    window.click("Take changes…");
    wait(window);
}

/// Ветка «Bright»: в ней клип наполовину прозрачен и повёрнут. На экране снова главная, панель открыта.
pub(super) fn compared() -> (Window, ClipId, VariantId) {
    let mut window = Window::new();
    let clip = window.video(0);
    let made = make(&mut window, "Bright");
    edit(&mut window, fading(clip, 40.0));
    edit(&mut window, style(clip, StyleParameter::Rotation, 15.0));
    open_changes(&mut window, "Bright");
    assert_eq!(shown(&mut window), VariantId::MAIN);
    (window, clip, made)
}

/// Чужая программа, которой доверили править.
fn neighbour(window: &mut Window) -> (Session, Link) {
    neighbour_of(window.app())
}

/// То же у программы без стенда окна. Папок соседу не назвали, и файлов для него нет.
pub(super) fn neighbour_of(app: &mut EditorApp) -> (Session, Link) {
    neighbour_within(app, &[])
}

/// Сосед, которому разрешили файлы в этих папках.
pub(super) fn neighbour_within(app: &mut EditorApp, folders: &[&Path]) -> (Session, Link) {
    let folders = folders.iter().map(|folder| folder.display().to_string());
    let folders: Vec<String> = folders.collect();
    let host = app.controller.host().clone();
    let connector = ConnectorId::new("helper").unwrap();
    let grants = Right::ALL.iter().map(|right| Grant {
        right: *right,
        decision: Decision::Allow,
        scope: Scope {
            folders: if names_a_place(*right) {
                folders.clone()
            } else {
                Vec::new()
            },
            ..Scope::default()
        },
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

/// Убрать ветку в той версии, какая у неё сейчас.
fn removal(session: &Session, link: Link, variant: VariantId) -> RemoveVariant {
    let known = session.variants(link).unwrap().into_iter();
    let mut found = known.filter(|own| own.id == variant);
    let at = found.next().expect("ветка на месте").revision;
    RemoveVariant {
        variant,
        at,
        into_at: None,
    }
}

fn grown_by(session: &Session, link: Link) -> VariantId {
    let wanted = MakeVariant {
        name: "Helper's cut".to_owned(),
        parent: VariantId::MAIN,
        at: None,
    };
    let made = session.make_variant(link, &wanted).unwrap().id;
    // Свою правку программа кладёт туда, где стоит сама.
    session.choose_variant(link, made).unwrap();
    made
}

/// Чужая программа правит главный монтаж своей ветки.
pub(super) fn work((session, link): (&Session, Link), command: EditorCommand) {
    session.apply(link, Default::default(), command).unwrap();
}

/// Первый уровень не растёт: пока ветка одна, о них в шапке ни слова.
#[test]
fn the_menu_appears_with_the_second_branch() {
    let mut window = Window::new();
    assert!(!is_shown(&window, "Variant: "));
    let made = make(&mut window, "Bright");
    assert_ne!(made, VariantId::MAIN);
    assert!(is_shown(&window, "Variant: Bright"));
    let clip = window.video(0);
    edit(&mut window, fading(clip, 40.0));
    wait(&mut window);
    open_menu(&mut window);
    assert!(is_shown(&window, "Bright, 1 ahead"));
    window.click("Main");
    assert_eq!(shown(&mut window), VariantId::MAIN);
    assert_eq!(look(&mut window, clip).0, UNTOUCHED);

    // Без имени редактор назовёт её сам.
    open_menu(&mut window);
    window.click("New variant from here");
    assert!(is_shown(&window, "Variant: Variant 2"));
    let variants = window.app().controller.variants().to_vec();
    assert_eq!(variants[2].parent, Some(VariantId::MAIN));
}

#[test]
fn a_branch_is_renamed_and_removed_from_the_menu() {
    let mut window = Window::new();
    let clip = window.video(0);
    make(&mut window, "Bright");
    edit(&mut window, fading(clip, 40.0));
    wait(&mut window);
    open_menu(&mut window);
    window.click("More about Bright");
    window.click("Rename…");
    window
        .harness
        .get_by_label("Variant name")
        .type_text("Warm");
    window.settle();
    window.press(NONE, Key::Enter);
    assert!(is_shown(&window, "Variant: Warm"));

    open_menu(&mut window);
    window.click("More about Warm");
    window.click("Remove…");
    assert!(is_shown(
        &window,
        "1 change in it is not taken and will be lost."
    ));
    window.press(NONE, Key::Escape);
    assert_eq!(window.app().controller.variants().len(), 2, "передумали");
    open_menu(&mut window);
    window.click("More about Warm");
    window.click("Remove…");
    window.click("Remove");
    assert_eq!(window.app().controller.variants().len(), 1);
    assert_eq!(shown(&mut window), VariantId::MAIN);
    assert!(!is_shown(&window, "Variant: "));
    assert_eq!(look(&mut window, clip).0, UNTOUCHED);
}

/// Завёл ветку, поправил, сравнил, снял галочку, принял: в проекте ровно отмеченное, и одна отмена всё возвращает.
#[test]
fn only_what_is_ticked_is_taken_as_one_step() {
    let (mut window, clip, _) = compared();
    assert!(is_shown(&window, "Take changes from “Bright”"));
    assert!(is_shown(&window, "opacity 100% → 40%"));
    assert!(is_shown(&window, "Take 2 changes"));
    let mark = window.app().state.variants.mark_of(clip);
    assert_eq!(mark, Some(ClipMark::Changed));
    let rotation = "Take rotation 0° → 15°";
    assert!(is_ticked(&window, rotation));
    tick(&mut window, rotation);
    assert!(!is_ticked(&window, rotation));
    assert!(is_shown(&window, "Take talk.mp4, partly"));
    window.click("Take 1 change");
    assert_eq!(look(&mut window, clip), (40.0, 0.0));
    assert!(
        window.app().state.variants.taking.is_none(),
        "панель закрылась"
    );
    assert!(notice(&mut window).starts_with("Took 1 change from “Bright”."));
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(look(&mut window, clip), (UNTOUCHED, 0.0));
    window.press(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    assert_eq!(look(&mut window, clip), (40.0, 0.0));

    // Непринятое осталось в ветке и ждёт.
    wait(&mut window);
    open_menu(&mut window);
    assert!(is_shown(&window, "Bright, 1 ahead"));
}

#[test]
fn a_dispute_is_decided_either_way() {
    for (answer, expected) in [("Keep mine · 70%", 70.0), ("Take theirs · 40%", 40.0)] {
        let mut window = Window::new();
        let clip = window.video(0);
        make(&mut window, "Bright");
        edit(&mut window, fading(clip, 40.0));
        edit(&mut window, style(clip, StyleParameter::Rotation, 15.0));
        window.app().show_variant(VariantId::MAIN);
        edit(&mut window, fading(clip, 70.0));
        open_changes(&mut window, "Bright");
        assert!(is_shown(&window, "changed in both"));
        assert!(is_shown(&window, "Opacity was 100% in the common version"));
        let mark = window.app().state.variants.mark_of(clip);
        assert_eq!(mark, Some(ClipMark::Disputed));
        assert!(!is_shown(&window, "Take 1 change"), "спор ещё не решён");
        window.click("1 left to decide");
        assert_eq!(
            look(&mut window, clip),
            (70.0, 0.0),
            "кнопка только ведёт к спору"
        );
        window.click(answer);
        wait(&mut window);
        let count = if expected == 40.0 {
            "2 changes"
        } else {
            "1 change"
        };
        window.click(&format!("Take {count}"));
        assert_eq!(look(&mut window, clip), (expected, 15.0), "{answer}");
        window.press(Modifiers::CTRL, Key::Z);
        assert_eq!(look(&mut window, clip), (70.0, 0.0), "{answer}: один шаг");
    }
}

/// Чужая программа работает в своей ветке, а человек — в своей: счёт у её ветки растёт сам, без щелчка.
#[test]
fn news_of_a_helper_grow_by_themselves() {
    let mut window = Window::new();
    let clip = window.video(0);
    let (session, link) = neighbour(&mut window);
    grown_by(&session, link);
    wait(&mut window);
    open_menu(&mut window);
    assert!(is_shown(&window, "Helper's cut"));
    assert!(!is_shown(&window, "new"));
    work((&session, link), fading(clip, 40.0));
    wait(&mut window);
    assert!(is_shown(&window, "Helper's cut, 1 new"));
    let turn = style(clip, StyleParameter::Rotation, 15.0);
    work((&session, link), turn);
    wait(&mut window);
    assert!(is_shown(&window, "Helper's cut, 2 new"));
    assert_eq!(
        look(&mut window, clip),
        (UNTOUCHED, 0.0),
        "проект не тронут"
    );
}

#[test]
fn a_branch_removed_beside_closes_its_panel() {
    let mut window = Window::new();
    let clip = window.video(0);
    let (session, link) = neighbour(&mut window);
    let made = grown_by(&session, link);
    work((&session, link), fading(clip, 40.0));
    wait(&mut window);
    open_changes(&mut window, "Helper's cut");
    assert!(is_shown(&window, "opacity 100% → 40%"));
    let wanted = removal(&session, link, made);
    session.remove_variant(link, wanted).unwrap();
    // Кадра с тех пор не было: нажатое сейчас метит в убранную.
    window.click("Take 1 change");
    wait(&mut window);
    assert!(window.app().state.variants.taking.is_none());
    assert!(notice(&mut window).contains("“Helper's cut” was removed"));
    assert_eq!(look(&mut window, clip).0, UNTOUCHED);
}

/// Ветка ушла вперёд, а окно об этом ещё не знает: берут то, что человек видел.
#[test]
fn what_is_taken_is_what_was_seen() {
    let mut window = Window::new();
    let clip = window.video(0);
    let (session, link) = neighbour(&mut window);
    grown_by(&session, link);
    work((&session, link), fading(clip, 40.0));
    wait(&mut window);
    open_changes(&mut window, "Helper's cut");
    let turn = style(clip, StyleParameter::Rotation, 15.0);
    work((&session, link), turn);
    window.app().follow_variant_wish(VariantWish::Take);
    assert_eq!(look(&mut window, clip), (40.0, 0.0));
    assert!(notice(&mut window).starts_with("Took 1 change"));
}

/// Кнопку нажали, пока в списке была одна перемена, а отпустили, когда их стало две: на вторую человек не соглашался.
#[test]
fn news_under_a_pressed_button_are_not_taken() {
    let mut window = Window::new();
    let clip = window.video(0);
    let (session, link) = neighbour(&mut window);
    grown_by(&session, link);
    work((&session, link), fading(clip, 40.0));
    wait(&mut window);
    open_changes(&mut window, "Helper's cut");
    let at = window.harness.get_by_label("Take 1 change").rect().center();
    window.harness.event(egui::Event::PointerMoved(at));
    window.harness.event(primary(at, true));
    window.harness.step();
    let turn = style(clip, StyleParameter::Rotation, 15.0);
    work((&session, link), turn);
    wait(&mut window);
    window.harness.event(primary(at, false));
    window.settle();
    assert_eq!(look(&mut window, clip), (UNTOUCHED, 0.0));
    window.click("Take 2 changes");
    assert_eq!(look(&mut window, clip), (40.0, 15.0));
}

/// Человек правит свою ветку, не закрывая панели: сравнение пересчитывается, снятая галочка остаётся снятой.
#[test]
fn an_edit_under_the_open_panel_becomes_a_dispute() {
    let (mut window, clip, _) = compared();
    tick(&mut window, "Take rotation 0° → 15°");
    edit(&mut window, fading(clip, 70.0));
    wait(&mut window);
    assert!(is_shown(&window, "1 left to decide"));
    assert!(!is_ticked(&window, "Take talk.mp4"));
    window.click("Take theirs · 40%");
    wait(&mut window);
    window.click("Take 1 change");
    assert_eq!(look(&mut window, clip), (40.0, 0.0));
}

#[test]
fn an_empty_comparison_says_so() {
    let mut window = Window::new();
    make(&mut window, "Bright");
    open_changes(&mut window, "Bright");
    assert!(is_shown(&window, "Nothing to take"));
    let take = window
        .harness
        .get_by_label("Take changes. There is nothing to take.");
    assert!(take.accesskit_node().is_disabled());
}

/// Главная ушла вперёд, пока человек работал в своей ветке: свежее берут оттуда, никуда не уходя.
#[test]
fn fresh_work_of_the_main_is_taken_into_the_shown_branch() {
    let mut window = Window::new();
    let clip = window.video(0);
    let made = make(&mut window, "Bright");
    edit(&mut window, style(clip, StyleParameter::Rotation, 15.0));
    window.app().show_variant(VariantId::MAIN);
    edit(&mut window, fading(clip, 40.0));
    window.app().show_variant(made);
    open_changes(&mut window, "Main");
    assert_eq!(shown(&mut window), made);
    assert!(is_shown(&window, "Take changes from “Main”"));
    assert!(!is_shown(&window, "rotation"), "своё не предлагают");
    window.click("Take 1 change");
    assert_eq!(look(&mut window, clip), (40.0, 15.0));
    window.app().show_variant(VariantId::MAIN);
    assert_eq!(look(&mut window, clip), (40.0, 0.0));
}

/// Панель попросили открыть ещё раз: выбор, который в ней уже сделан, не пропадает.
#[test]
fn opening_the_open_panel_keeps_the_choice() {
    let (mut window, _, _) = compared();
    let rotation = "Take rotation 0° → 15°";
    tick(&mut window, rotation);
    open_changes(&mut window, "Bright");
    assert!(!is_ticked(&window, rotation));
}

/// Субтитры в ряд, каждый по полсекунды.
fn captions(count: u32) -> EditorCommand {
    let captions = (0..count).map(|number| {
        let start = 0.5 + f64::from(number);
        Caption {
            text: format!("Phrase {number}"),
            timeline: TimeRange::new(seconds(start), seconds(start + 0.5)).unwrap(),
            words: Default::default(),
        }
    });
    EditorCommand::PlaceCaptions {
        captions: captions.collect(),
        dress: Box::new(CaptionDress {
            text: TextPresentation::subtitle(SubtitleOrigin::Automatic),
            place: Default::default(),
            motions: Vec::new(),
        }),
    }
}

/// Семь субтитров: в ветке шесть чуть подвинуты, а последний убран.
fn with_moved_captions() -> (Window, Vec<ClipId>) {
    let mut window = Window::new();
    edit(&mut window, captions(7));
    let clips = window.clips(TrackKind::Text).into_iter();
    let clips: Vec<_> = clips.map(|clip| (clip.id(), clip.start())).collect();
    let tracks = window.app().document().tracks().to_vec();
    let track = tracks.iter().find(|track| track.kind() == TrackKind::Text);
    let to_track = track.unwrap().id();
    make(&mut window, "Caption helper");
    let (last, moved) = clips.split_last().unwrap();
    for (clip, start) in moved {
        let start = start.checked_add(seconds(0.2)).unwrap();
        let clip = *clip;
        edit(
            &mut window,
            EditorCommand::MoveClip {
                clip,
                to_track,
                start,
            },
        );
    }
    let delete = EditorCommand::DeleteClips {
        clips: vec![last.0],
        gap: GapPolicy::Keep,
        links: LinkPolicy::PreserveLinks,
    };
    edit(&mut window, delete);
    (window, clips.into_iter().map(|(clip, _)| clip).collect())
}

/// Субтитры правят десятками: в списке они одной строкой, под которой видно столько, сколько просил человек.
#[test]
fn a_long_group_folds_as_the_settings_ask() {
    let (mut window, clips) = with_moved_captions();
    open_changes(&mut window, "Caption helper");
    assert!(is_shown(&window, "Captions 6 moved, 1 removed"));
    assert!(is_shown(&window, "Take “Phrase 0” 0.2 s later"));
    assert!(!is_shown(&window, "“Phrase 4”"));
    window
        .app()
        .change_settings(|own| own.variants.changes_shown = 2);
    window.settle();
    assert!(!is_shown(&window, "“Phrase 2”"));
    window.click("+ 5 more");
    assert!(is_shown(&window, "Take “Phrase 6” removed"));
    let view = &window.app().state.variants;
    assert_eq!(view.mark_of(clips[0]), Some(ClipMark::Changed));
    assert_eq!(view.mark_of(clips[6]), Some(ClipMark::Removed));
    // Один субтитр решили не убирать: принимаются остальные шесть.
    tick(&mut window, "Take “Phrase 6” removed");
    window.click("Take 6 changes");
    let starts = window.spans(TrackKind::Text);
    assert_eq!(starts.len(), 7);
    assert!((starts[0].0 - 0.7).abs() < 1e-6, "{starts:?}");
    window.press(Modifiers::CTRL, Key::Z);
    assert!((window.spans(TrackKind::Text)[0].0 - 0.5).abs() < 1e-6);
}

/// Снимает по одной все галочки с такой подписью: снятая могла увести за собой и соседнюю.
fn untick_every(window: &mut Window, label: &str) {
    let ticked = |window: &Window| {
        let mut nodes = window.harness.get_all_by_label(label);
        let on = Some(egui::accesskit::Toggled::True);
        let node = nodes.find(|node| node.accesskit_node().toggled() == on)?;
        Some(node.rect().center())
    };
    while let Some(at) = ticked(window) {
        window.click_at(at, PRIMARY, NONE);
        wait(window);
    }
}

/// Переход без разреза, на котором он стоит, не живёт. Разрез сняли — остаётся и он. Переход отметили рукой — разрез едет
/// следом, и об этом сказано до нажатия.
#[test]
fn the_last_hand_wins_and_company_is_named_before_the_click() {
    let mut window = Window::new();
    let clip = window.video(0);
    make(&mut window, "Bright");
    let split = EditorCommand::SplitClips {
        clips: vec![clip],
        at: seconds(4.0),
        links: LinkPolicy::IgnoreLinks,
    };
    edit(&mut window, split);
    let dissolve = EditorCommand::AddTransition {
        joint: cut(clip, window.video(1)),
        duration: seconds(1.0),
        kind: transition("cross_dissolve"),
    };
    edit(&mut window, dissolve);
    open_changes(&mut window, "Bright");
    assert!(is_shown(&window, "Take 3 changes"));
    untick_every(&mut window, "Take talk.mp4");
    assert!(!is_ticked(&window, "Take Cross dissolve"));
    assert!(is_shown(&window, "talk.mp4 and Cross dissolve stay too."));
    let take = window
        .harness
        .get_by_label("Take changes. Nothing here lives without what you left out.");
    assert!(take.accesskit_node().is_disabled());

    tick(&mut window, "Take Cross dissolve");
    assert!(is_ticked(&window, "Take Cross dissolve"));
    assert!(is_shown(&window, "Also comes along: talk.mp4"));
    // Вторую половину клипа рукой не трогали: с переходом вернулась и она.
    window.click("Take 2 changes");
    assert_eq!(window.spans(TrackKind::Video), [(0.0, 4.0), (4.0, 8.0)]);
    assert_eq!(window.app().document().transitions().len(), 1);
}

/// Галочка у убранной музыки: так зовут её клип.
const MUSIC: &str = "Take sound";

/// Окно с музыкой на своей дорожке, а в ветке музыку убрали, и дорожка ушла вместе с ней. Клип с видео ещё и поблёк.
fn without_music() -> (Window, ClipId, String) {
    let mut window = Window::new();
    let track = super::sound_tests::add_sound(&mut window, "/tmp/wind.wav");
    let (music, name) = {
        let document = window.app().document();
        let mut tracks = document.tracks().iter();
        let track = tracks.find(|own| own.id() == track).unwrap();
        (track.clips()[0].id(), track.name().to_owned())
    };
    let clip = window.video(0);
    make(&mut window, "Bright");
    edit(&mut window, fading(clip, 40.0));
    let delete = EditorCommand::DeleteClips {
        clips: vec![music],
        gap: GapPolicy::Keep,
        links: LinkPolicy::PreserveLinks,
    };
    edit(&mut window, delete);
    open_changes(&mut window, "Bright");
    (window, music, format!("Track {name}"))
}

/// Музыку решили не убирать. Её дорожку рукой не трогали — она остаётся вместе с музыкой, и об этом сказано.
#[test]
fn a_refused_change_keeps_what_cannot_go_without_it() {
    let (mut window, music, track) = without_music();
    let take_track = format!("Take {track}");
    assert!(is_ticked(&window, &take_track));
    tick(&mut window, MUSIC);
    assert!(!is_ticked(&window, &take_track));
    assert!(is_shown(&window, &format!("{track} stays too.")));
    assert!(!is_shown(&window, "Also comes along"));
    window.click("Take 1 change");
    let document = window.app().document();
    assert!(document.clip(music).is_some());
    assert_eq!(document.tracks().len(), 3);
    let clip = window.video(0);
    assert_eq!(look(&mut window, clip).0, 40.0, "остальное взяли");
}

/// Рукой сняли саму дорожку: последний клип унёс бы её с собой, поэтому остаётся и он.
#[test]
fn a_kept_track_keeps_its_clip() {
    let (mut window, music, track) = without_music();
    tick(&mut window, &format!("Take {track}"));
    assert!(!is_ticked(&window, MUSIC));
    assert!(is_shown(&window, "sound stays too."));
    // Музыку всё-таки убирают: рука сильнее, и дорожка едет следом.
    tick(&mut window, MUSIC);
    assert!(is_shown(&window, &format!("Also comes along: {track}.")));
    window.click("Take 2 changes");
    let document = window.app().document();
    assert!(document.clip(music).is_none());
    assert_eq!(document.tracks().len(), 2);
}

/// Дорожку тем временем убавили рукой. Музыка уходит, а дорожка остаётся со своей громкостью: терять настройку никто не просил.
/// Панель говорит об этом ещё до нажатия.
#[test]
fn a_tuned_track_stays_when_its_clip_goes() {
    let (mut window, music, name) = without_music();
    let document = window.app().document();
    let track = document.track_of_clip(music).unwrap().id();
    let state = TrackState::Volume(Volume::from_db(-6.0));
    edit(&mut window, EditorCommand::SetTrackState { track, state });
    wait(&mut window);
    assert!(is_shown(&window, &format!("{name} stays too.")));
    window.click("Take 2 changes");
    let document = window.app().document();
    assert!(document.clip(music).is_none());
    let kept = document.track(track).unwrap();
    assert!(kept.clips().is_empty());
    assert_eq!(kept.mix().volume, Volume::from_db(-6.0));
}

/// Пока глаз держат, плеер рисует ту ветку, а документ на экране прежний. Короткий щелчок оставляет показ включённым.
#[test]
fn the_eye_shows_the_branch_in_the_player_only() {
    let (mut window, clip, _) = compared();
    assert_eq!(played(&mut window, clip), 1.0);
    let eye = window
        .harness
        .get_by_label_contains("Show this variant")
        .rect();
    window
        .harness
        .event(egui::Event::PointerMoved(eye.center()));
    window.harness.event(primary(eye.center(), true));
    window.settle();
    assert_eq!(played(&mut window, clip), PEEKED);
    assert_eq!(look(&mut window, clip), (UNTOUCHED, 0.0));
    // Держат дольше щелчка — отпустили, и вернулось своё.
    for _ in 0..90 {
        window.harness.step();
    }
    window.harness.event(primary(eye.center(), false));
    window.settle();
    assert_eq!(played(&mut window, clip), 1.0);
    window.click_at(eye.center(), PRIMARY, NONE);
    assert_eq!(played(&mut window, clip), PEEKED, "оставили включённым");
    window.press(NONE, Key::Escape);
    window.settle();
    assert!(window.app().state.variants.taking.is_none());
    assert_eq!(played(&mut window, clip), 1.0, "панель закрыли — глаз тоже");
}

/// Рамка и пунктиры принадлежат нынешней ветке: над кадром другой их нет, и рука там ничего не сдвинет.
#[test]
fn frames_and_grips_hide_while_another_branch_is_seen() {
    let (mut window, clip, _) = compared();
    window.app().state.select_clip(clip);
    window.settle();
    let frame = window.harness.get_by_label("Project frame").rect();
    let outlines = |window: &Window| {
        let config = crate::config::AppConfig::default();
        let shapes = &window.harness.output().shapes;
        let drawn = shapes.iter().filter(|shape| {
            let is_inside = frame.contains_rect(shape.shape.visual_bounding_rect());
            let ink = match &shape.shape {
                egui::Shape::LineSegment { stroke, .. } => stroke.color,
                egui::Shape::Rect(rect) => rect.stroke.color,
                _ => return false,
            };
            is_inside && ink == config.theme.accent
        });
        drawn.count()
    };
    let place = |window: &mut Window| {
        let style = window.app().document().clip(clip).unwrap().style();
        (style.pos_x, style.pos_y)
    };
    let was = place(&mut window);
    assert!(outlines(&window) > 0, "рамка выделенного клипа");
    let eye = window.harness.get_by_label_contains("Show this variant");
    let eye = eye.rect().center();
    window.click_at(eye, PRIMARY, NONE);
    assert_eq!(outlines(&window), 0);
    assert!(window.harness.query_by_label("Project frame").is_none());
    let drag = |window: &mut Window| {
        let from = frame.center();
        window.harness.event(egui::Event::PointerMoved(from));
        window.harness.event(primary(from, true));
        window.harness.step();
        for step in 1..=4 {
            let at = from + Vec2::new(10.0 * step as f32, 0.0);
            window.harness.event(egui::Event::PointerMoved(at));
            window.harness.step();
        }
        let end = from + Vec2::new(40.0, 0.0);
        window.harness.event(primary(end, false));
        window.settle();
    };
    drag(&mut window);
    assert_eq!(place(&mut window), was);
    // Отпустили глаз — и рамка, и рука на месте.
    window.click_at(eye, PRIMARY, NONE);
    assert!(outlines(&window) > 0);
    drag(&mut window);
    assert_ne!(place(&mut window), was);
}

/// Щелчок по словам ведёт к месту и выделяет клип, но выбора не меняет.
#[test]
fn a_click_on_a_change_leads_to_it() {
    let (mut window, clip, _) = compared();
    window.seek(6.0);
    window.app().state.clear_selection();
    window.click("opacity 100% → 40%");
    assert!(window.app().state.is_clip_selected(clip));
    let playhead = window.app().state.player.playhead();
    assert_eq!(playhead, crate::model::time::Time::ZERO);
    assert!(is_shown(&window, "Take 2 changes"));
}

#[test]
fn ticks_answer_to_the_keyboard() {
    let (mut window, _, _) = compared();
    let label = "Take opacity 100% → 40%";
    window
        .harness
        .get_by_role_and_label(Role::CheckBox, label)
        .focus();
    window.settle();
    let tool = window.app().state.timeline.tool;
    window.press(NONE, Key::Space);
    wait(&mut window);
    assert!(!is_ticked(&window, label));
    assert!(!window.app().state.player.is_playing(), "пробел — галочке");
    window.press(NONE, Key::Tab);
    window.press(NONE, Key::Tab);
    window.press(NONE, Key::Space);
    wait(&mut window);
    assert!(!is_ticked(&window, "Take rotation 0° → 15°"));
    assert_eq!(window.app().state.timeline.tool, tool);
    assert_eq!(tool, TimelineTool::Select);
}

/// Спрятанный инспектор возвращается: иначе панель открылась бы невидимой.
#[test]
fn the_panel_opens_even_if_its_place_was_hidden() {
    let mut window = Window::new();
    let clip = window.video(0);
    make(&mut window, "Bright");
    edit(&mut window, fading(clip, 40.0));
    window.app().workspace.toggle_panel(PanelId::Inspector);
    window.settle();
    open_changes(&mut window, "Bright");
    assert!(is_shown(&window, "opacity 100% → 40%"));
}

/// В самом узком окне ни меню, ни панель не выходят за край и не накрывают соседей.
#[test]
fn everything_fits_a_narrow_window() {
    const NAME: &str = "A very long name of a variant that nobody will ever read to the end";
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(960.0, 640.0));
    window.settle();
    let clip = window.video(0);
    make(&mut window, NAME);
    edit(&mut window, fading(clip, 40.0));
    window.app().show_variant(VariantId::MAIN);
    edit(&mut window, fading(clip, 70.0));
    open_changes(&mut window, NAME);
    let screen = window.harness.ctx.content_rect();
    let button = window.harness.get_by_label("Variant: Main").rect();
    let export = window.harness.get_by_label("Export").rect();
    assert!(button.right() < export.left(), "{button:?} {export:?}");
    for words in [
        "Take changes from",
        "Keep mine",
        "Take theirs",
        "1 left to decide",
        "Close the",
    ] {
        let place = window.harness.get_by_label_contains(words).rect();
        assert!(screen.contains_rect(place), "{words}: {place:?}");
    }
    open_menu(&mut window);
    let label = format!("{NAME}, 1 ahead");
    let row = window.harness.get_by_label_contains(&label);
    assert!(screen.contains_rect(row.rect()));
}

/// Сравнение упало — окно говорит об этом и работает дальше, а не ждёт вечно.
#[test]
fn a_broken_comparison_is_told_once() {
    let mut window = Window::new();
    let clip = window.video(0);
    make(&mut window, "Bright");
    let (session, link) = window.app().controller.line_for_reading();
    let falling = Comparer::start(session, link, || panic!("так и задумано")).unwrap();
    window.app().variants.compare_with(falling);
    open_menu(&mut window);
    window.click("More about Bright");
    window.click("Take changes…");
    let until = Instant::now() + PATIENCE;
    while !is_shown(&window, "Variants cannot be compared") {
        assert!(Instant::now() < until, "о падении молчат");
        std::thread::sleep(Duration::from_millis(1));
        window.harness.step();
    }
    window.app().state.last_notice = None;
    edit(&mut window, fading(clip, 40.0));
    assert!(!notice(&mut window).contains("cannot be compared"));
    assert_eq!(look(&mut window, clip).0, 40.0);
    assert!(!window.app().variants.is_waiting());
}

/// Другой проект — другие ветки: ответ о прежнем к нему не относится.
#[test]
fn another_project_starts_without_the_old_panel() {
    let (mut window, _, _) = compared();
    let document = window.app().document().clone();
    window
        .app()
        .replace_document(document, crate::editor::DocumentOrigin::New);
    wait(&mut window);
    assert!(window.app().state.variants.taking.is_none());
    assert!(!is_shown(&window, "Variant: "));
}
