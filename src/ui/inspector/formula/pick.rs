//! Выбор ручки для формулы щелчком: по этому же клипу или по любому другому.
use super::draft::Draft;
use crate::{
    config::AppConfig,
    model::{ids::ClipId, keyframe::KeyframeParameter, lead::KnobAddress, project::Project},
    theme::shape::TINY_ICON,
    ui::inspector::{
        rows::{Edits, ROW_HEIGHT},
        selection_view::InspectorSelection,
        tabs,
    },
    widgets::{
        chrome::report_button_accessibility,
        control::Availability,
        icons::{IconKind, draw_icon},
    },
};
use egui::{Align, Id, Key, Layout, Modifiers, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

const MARK_SIZE: f32 = TINY_ICON;
/// Насколько рамка строки шире самой строки.
const FRAME_GAP: f32 = 3.0;

/// Ждём, на какую ручку покажут.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Pick {
    pub(super) reader: KnobAddress,
    /// Имя ссылки, которой ищут другую ручку. `None` — ссылка новая.
    pub(super) instead: Option<String>,
}

fn pick_id() -> Id {
    Id::new("formula-pick")
}

impl Pick {
    pub(super) fn current(ui: &Ui) -> Option<Self> {
        ui.data(|kept| kept.get_temp(pick_id()))
    }

    pub(super) fn start(self, ui: &Ui) {
        ui.data_mut(|kept| kept.insert_temp(pick_id(), self));
    }

    pub(super) fn stop(ui: &Ui) {
        ui.data_mut(|kept| kept.remove::<Self>(pick_id()));
    }
}

/// Полоса над инспектором, пока ручку выбирают. Возвращает клип, к которому пора вернуться: выбор отменили.
pub(in crate::ui::inspector) fn banner(
    ui: &mut Ui,
    config: &AppConfig,
    document: &Project,
) -> Option<ClipId> {
    let pick = Pick::current(ui)?;
    let reader = document.clip(pick.reader.clip);
    let Some(label) = reader.and_then(|clip| clip.parameter_label(pick.reader.knob)) else {
        // Клип с формулой удалили или ушли в другой монтаж.
        Pick::stop(ui);
        return None;
    };
    let is_cancelled = tabs::pinned(ui, |ui| {
        ui.horizontal(|row| {
            row.set_min_height(ROW_HEIGHT);
            let words = format!("Click a control for {label}");
            row.colored_label(config.theme.accent, words).on_hover_text(
                "Any control with a chain can be used. Select another clip to see its controls",
            );
            row.with_layout(Layout::right_to_left(Align::Center), |end| {
                end.link("Cancel").clicked()
            })
            .inner
        })
        .inner
    });
    let is_escaped = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    if is_cancelled || is_escaped {
        Pick::stop(ui);
        return Some(pick.reader.clip);
    }
    None
}

/// Строка ручки, пока её могут выбрать: вместо ромбика — цепочка, и щелчок ловит вся строка.
///
/// `false` — сейчас ничего не выбирают, строка живёт как обычно.
pub(in crate::ui::inspector) fn row(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    parameter: KeyframeParameter,
    slot: Rect,
    edits: &mut Edits,
) -> bool {
    let (Some(pick), Some(clip)) = (Pick::current(ui), selection.single_clip()) else {
        return false;
    };
    let document = selection.document();
    let source = KnobAddress {
        clip: clip.id(),
        knob: parameter,
    };
    let is_usable =
        document.can_feed(source, pick.reader) && document.formula_link(source, &[]).is_some();
    if !is_usable {
        return true;
    }
    let label = clip.parameter_label(parameter).unwrap_or_default();
    let left = ui.max_rect().left();
    let row = Rect::from_min_max(
        egui::pos2(left, slot.center().y - ROW_HEIGHT / 2.0),
        egui::pos2(slot.right(), slot.center().y + ROW_HEIGHT / 2.0),
    );
    let id = ui.make_persistent_id(("formula-pick", parameter));
    let response = ui.interact(row, id, Sense::click());
    let hint = format!("Use {label} in the formula");
    report_button_accessibility(&response, Availability::enabled(), &hint);
    let place = Rect::from_center_size(slot.center(), Vec2::splat(MARK_SIZE));
    draw_icon(ui.painter(), place, IconKind::Link, config.theme.accent);
    if response.hovered() {
        let frame = row.expand2(Vec2::new(FRAME_GAP, 0.0));
        let stroke = Stroke::new(1.0, config.theme.accent);
        ui.painter()
            .rect_stroke(frame, FRAME_GAP, stroke, StrokeKind::Inside);
    }
    if response.on_hover_text(hint).clicked() {
        Pick::stop(ui);
        if let Some(mut draft) = Draft::stored(ui).filter(|draft| draft.reader == pick.reader) {
            draft.link(document, source, pick.instead.as_deref());
            draft.store(ui);
        }
        if clip.id() != pick.reader.clip {
            edits.select = Some(pick.reader.clip);
        }
    }
    true
}
