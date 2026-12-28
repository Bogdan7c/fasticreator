//! Переходы глазами человека: плитка, склейка, ручки и свой переход из папки.
use super::{creative_tests::cut_video_app, editing_tests::Window, own_effects::tests::Shop};
use crate::{
    app::EditorApp,
    editor::{DocumentOrigin, EditorAction, EditorCommand},
    library::{CreativeEntry, EffectShelf, LibraryTab},
    model::{
        creative::{EffectKind, Transition},
        motion::Edge,
        project::Project,
        time::Time,
    },
    test_support::{knob, sample_transition_files, write_effect},
    ui::{inspector::LivePreview, timeline::CreativeDrop},
};
use effect_catalog::EffectFiles;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use media_engine::timeline::{Sides, Transition as EngineTransition};
use property::KnobValue;

const CURTAIN: &str = "Curtain";
const MENU: &str = "More effect actions";

/// Окно с двумя клипами, видео и звук которых разрезаны посередине.
fn cut(shop: &mut Shop) {
    let (app, clips) = cut_video_app();
    let document = app.document().clone();
    let window = shop.window.app();
    window.replace_document(document, DocumentOrigin::New);
    window.state.select_clip(clips[0]);
    window.state.library.tab = LibraryTab::Effects;
    window.state.library.effect_shelf = EffectShelf::Transitions;
    shop.window.settle();
}

fn put(shop: &Shop, change: impl Fn(&str) -> String) {
    let files = sample_transition_files();
    let shaders = files.shaders.iter();
    let shaders = shaders.map(|(name, text)| (name.as_str(), text.as_ref()));
    let files = EffectFiles::new(&change(&files.description), shaders);
    write_effect(&shop.folder.file("curtain"), &files);
}

fn click_tile(window: &mut Window, name: &str) {
    let named = window.harness.get_all_by_role_and_label(Role::Button, name);
    // Правее, в инспекторе, так же подписан вид выделенного перехода.
    let tile = named.min_by(|a, b| a.rect().left().total_cmp(&b.rect().left()));
    tile.unwrap().click();
    window.settle();
}

fn picture(app: &EditorApp) -> Transition {
    app.document().transitions()[0].clone()
}

/// Переходы, которые получил движок.
fn drawn(app: &EditorApp) -> Vec<EngineTransition> {
    let timeline = app.fake_playback().state().timeline.clone();
    let tracks = timeline.visual_tracks.iter();
    tracks.flat_map(|track| track.transitions.clone()).collect()
}

fn number(kind: &EffectKind, name: &str) -> f32 {
    let value = kind.settings().unwrap().value(knob(name)).unwrap();
    value.number().unwrap()
}

#[test]
fn a_knob_of_a_transition_turns_the_picture_and_is_undone_at_once() {
    let mut shop = Shop::new();
    cut(&mut shop);
    click_tile(&mut shop.window, "Slide");
    let window = &mut shop.window;
    let direction = |app: &EditorApp| {
        let settings = drawn(app)[0].settings.clone();
        let Some(KnobValue::Choice(way)) = settings.value(knob("direction")).cloned() else {
            panic!("направление — выбор из списка");
        };
        way.as_str().to_owned()
    };
    let before = direction(window.app());
    {
        let mut lists = window.harness.get_all_by_role(Role::ComboBox);
        let list = lists.find(|list| list.value().as_deref() == Some("Left"));
        list.expect("список направлений").click();
    }
    window.settle();
    window.click("Up");
    window.settle();
    assert_ne!(before, "up");
    assert_eq!(direction(window.app()), "up");

    // Та же плитка настройки не сбрасывает, другая приходит со своими.
    click_tile(window, "Slide");
    assert_eq!(direction(window.app()), "up");
    click_tile(window, "Blur");
    assert_eq!(picture(window.app()).kind().label(), "Blur");
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(direction(window.app()), "up");
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(direction(window.app()), before, "одна правка — одна отмена");
}

#[test]
fn a_style_under_the_pointer_is_shown_before_the_click() {
    let mut shop = Shop::new();
    cut(&mut shop);
    click_tile(&mut shop.window, "Cross dissolve");
    let window = &mut shop.window;
    // Плитка левее, кнопка выбора вида — в инспекторе.
    let styles = window
        .harness
        .get_all_by_role_and_label(Role::Button, "Cross dissolve")
        .max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .unwrap();
    styles.click();
    window.settle();
    let row = window
        .harness
        .get_all_by_role_and_label(Role::Button, "Wipe")
        .max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .unwrap()
        .rect()
        .center();
    window.harness.hover_at(row);
    window.settle();
    let preview = window.harness.state().preview.clone();
    assert!(matches!(preview, Some(LivePreview::Edit(_))), "{preview:?}");
    assert_eq!(drawn(window.app())[0].settings.effect().name(), "Wipe");
    assert_eq!(picture(window.app()).kind().label(), "Cross dissolve");
}

