//! Эффект под мышью глазами человека: виден в кадре, но не в документе.
use crate::{
    app::{editing_tests::Window, own_effects::tests::Shop},
    editor::DocumentOrigin,
    model::{
        ids::ClipId,
        media::MediaKind,
        project::{ClipSpec, Speed, TrackKind},
        time::Time,
    },
    test_support::DirectEdits as _,
};
use egui::{Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable as _;

const BLUR: &str = "Gaussian blur";

fn point_at_tile(window: &mut Window, name: &str) {
    let tile = window.harness.get_by_role_and_label(Role::Button, name);
    let at = tile.rect().center();
    window.harness.hover_at(at);
    window.settle();
}

fn leave(window: &mut Window) {
    window.harness.hover_at(egui::pos2(700.0, 20.0));
    window.settle();
}

/// Слои эффектов, которые получил движок поверх монтажа.
fn layers(window: &Window) -> usize {
    let playback = window.harness.state().fake_playback();
    let timeline = playback.state().timeline.clone();
    let tracks = timeline.visual_tracks.iter();
    let clips = tracks.flat_map(|track| track.clips.iter());
    clips
        .filter(|clip| {
            matches!(
                clip.content,
                media_engine::timeline::VisualContent::Adjustment
            )
        })
        .count()
}

fn select_first(shop: &mut Shop) -> ClipId {
    let clip = shop.window.video(0);
    shop.window.app().state.select_clip(clip);
    shop.window.settle();
    clip
}

#[test]
fn a_tile_shows_its_effect_while_the_pointer_rests_on_it() {
    let mut shop = Shop::new();
    let clip = select_first(&mut shop);
    let revision = shop.window.app().controller.revision();
    point_at_tile(&mut shop.window, BLUR);
    assert_eq!(shop.drawn(clip), 1);

    // Alt — «как было».
    shop.window
        .harness
        .event(egui::Event::ModifiersChanged(Modifiers::ALT));
    shop.window.settle();
    assert_eq!(shop.drawn(clip), 0);
    shop.window
        .harness
        .event(egui::Event::ModifiersChanged(Modifiers::NONE));
    shop.window.settle();
    assert_eq!(shop.drawn(clip), 1);

    leave(&mut shop.window);
    assert_eq!(shop.drawn(clip), 0, "мышь ушла — кадр прежний");
    assert_eq!(shop.window.app().controller.revision(), revision);
    assert!(!shop.window.app().controller.can_undo());
}

#[test]
fn a_click_puts_the_effect_once_and_ends_the_preview() {
    let mut shop = Shop::new();
    let clip = select_first(&mut shop);
    point_at_tile(&mut shop.window, BLUR);
    let tile = shop
        .window
        .harness
        .get_by_role_and_label(Role::Button, BLUR);
    tile.click();
    shop.window.settle();
    shop.window.settle();
    assert_eq!(shop.drawn(clip), 1, "поставленный эффект не удвоен показом");
}

#[test]
fn without_a_clip_in_the_frame_the_whole_picture_shows_the_effect() {
    let mut shop = Shop::new();
    shop.window.app().state.clear_selection();
    shop.window.settle();
    let before = layers(&shop.window);
    point_at_tile(&mut shop.window, BLUR);
    assert_eq!(layers(&shop.window), before + 1);
    leave(&mut shop.window);
    assert_eq!(layers(&shop.window), before);
}

#[test]
fn hover_previews_can_be_switched_off_and_the_choice_is_kept() {
    let mut shop = Shop::new();
    let clip = select_first(&mut shop);
    shop.window.click("Preview options");
    shop.window.click("Preview effects on hover");
    assert!(!shop.window.app().workspace.settings().hover_previews);
    point_at_tile(&mut shop.window, BLUR);
    assert_eq!(shop.drawn(clip), 0);
}

#[test]
fn a_tile_shows_its_effect_on_every_selected_clip_of_the_frame() {
    let mut shop = Shop::new();
    // Две картинки друг над другом: обе под курсором плеера.
    let lower = shop.window.video(0);
    let mut project = shop.window.app().document().clone();
    let spec = project.clip(lower).unwrap();
    let media = spec.media_source().unwrap();
    let range = spec.timeline();
    let track = project.add_track(TrackKind::Video, "V9");
    let video = MediaKind::Video;
    let speed = Speed::NORMAL;
    let spec = ClipSpec::media_stream("over", media, video, range, Time::ZERO, speed);
    let upper = project.add_clip(track, spec).unwrap();
    shop.window
        .app()
        .replace_document(project, DocumentOrigin::New);
    shop.window
        .app()
        .state
        .set_selection(&[lower, upper], false);
    shop.window.settle();
    let revision = shop.window.app().controller.revision();
    point_at_tile(&mut shop.window, BLUR);
    assert_eq!([shop.drawn(lower), shop.drawn(upper)], [1, 1]);
    assert_eq!(layers(&shop.window), 0, "слоя поверх монтажа нет");

    leave(&mut shop.window);
    assert_eq!([shop.drawn(lower), shop.drawn(upper)], [0, 0]);
    assert_eq!(shop.window.app().controller.revision(), revision);
}
