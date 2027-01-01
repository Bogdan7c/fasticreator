//! Меню эффекта глазами человека: пункт нажат — клип, папка и экран изменились как обещано.
use crate::{
    app::{
        own_effects::tests::{NAME, Shop},
        picker::FilePicker,
    },
    model::{
        creative::{EffectInstance, EffectKind},
        ids::ClipId,
    },
    state::effect_note::{EffectAction, EffectSubject},
    test_support::TempDir,
    ui::inspector::LivePreview,
};
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use std::path::PathBuf;

const MENU: &str = "More effect actions";

/// Окно с одним своим эффектом, стоящим на клипе.
fn shop_with_a_placed_effect() -> (Shop, ClipId) {
    let mut shop = Shop::new();
    shop.window.app().folder_opener = |_, _| Ok(());
    shop.put(str::to_owned);
    shop.wait("плитка", |window| Shop::has_tile(window, NAME));
    let clip = shop.put_on_a_clip();
    (shop, clip)
}

fn placed(shop: &Shop, clip: ClipId) -> EffectInstance {
    let document = shop.window.harness.state().controller.document();
    document.clip(clip).unwrap().effects().instances()[0].clone()
}

fn code_version(instance: &EffectInstance) -> Option<String> {
    let settings = instance.kind().settings().unwrap();
    settings.effect().version().map(str::to_owned)
}

fn choose(shop: &mut Shop, row: &str) {
    shop.window.click(MENU);
    shop.window.click(row);
    shop.window.settle();
}

/// Новая версия: другой номер и ещё одна ручка.
fn next_version(text: &str) -> String {
    let knob = "[[knob]]\nid = \"extra\"\nname = \"Extra\"\nabout = \"Extra\"\n\
                type = \"boolean\"\ndefault = true\n\n";
    let text = text.replacen("[[pass]]", &format!("{knob}[[pass]]"), 1);
    // Поля эффекта стоят до первой таблицы.
    format!("version = \"9.0\"\n{text}")
}

/// Первая числовая ручка сдвинута с заводского места.
fn turn_a_knob(shop: &mut Shop, clip: ClipId) -> EffectKind {
    let before = placed(shop, clip);
    let settings = before.kind().settings().unwrap();
    let knob = settings.effect().knobs().iter().find_map(|knob| {
        let kind = before.kind().with_value(knob.id(), &0.25_f32.into())?;
        (&kind != before.kind()).then_some(kind)
    });
    let kind = knob.expect("у образца есть числовая ручка");
    shop.window
        .app()
        .change_effect(crate::editor::EditorCommand::SetClipEffectKind {
            clip,
            effect: before.id(),
            kind: kind.clone(),
        });
    kind
}

#[test]
fn a_new_version_waits_for_the_button_and_keeps_the_settings() {
    let (mut shop, clip) = shop_with_a_placed_effect();
    let tuned = turn_a_knob(&mut shop, clip);
    let old = code_version(&placed(&shop, clip));
    shop.put(next_version);
    shop.wait("кнопка обновления", |window| {
        window.harness.query_by_label("Update").is_some()
    });
    assert_eq!(code_version(&placed(&shop, clip)), old, "сам не меняется");

    let at = shop.window.harness.get_by_label("Update").rect().center();
    shop.window.harness.hover_at(at);
    shop.window.settle();
    let preview = shop.window.harness.state().preview.clone();
    assert!(matches!(preview, Some(LivePreview::Edit(_))));
    assert_eq!(code_version(&placed(&shop, clip)), old, "это только показ");
    shop.window.click("Update");
    shop.window.settle();
    let updated = placed(&shop, clip);
    assert_eq!(code_version(&updated).as_deref(), Some("9.0"));
    for knob in tuned.settings().unwrap().effect().knobs() {
        let value = |kind: &EffectKind| kind.settings().unwrap().value(knob.id()).cloned();
        assert_eq!(value(updated.kind()), value(&tuned), "{}", knob.name());
    }
    assert_eq!(shop.drawn(clip), 1);
    assert!(shop.window.harness.query_by_label("Update").is_none());

    shop.window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(code_version(&placed(&shop, clip)), old, "одна отмена");
}