/// Весь путь своего перехода: папка, плитка на своей вкладке, склейка, новая версия, копия.
#[test]
fn an_own_transition_lives_like_a_built_in_one() {
    let mut shop = Shop::new();
    shop.window.app().folder_opener = |_, _| Ok(());
    cut(&mut shop);
    put(&shop, str::to_owned);
    shop.wait("плитка", |window| Shop::has_tile(window, CURTAIN));
    click_tile(&mut shop.window, CURTAIN);
    let shown = drawn(shop.window.app());
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].settings.effect().name(), CURTAIN);

    // Новая версия ждёт кнопки и сохраняет ручки.
    let app = shop.window.app();
    let placed = picture(app);
    let kind = placed.kind().with_value(knob("softness"), &55.0.into());
    let command = EditorCommand::SetTransitionKind {
        transition: placed.id(),
        kind: kind.unwrap(),
    };
    app.apply_actions(vec![EditorAction::Command(command)]);
    put(&shop, |text| format!("version = \"2.0\"\n{text}"));
    shop.wait("кнопка обновления", |window| {
        window.harness.query_by_label("Update").is_some()
    });
    let version = |app: &EditorApp| {
        let kind = picture(app).kind().clone();
        let version = kind.settings().unwrap().effect().version();
        version.map(str::to_owned)
    };
    assert_eq!(version(shop.window.app()), None);
    shop.window.click("Update");
    shop.window.settle();
    assert_eq!(version(shop.window.app()).as_deref(), Some("2.0"));
    assert_eq!(number(picture(shop.window.app()).kind(), "softness"), 55.0);

    // Копия встаёт на ту же склейку.
    shop.window.click(MENU);
    shop.window.click("Duplicate and edit");
    shop.window.settle();
    let copy = picture(shop.window.app());
    assert_eq!(copy.kind().label(), "Curtain copy");
    assert_eq!(number(copy.kind(), "softness"), 55.0);
    shop.wait("копия нарисована", |window| {
        drawn(window.harness.state())
            .first()
            .is_some_and(|it| it.settings.effect().name() == "Curtain copy")
    });

    // Переход лежит на своей полке: среди эффектов клипа его нет.
    let shows = |shop: &mut Shop, shelf| {
        shop.window.app().state.library.effect_shelf = shelf;
        shop.window.settle();
        Shop::has_tile(&shop.window, CURTAIN)
    };
    assert!(!shows(&mut shop, EffectShelf::Picture));
    assert!(shows(&mut shop, EffectShelf::Transitions));
}

/// Имя встроенного перехода своим не занять: плитка показывала бы не то, что ложится на склейку.
#[test]
fn an_own_folder_cannot_take_the_name_of_a_built_in_transition() {
    let mut shop = Shop::new();
    put(&shop, |text| text.replace("\"curtain\"", "\"wipe\""));
    shop.wait("отказ", |window| {
        let own = window.harness.state().state.effects.own().first();
        own.is_some_and(|own| own.problem().is_some())
    });
    let own = &shop.window.app().state.effects.own()[0];
    assert!(
        own.problem()
            .unwrap()
            .text
            .contains("belongs to a built-in")
    );
    assert!(own.effect().is_none());
}

/// Титр сам по себе: плитка библиотеки ставит переход на его начало, бросок у конца — на конец. Это
/// движения самого клипа, и тянет их ручка в углу клипа.
#[test]
fn a_lone_title_gets_an_entrance_and_an_exit() {
    let mut shop = Shop::new();
    let window = &mut shop.window;
    window
        .app()
        .replace_document(Project::new(Default::default()), DocumentOrigin::New);
    window.app().create_title();
    window.app().state.library.tab = LibraryTab::Effects;
    window.app().state.library.effect_shelf = EffectShelf::Transitions;
    window.settle();
    let title = window.app().document().tracks()[0].clips()[0].clone();
    window.app().state.select_clip(title.id());
    window.settle();
    click_tile(window, "Slide");
    let near_end = Time::from_ticks(title.end().ticks() - 1);
    let wipe = CreativeEntry::Transition(knob("wipe"));
    window.app().apply_creative_drop(CreativeDrop::OnClip {
        entry: wipe,
        clip: title.id(),
        at: near_end,
    });
    window.settle();
    assert!(window.app().document().transitions().is_empty());
    let shown = drawn(window.app());
    let id = title.id().value();
    assert_eq!(shown[0].sides, Sides::Entrance(id));
    assert_eq!(shown[1].sides, Sides::Exit(id));
    let bounds = |shown: &EngineTransition| {
        [shown.range.start, shown.range.end].map(|time| time.as_secs_f64())
    };
    let [start, end] = [title.start(), title.end()].map(|time| time.as_secs_f64());
    assert_eq!(bounds(&shown[0])[0], start);
    assert_eq!(bounds(&shown[1])[1], end);

    // Та же плитка ещё раз меняет вид перехода, но не его длину.
    let length = |window: &mut Window| {
        let clip = window.app().document().clip(title.id()).unwrap();
        clip.edge_motion(Edge::In).as_secs_f64()
    };
    // Ручки видны, пока мышь на клипе.
    let handle = |window: &mut Window, name: &str| {
        let chips = window.harness.get_all_by_label_contains("Title");
        let chip = chips.max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
        let middle = chip.unwrap().rect().center();
        window.harness.hover_at(middle);
        window.settle();
        let handle = window.harness.get_by_role_and_label(Role::Button, name);
        handle.rect().center()
    };
    let from = handle(window, "Slide in");
    window.harness.drag_at(from);
    window.settle();
    for step in 1..=4 {
        window
            .harness
            .hover_at(from + egui::vec2(5.0 * step as f32, 0.0));
        window.settle();
    }
    window.harness.drop_at(from + egui::vec2(20.0, 0.0));
    window.settle();
    let stretched = length(window);
    assert!(stretched > 1.05, "ручка дотянула до {stretched} с");
    window.app().state.select_clip(title.id());
    window.settle();
    click_tile(window, "Wipe");
    assert_eq!(length(window), stretched);
    let names = |window: &mut Window| {
        let clip = window.app().document().clip(title.id()).unwrap();
        clip.motions().as_slice().len()
    };
    assert_eq!(names(window), 2);
    handle(window, "Wipe in");
}
