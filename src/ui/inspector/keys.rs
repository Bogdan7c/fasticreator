//! Ключевые кадры рядом со своей ручкой: ромбик ставит и убирает ключ на курсоре, стрелки по
//! бокам ведут курсор к соседним ключам, правая кнопка открывает плавность.

use super::formula;
use super::lead::{self, ChainPlace};
use super::outside;
use super::own_look;
use super::rows::Edits;
use super::selection_view::InspectorSelection;
use crate::config::AppConfig;
use crate::editor::EditorCommand;
use crate::model::keyframe::KeyframeParameter;
use crate::model::project::Clip;
use crate::model::time::Time;
use crate::ui::key_menu::{KeyMenu, MenuButton};
use crate::widgets::chrome::report_button_accessibility;
use crate::widgets::control::Availability;
use crate::widgets::deed::LeadsTo as _;
use crate::widgets::diamond::{DiamondFill, paint_diamond};
use egui::{Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2};

/// Что ромбик сделает по щелчку.
#[derive(Clone, Copy)]
enum KeyEdit {
    Add,
    Remove,
}

/// Ширина стрелки сбоку от ромбика.
const ARROW_WIDTH: f32 = 13.0;
const ARROW_HALF_HEIGHT: f32 = 3.5;
/// Насколько бледнее недоступный ромбик.
const DISABLED_OPACITY: f32 = 0.4;
const OUTSIDE_CLIP_REASON: &str = "Move the playhead inside this clip to edit keyframes.";

/// Рисует ромбик в конце строки. Состояния три: контур — ключей нет, белый — ключи есть
/// в других местах, акцентный — ключ стоит на курсоре.
pub(super) fn keyframe_controls(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    parameter: impl Into<KeyframeParameter>,
    slot: Rect,
    availability: Availability,
    edits: &mut Edits,
) {
    let parameter = parameter.into();
    // Место и всё, что рисует `knobs::show`, поясняют себя сами: вторая подсказка легла бы рядом с первой.
    let explains_itself = matches!(
        parameter,
        KeyframeParameter::Position
            | KeyframeParameter::Paint(_)
            | KeyframeParameter::Pin(_)
            | KeyframeParameter::Copies(_)
            | KeyframeParameter::Simulation(_)
    );
    if let Some(knob) = parameter.knob().filter(|_| !explains_itself) {
        let left = ui.max_rect().left();
        let label = Pos2::new(left, slot.center().y);
        let named = (parameter, knob);
        outside::explain_knob(ui, config, selection, named, label, &mut edits.ready);
    }
    own_look::mark(ui, config, selection, parameter, slot);
    // У нескольких клипов разные шкалы времени, поэтому общего ключа у них нет.
    let Some(clip) = selection.single_clip() else {
        return;
    };
    let Some(label) = clip.parameter_label(parameter) else {
        return;
    };
    if formula::pick_row(ui, config, selection, parameter, slot, edits) {
        return;
    }
    let place = lead::show(ui, config, selection, parameter, slot, availability, edits);
    if place == ChainPlace::OverDiamond {
        return;
    }
    let playhead = selection.playhead();
    let is_editable = availability.is_enabled();
    let availability = if clip.timeline().contains(playhead) {
        availability
    } else {
        Availability::disabled(OUTSIDE_CLIP_REASON)
    };
    let at = selection.moment().key_time(clip, parameter);
    let track = clip.keyframe_track(parameter);
    let edit = match track.and_then(|track| track.key_at(at)) {
        Some(_) => KeyEdit::Remove,
        None => KeyEdit::Add,
    };
    let theme = &config.theme;
    let (color, fill) = match edit {
        KeyEdit::Remove => (theme.accent, DiamondFill::Solid),
        KeyEdit::Add if track.is_some() => (theme.text_primary, DiamondFill::Solid),
        KeyEdit::Add => (theme.text_secondary, DiamondFill::Outline),
    };
    let hint = match edit {
        KeyEdit::Add => format!("Add {label} keyframe at the playhead"),
        KeyEdit::Remove => format!("Remove {label} keyframe at the playhead"),
    };
    let sense = if availability.is_enabled() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(slot, ui.make_persistent_id(("key", parameter)), sense);
    let color = if availability.is_enabled() {
        color
    } else {
        color.gamma_multiply(DISABLED_OPACITY)
    };
    paint_diamond(ui.painter(), slot.center(), color, fill);
    report_button_accessibility(&response, availability, &hint);
    let response = response.leads_to(match (edit, parameter) {
        (KeyEdit::Remove, _) => &["key.delete"],
        (KeyEdit::Add, KeyframeParameter::Position) => &["path.set_point"],
        (KeyEdit::Add, _) => &["key.set"],
    });
    let hint = availability.reason().map_or(hint, str::to_owned);
    if response.clicked() {
        edits.commands.extend(match edit {
            KeyEdit::Remove => Some(EditorCommand::DeleteClipKeyframe {
                clip: clip.id(),
                parameter,
                at,
            }),
            KeyEdit::Add => clip
                .parameter_at(parameter, playhead)
                .and_then(|value| clip.own_for_shown(parameter, value, playhead))
                .map(|value| selection.moment().key(clip, parameter, value)),
        });
    }
    let menu = KeyMenu::of_key(clip, parameter, at, playhead);
    if let Some(menu) = menu.filter(|_| availability.is_enabled()) {
        let menu = menu.with_curves(selection.curves());
        let button = MenuButton::Secondary;
        menu.show_with(
            &response,
            button,
            config,
            &mut edits.ready,
            |menu, ready| {
                lead::offers(menu, config, selection, parameter, ready);
            },
        );
    } else if is_editable {
        lead::offers_menu(&response, config, selection, parameter, &mut edits.ready);
    }
    response.on_hover_text(hint);
    neighbour_arrows(ui, config, clip, parameter, (at, &label), slot, edits);
}

