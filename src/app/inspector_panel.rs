//! Инспектор в окне: место на всю высоту, содержимое и исполнение его просьб.
//!
//! Место занимают до таймлайна: панели egui делят окно в порядке объявления, и так инспектор
//! получает всю высоту. Наполняют его позже — когда правки таймлайна этого кадра уже
//! в документе, и ручки показывают свежие значения.

use super::EditorApp;
use super::file_dialogs::FilePurpose;
use super::panel_chrome::PanelMargins;
use crate::editor::EditorAction;
use crate::state::player::{PlayOrder, TransportAction};
use crate::ui::inspector::{self, InspectorOutcome, PivotRequest};
use crate::ui::variants::address_of;
use crate::ui::variants::panel;
use crate::widgets::chrome::panel_surface_frame;
use crate::widgets::deed;
use crate::workspace::{PanelId, PanelSlot};
use egui::{Panel, Rect, Ui, UiBuilder};

/// Отводит панели место у правого края. `None` — инспектор скрыт.
pub(super) fn reserve(
    app: &EditorApp,
    ui: &mut Ui,
    slot: PanelSlot,
    margins: &PanelMargins,
) -> Option<Rect> {
    let panel = Panel::right(PanelId::Inspector.panel_id())
        // Пределы не дают инспектору съесть центр.
        .size_range(slot.range)
        .default_size(slot.size)
        // Кромку можно тянуть мышью.
        .resizable(true)
        .frame(panel_surface_frame(
            app.config.theme.panel_bg,
            margins.inspector,
        ))
        // Зазор уже задан отступами рамки, линия добавила бы лишнюю полоску.
        .show_separator_line(false);
    slot.visible.then(|| {
        panel
            .show(ui, |ui| {
                let place = ui.max_rect();
                // Без этого egui измерил бы панель по содержимому и сжал её.
                ui.take_available_space();
                place
            })
            .inner
    })
}

/// Рисует свойства выделенного на отведённом месте и исполняет то, о чём они просят.
pub(super) fn show(app: &mut EditorApp, ui: &mut Ui, place: Option<Rect>) {
    if app.state.variants.taking.is_some() {
        if let Some(place) = place {
            show_changes(app, ui, place);
        }
        return follow(app, InspectorOutcome::default(), ui.ctx());
    }
    let outcome = place.map_or_else(InspectorOutcome::default, |place| {
        let mut content = ui.new_child(UiBuilder::new().id_salt("inspector").max_rect(place));
        content.shrink_clip_rect(place);
        let known = app.controller.known();
        let before = app.controller.document_before_preview();
        deed::in_panel(&mut content, ("inspector", None), |content| {
            inspector::show(content, &app.state, &app.config, &known, before)
        })
    });
    follow(app, outcome, ui.ctx());
}

/// На месте инспектора — работа другой ветки: её сравнивают и принимают.
fn show_changes(app: &mut EditorApp, ui: &mut Ui, place: Rect) {
    let mut content = ui.new_child(UiBuilder::new().id_salt("variant_changes").max_rect(place));
    content.shrink_clip_rect(place);
    let settings = app.workspace.settings().variants;
    let Some(taking) = &mut app.state.variants.taking else {
        return;
    };
    let whom = [address_of(taking.from)];
    let wishes = deed::in_panel(&mut content, ("variant_changes", None), |content| {
        deed::about(content, whom, |content| {
            panel::show(content, &app.config, settings, taking)
        })
    });
    for wish in wishes {
        app.follow_variant_wish(wish);
    }
}

/// Документ и окно меняются только здесь: сам инспектор их лишь читает.
fn follow(app: &mut EditorApp, outcome: InspectorOutcome, context: &egui::Context) {
    if !outcome.actions.is_empty()
        || outcome.spread.is_some()
        || outcome.mask.is_some()
        || outcome.title.is_some()
        || outcome.pins.is_some()
    {
        // Иначе правка вошла бы в незаконченную обрезку и отменялась вместе с ней.
        app.finish_open_crop();
    }
    if outcome.scope.is_some() {
        app.state.scopes.adjusting = outcome.scope;
    }
    if outcome.actions.contains(&EditorAction::BeginGesture) {
        app.state.recording.take_knob();
    }
    app.apply_actions(outcome.actions);
    if let Some(request) = outcome.spread {
        app.follow_spread(request);
    }
    if let Some(notice) = outcome.notice {
        app.state.notify(notice);
    }
    for chosen in outcome.in_sight {
        app.state.see(chosen);
    }
    if let Some(clip) = outcome.select {
        app.state.select_clip(clip);
    }
    if let Some(request) = outcome.recording {
        app.follow_record_request(request);
    }
    if outcome.touches_mask {
        app.state.return_to_mask();
    }
    if let Some(request) = outcome.mask {
        app.follow_mask_request(request);
    }
    if let Some(request) = outcome.hand {
        app.follow_hand_request(request);
    }
    match outcome.pivot {
        Some(PivotRequest::Show(clip)) => app.state.canvas.show_pivot_of(Some(clip)),
        Some(PivotRequest::Hide) => app.state.canvas.show_pivot_of(None),
        None => {}
    }
    if let Some((clip, zone)) = outcome.zone {
        app.state.choose_zone(clip, zone);
    }
    if let Some((clip, force)) = outcome.force {
        app.state.choose_force(clip, force);
    }
    if let Some(clip) = outcome.particle_file {
        app.ask_for_file(FilePurpose::ParticlePicture(clip));
    }
    if let Some(request) = outcome.pins {
        app.follow_pin_request(request);
    }
    if let Some(request) = outcome.track {
        app.follow_track_request(request);
    }
    if let Some(request) = outcome.title {
        app.follow_title_request(request);
    }
    app.inspector_shows_tiles = outcome.shows_effect_tiles;
    if let Some(request) = outcome.effect_list {
        app.follow_effect_list(request);
    }
    if let Some((effect, action)) = outcome.effect {
        app.apply_effect_action(effect, action);
    }
    if let Some(request) = outcome.preset {
        app.follow_preset_request(request);
    }
    let hovered = app.take_effect_preview(context);
    let preview = app.with_still_title(outcome.preview.or(hovered).or(app.shown_row()));
    let preview = app.peeked_variant().or(preview);
    app.show_live_preview(preview, context);
    if let Some(request) = outcome.request {
        app.invoke_editor_action(request, context);
    }
    if let Some(at) = outcome.seek {
        app.apply_transport_action(TransportAction::Seek(at));
    }
    if let Some(range) = outcome.play {
        app.apply_transport_action(TransportAction::Play(PlayOrder::over(range)));
    }
}
