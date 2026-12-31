//! Таблицы цвета из папки глазами человека: положил файл — появилась плитка, навёл — видно в
//! кадре, нажал — таблица на клипе.
use super::{
    creative_actions::EffectDestination,
    effect_tiles::{EffectTiles, fake::PlainPainter},
    own_effects::tests::Shop,
};
use crate::{
    app::editing_tests::Window,
    editor::{EditorAction, EditorCommand},
    library::{CardKey, CreativeEntry, LibraryTab},
    model::{creative::EffectKind, ids::ClipId, source_color::SourceColor},
    state::{
        effect_tile::{EffectTile, TileKey},
        last_choice::LastChoice,
    },
    ui::timeline::CreativeDrop,
};
use color::{LutInput, Profile};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use std::sync::Arc;

const CUBE: &str = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";

/// Открытая вкладка цвета, папка с файлами `files` и готовые плитки.
fn shop(files: &[(&str, &str)]) -> Shop {
    let mut shop = Shop::new();
    let app = shop.window.app();
    app.effect_tiles = EffectTiles::start(Box::new(PlainPainter), Arc::new(|| {})).unwrap();
    app.state.library.tab = LibraryTab::Color;
    for (name, text) in files {
        let path = shop.effects().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let count = files.len();
    shop.wait("таблицы", |window| {
        let state = &window.harness.state().state;
        let luts = state.effects.luts().all();
        let mut keys = luts.iter().map(|lut| TileKey::Lut(lut.key()));
        luts.len() == count && keys.all(|key| state.effect_tiles.contains_key(&key))
    });
    shop
}

fn select_first(shop: &mut Shop) -> ClipId {
    let clip = shop.window.video(0);
    shop.window.app().state.select_clip(clip);
    shop.window.settle();
    clip
}

/// Таблицы клипа: имя и вход.
fn tables(window: &mut Window, clip: ClipId) -> Vec<(String, LutInput)> {
    let clip = window.app().document().clip(clip).unwrap();
    let kinds = clip.effects().instances().iter().map(|item| item.kind());
    kinds
        .filter_map(|kind| match kind {
            EffectKind::Lut(lut) => Some((lut.table().name().to_owned(), lut.input())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_file_in_the_folder_is_a_tile_that_a_click_puts_on_the_clip() {
    let mut shop = shop(&[("Warm.cube", CUBE), ("Fuji/Film.cube", CUBE)]);
    assert!(Shop::has_tile(&shop.window, "Warm"));
    assert!(shop.window.harness.query_by_label("My LUTs").is_some());
    assert!(shop.window.harness.query_by_label("Fuji").is_some());
    let clip = select_first(&mut shop);
    let tile = shop
        .window
        .harness
        .get_by_role_and_label(Role::Button, "Film");
    tile.click();
    shop.window.settle();
    let expected = [("Film".to_owned(), LutInput::Screen)];
    assert_eq!(tables(&mut shop.window, clip), expected);
    assert_eq!(shop.drawn(clip), 1);

    std::fs::remove_dir_all(shop.effects().join("Fuji")).unwrap();
    shop.wait("плитки нет", |window| {
        !Shop::has_tile(window, "Film")
    });
    assert_eq!(shop.drawn(clip), 1, "в монтаже таблица остаётся");
}

#[test]
fn a_resting_pointer_shows_the_table_in_the_frame() {
    let mut shop = shop(&[("Warm.cube", CUBE)]);
    let clip = select_first(&mut shop);
    let tile = shop
        .window
        .harness
        .get_by_role_and_label(Role::Button, "Warm");
    let at = tile.rect().center();
    shop.window.harness.hover_at(at);
    shop.window.settle();
    let drawn = |window: &Window| {
        let timeline = window.harness.state().fake_playback().state();
        let shown = timeline.timeline.visual_clip(clip.value()).unwrap();
        shown.effects.at(shown.range.start).len()
    };
    // Файл читает отдельный поток.
    shop.wait("таблица в кадре", |window| drawn(window) == 1);
    assert!(tables(&mut shop.window, clip).is_empty());
    assert!(!shop.window.app().controller.can_undo());

    shop.window.harness.hover_at(egui::pos2(700.0, 20.0));
    shop.window.settle();
    assert_eq!(shop.drawn(clip), 0);
}

#[test]
fn a_dropped_log_table_gets_the_log_it_expects() {
    let mut shop = shop(&[("SLog3SGamut3.CineToLC-709.cube", CUBE)]);
    let clip = select_first(&mut shop);
    let app = shop.window.app();
    let color = EditorCommand::SetSourceColor {
        sources: vec![app.document().media_sources()[0].id()],
        color: SourceColor::Profile(Profile::SLog3Cine),
    };
    app.apply_actions(vec![EditorAction::Command(color)]);
    let entry = CreativeEntry::Lut(app.state.effects.luts().all()[0].key());
    let at = app.document().clip(clip).unwrap().start();
    app.apply_creative_drop(CreativeDrop::OnClip { entry, clip, at });
    app.follow_shelves();
    let found = tables(&mut shop.window, clip);
    assert_eq!(found[0].1, LutInput::Log(Profile::SLog3Cine));
}

#[test]
fn a_damaged_file_says_so_and_does_not_reach_the_clip() {
    let mut shop = shop(&[
        ("Broken.cube", "LUT_3D_SIZE 2\n0 0 0\n"),
        ("Fine.cube", CUBE),
    ]);
    let clip = select_first(&mut shop);
    let app = shop.window.app();
    let refused = app
        .state
        .effect_tiles
        .values()
        .filter_map(|tile| match tile {
            EffectTile::Refused(problem) => Some(problem.as_str()),
            EffectTile::Drawn { .. } => None,
        });
    let refused = refused.collect::<Vec<_>>();
    assert_eq!(
        refused,
        ["Broken.cube is damaged: the table is not complete."]
    );
    let tile = shop
        .window
        .harness
        .get_by_role_and_label(Role::Button, "Broken");
    tile.click();
    shop.window.settle();
    assert!(tables(&mut shop.window, clip).is_empty());
}

#[test]
fn a_table_can_lie_above_the_montage_and_a_missing_one_is_reported() {
    let mut shop = shop(&[("Warm.cube", CUBE)]);
    let app = shop.window.app();
    app.state.clear_selection();
    let key = app.state.effects.luts().all()[0].key();
    let tracks = app.document().tracks().len();
    app.add_library_lut(key);
    app.follow_shelves();
    assert_eq!(app.document().tracks().len(), tracks + 1);

    let gone = shop.effects().join("Warm.cube");
    std::fs::remove_file(&gone).unwrap();
    let app = shop.window.app();
    let clip = app.document().tracks()[0].clips()[0].id();
    let before = app.controller.revision();
    app.add_lut(EffectDestination::Clips(vec![clip]), gone);
    app.follow_shelves();
    assert_eq!(app.controller.revision(), before);
    let notice = app.state.last_notice.clone().unwrap();
    assert!(notice.contains("Warm.cube"), "{notice}");
}

/// Таблицу ещё читают, а человек уже выбрал карточку. Таблица легла на клип, а Delete по-прежнему о карточке.
#[test]
fn a_table_read_late_does_not_take_the_choice_away() {
    for chooses in [false, true] {
        let mut shop = shop(&[("Warm.cube", CUBE)]);
        let clip = select_first(&mut shop);
        let app = shop.window.app();
        let key = app.state.effects.luts().all()[0].key();
        app.add_library_lut(key);
        let source = app.document().media_sources()[0].id();
        let card = CardKey::Source(source);
        if chooses {
            app.state.library.select_tab(LibraryTab::Media);
            app.state.choose_card(card);
        }
        shop.wait("таблица на клипе", |window| {
            let document = window.harness.state().document();
            !document
                .clip(clip)
                .unwrap()
                .effects()
                .instances()
                .is_empty()
        });
        let last = shop.window.app().state.last_choice();
        if chooses {
            assert_eq!(last, LastChoice::Card(card));
        } else {
            assert!(matches!(last, LastChoice::Effect { .. }), "{last:?}");
        }
    }
}