/// Стрелки к соседним ключам. Без анимации их нет, а у крайнего ключа нет крайней стрелки.
fn neighbour_arrows(
    ui: &mut Ui,
    config: &AppConfig,
    clip: &Clip,
    parameter: KeyframeParameter,
    (at, label): (Time, &str),
    slot: Rect,
    edits: &mut Edits,
) {
    let Some(track) = clip.keyframe_track(parameter) else {
        return;
    };
    let size = Vec2::new(ARROW_WIDTH, slot.height());
    let offset = Vec2::new((slot.width() + ARROW_WIDTH) / 2.0, 0.0);
    for (key, center, tip, name) in [
        (track.previous(at), slot.center() - offset, -1.0, "Previous"),
        (track.next(at), slot.center() + offset, 1.0, "Next"),
    ] {
        let Some(key) = key else {
            continue;
        };
        let place = Rect::from_center_size(center, size);
        let id = ui.make_persistent_id(("key-arrow", name, parameter));
        let response = ui.interact(place, id, Sense::click());
        let hint = format!("{name} {label} keyframe");
        report_button_accessibility(&response, Availability::enabled(), &hint);
        let response = response.leads_to(&["player.seek"]);
        let color = if response.hovered() {
            config.theme.text_primary
        } else {
            config.theme.text_secondary
        };
        paint_arrow(ui, &response, tip, color);
        if response.on_hover_text(hint).clicked() {
            edits.seek = Some(clip.key_on_timeline(key.at));
        }
    }
}

/// `tip` — в какую сторону смотрит остриё: −1 влево, 1 вправо.
fn paint_arrow(ui: &Ui, response: &Response, tip: f32, color: Color32) {
    let center = response.rect.center();
    let half = ARROW_HALF_HEIGHT;
    let points = vec![
        Pos2::new(center.x + tip * half * 0.7, center.y),
        Pos2::new(center.x - tip * half * 0.7, center.y - half),
        Pos2::new(center.x - tip * half * 0.7, center.y + half),
    ];
    let shape = Shape::convex_polygon(points, color, Stroke::NONE);
    ui.painter().add(shape);
}