/// Одна кнопка меняет код у всех таких эффектов проекта, и одна отмена возвращает прежний всем.
#[test]
fn a_new_version_is_given_to_every_clip_at_once() {
    let (mut shop, first) = shop_with_a_placed_effect();
    shop.window.seek(2.0);
    shop.window.press(Modifiers::CTRL, Key::B);
    let second = shop.window.video(1);
    assert_ne!(first, second);
    shop.window.app().state.select_clip(first);
    let old = code_version(&placed(&shop, first));
    shop.put(next_version);
    shop.wait("кнопка обновления", |window| {
        window.harness.query_by_label("Update").is_some()
    });
    choose(&mut shop, "Update everywhere");
    for clip in [first, second] {
        let now = code_version(&placed(&shop, clip));
        assert_eq!(now.as_deref(), Some("9.0"));
    }
    shop.window.press(Modifiers::CTRL, Key::Z);
    for clip in [first, second] {
        assert_eq!(code_version(&placed(&shop, clip)), old, "одна отмена");
    }
}

#[test]
fn a_copy_replaces_the_original_on_the_clip_and_becomes_a_tile() {
    let (mut shop, clip) = shop_with_a_placed_effect();
    let tuned = turn_a_knob(&mut shop, clip);
    choose(&mut shop, "Duplicate and edit");
    let copy = placed(&shop, clip);
    let name = format!("{NAME} copy");
    assert_eq!(copy.kind().label(), name);
    let values = |kind: &EffectKind| kind.settings().unwrap().values().clone();
    assert_eq!(values(copy.kind()), values(&tuned));
    shop.wait("плитка копии", |window| {
        Shop::has_tile(window, &name)
    });
    let id = copy.kind().catalog_id().unwrap();
    let folder = shop.file(id.as_str());
    assert!(folder.join("effect.toml").is_file());

    // Копия копии тоже получает своё имя.
    choose(&mut shop, "Duplicate and edit");
    let second = placed(&shop, clip).kind().catalog_id().unwrap();
    assert_ne!(second, id);
}

#[test]
fn a_built_in_effect_can_be_taken_apart_too() {
    let mut shop = Shop::new();
    shop.window.app().folder_opener = |_, _| Ok(());
    let blur = effect_catalog::built_in::gaussian_blur().id();
    let subject = EffectSubject::Library(blur);
    let app = shop.window.app();
    app.apply_effect_action(subject, EffectAction::DuplicateAndEdit);
    shop.wait("копия встроенного", |window| {
        let own = window.harness.state().state.effects.own();
        own.iter().any(|own| own.effect().is_some())
    });
}

#[test]
fn an_effect_known_only_to_the_project_can_be_kept() {
    let (mut shop, _) = shop_with_a_placed_effect();
    std::fs::remove_dir_all(shop.file("flare")).unwrap();
    shop.wait("плитки нет", |window| !has_own(window));
    choose(&mut shop, "Save to library");
    shop.wait("эффект вернулся", has_own);
}

fn has_own(window: &crate::app::editing_tests::Window) -> bool {
    !window.harness.state().state.effects.own().is_empty()
}

#[test]
fn the_source_is_shown_and_closes_with_escape() {
    let (mut shop, _) = shop_with_a_placed_effect();
    choose(&mut shop, "View source");
    let source = shop.window.app().state.effect_source.clone().unwrap();
    assert_eq!(source.files[0].0, "effect.toml");
    let (shader, text) = source.files[1].clone();
    shop.window.click(&shader);
    shop.window.settle();
    let shown = shop.window.app().state.effect_source.clone().unwrap();
    assert_eq!(shown.shown_text(), text);
    shop.window.press(Modifiers::NONE, Key::Escape);
    shop.window.settle();
    assert!(shop.window.app().state.effect_source.is_none());
}

/// Человек, который на вопрос о папке отвечает `0`.
struct Exporter(PathBuf);

impl FilePicker for Exporter {
    fn pick_folder(&self) -> Option<PathBuf> {
        Some(self.0.clone())
    }
    fn pick_project_to_open(&self) -> Option<PathBuf> {
        None
    }
    fn pick_project_to_save(&self, _: &std::path::Path) -> Option<PathBuf> {
        None
    }
    fn pick_video_to_save(&self, _: &std::path::Path) -> Option<PathBuf> {
        None
    }
    fn pick_subtitles_to_save(&self, _: &std::path::Path) -> Option<PathBuf> {
        None
    }
    fn pick_font_file(&self) -> Option<PathBuf> {
        None
    }
    fn pick_lut_file(&self) -> Option<PathBuf> {
        None
    }
    fn pick_media_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

#[test]
fn an_exported_effect_is_a_complete_folder() {
    let (mut shop, clip) = shop_with_a_placed_effect();
    let outside = TempDir::new("effect-export");
    let picker = Exporter(outside.path().to_owned());
    shop.window.app().save.use_picker(Box::new(picker));
    choose(&mut shop, "Export effect…");
    let id = placed(&shop, clip).kind().catalog_id().unwrap();
    let folder = outside.file(id.as_str());
    shop.wait("папка", |_| folder.is_dir());
    let written = std::fs::read_to_string(folder.join("effect.toml")).unwrap();
    let instance = placed(&shop, clip);
    let settings = instance.kind().settings().unwrap();
    assert_eq!(written, settings.effect().files().description);
}

/// Набор сохраняется под именем, примеряется наведением, надевается щелчком и удаляется.
#[test]
fn a_preset_is_saved_tried_on_put_on_and_deleted() {
    let (mut shop, clip) = shop_with_a_placed_effect();
    let factory = placed(&shop, clip).kind().clone();
    let tuned = turn_a_knob(&mut shop, clip);
    shop.window.click(MENU);
    shop.window.settle();
    let is_name = |node: &egui_kittest::kittest::AccessKitNode<'_>| {
        node.placeholder() == Some("New preset name")
    };
    let field = shop.window.harness.get_by(is_name);
    field.focus();
    shop.window.settle();
    let typed = egui::Event::Text("Soft".to_owned());
    shop.window.harness.event(typed);
    shop.window.settle();
    shop.window.press(Modifiers::NONE, Key::Enter);
    let id = tuned.catalog_id().unwrap();
    let saved = |shop: &Shop| {
        shop.window
            .harness
            .state()
            .state
            .effect_presets
            .of(id)
            .len()
    };
    assert_eq!(saved(&shop), 1);

    choose(&mut shop, "Reset to defaults");
    assert_eq!(placed(&shop, clip).kind(), &factory);

    shop.window.click(MENU);
    shop.window.settle();
    let row = shop.window.harness.get_by_label("Soft").rect().center();
    shop.window.harness.hover_at(row);
    shop.window.settle();
    let preview = shop.window.harness.state().preview.clone();
    let shown = preview.expect("набор виден под мышью");
    let controller = &shop.window.harness.state().controller;
    let shown = shown.applied_to(
        controller.stored_document(),
        controller.place(),
        controller.knowledge(),
    );
    let shown = shown.clip(clip).unwrap().effects().instances()[0].clone();
    assert_eq!(shown.kind(), &tuned);
    assert_eq!(placed(&shop, clip).kind(), &factory, "это только показ");

    shop.window.click("Soft");
    shop.window.settle();
    assert_eq!(placed(&shop, clip).kind(), &tuned);
    shop.window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(placed(&shop, clip).kind(), &factory, "одна отмена");

    choose(&mut shop, "Delete preset Soft");
    assert_eq!(saved(&shop), 0);
}

#[test]
fn a_favorite_goes_to_the_top_and_is_remembered() {
    let (mut shop, _) = shop_with_a_placed_effect();
    let tile = shop
        .window
        .harness
        .get_by_role_and_label(egui::accesskit::Role::Button, NAME);
    let at = tile.rect().center();
    shop.window.harness.hover_at(at);
    shop.window.settle();
    assert!(shop.window.harness.query_by_label("Favorites").is_none());
    shop.window.click("Add to favorites");
    shop.window.settle();
    let app = shop.window.harness.state();
    assert_eq!(app.workspace.settings().favorite_effects.len(), 1);
    let heading = shop.window.harness.get_by_label("Favorites").rect();
    // Такая же подпись есть у вкладки инспектора, но она правее.
    let mut videos = shop.window.harness.get_all_by_label("Video");
    let video = videos.find(|node| node.rect().left() < heading.right());
    assert!(heading.top() < video.expect("нет раздела Video").rect().top());
    // Плитка теперь и в избранном, и на своём месте: снять можно с любой.
    let stars = shop
        .window
        .harness
        .get_all_by_label("Remove from favorites");
    assert_eq!(stars.count(), 2);
}
