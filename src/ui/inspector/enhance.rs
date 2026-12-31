//! Раздел «Enhance»: спасает картинку, которой не хватило света или точек.
mod detail;

use super::{
    rows::{Edits, Home, NumberRowSpec, TypedRange, label_column, number_row, section_header},
    selection_view::InspectorSelection,
};
use crate::{
    config::AppConfig,
    model::{
        media::MediaKind,
        project::{Clip, Project},
    },
    state::{enhance::EnhanceView, prepared::PreparedView},
    widgets::{
        chrome::{SliderScale, toggle_switch_with},
        control::{Availability, Selection},
    },
};
use egui::Ui;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    document: &Project,
    view: EnhanceView,
    availability: Availability,
    edits: &mut Edits,
) {
    if selection.is_empty() || !selection.clips().all(|clip| is_filmed(document, clip)) {
        return;
    }
    section_header(ui, config, "Enhance", None, availability);
    if noise_switch(
        ui,
        config,
        selection,
        view.noise_strength,
        availability,
        edits,
    ) {
        noise_rows(ui, config, selection, view, availability, edits);
    }
    detail::show(ui, config, selection, view, availability, edits);
}

fn noise_rows(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    view: EnhanceView,
    availability: Availability,
    edits: &mut Edits,
) {
    let spec = strength_row("Noise strength", "noise-strength");
    let strength = selection.clip_value(|clip| f32::from(clip.style().denoise));
    let row = number_row(ui, config, spec, strength, availability, &mut edits.drag);
    if let Some(percent) = row.value.map(as_percent) {
        edits
            .commands
            .extend(selection.change_style(|style| style.denoise = percent));
    }
    if let Some(text) = state_text(view.noise) {
        ui.colored_label(config.theme.text_secondary, text);
    }
}

/// Строка силы. До нуля ползунок не доходит: выключает переключатель, и строка не исчезает из-под мыши посреди
/// протяжки.
const fn strength_row(label: &'static str, id_salt: &'static str) -> NumberRowSpec<'static> {
    NumberRowSpec {
        label,
        id_salt,
        range: 1.0..=100.0,
        typed: TypedRange::AsSlider,
        suffix: "%",
        decimals: 0,
        step: 1.0,
        scale: SliderScale::Linear,
        home: Home::At(100.0),
    }
}

fn as_percent(value: f32) -> u8 {
    value.round().clamp(1.0, 100.0) as u8
}

/// Снято ли это камерой: у титра, картинки и составного клипа своих соседних кадров нет.
fn is_filmed(document: &Project, clip: &Clip) -> bool {
    let source = clip.media_source().and_then(|id| document.media_source(id));
    clip.stream() == MediaKind::Video && source.is_some_and(|source| !source.is_still())
}

/// Переключатель чистки. Отвечает, включена ли она у всех выбранных клипов.
fn noise_switch(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    starts_with: u8,
    availability: Availability,
    edits: &mut Edits,
) -> bool {
    const LABEL: &str = "Remove noise";
    const HINT: &str =
        "Compares neighboring frames and keeps what they share. The file stays untouched.";
    let is_on = selection.clips().all(|clip| clip.style().denoise > 0);
    ui.horizontal(|row| {
        label_column(row, LABEL, config);
        let switch = toggle_switch_with(row, Selection::of(is_on), LABEL, availability, config);
        if switch.on_hover_text(HINT).clicked() {
            edits.commands.extend(selection.change_style(|style| {
                // У части выбранных клипов сила уже подобрана.
                style.denoise = match (is_on, style.denoise) {
                    (true, _) => 0,
                    (false, 0) => starts_with.max(1),
                    (false, chosen) => chosen,
                };
            }));
        }
    });
    is_on
}

fn state_text(noise: PreparedView) -> Option<String> {
    Some(match noise {
        PreparedView::Settled => return None,
        PreparedView::Working(share) => {
            format!("Removing noise… {:.0}%", (share * 100.0).floor())
        }
        PreparedView::OnExport => {
            "Background rendering is off, so noise is removed on export.".to_owned()
        }
        PreparedView::Failed => "Noise cannot be removed from this file.".to_owned(),
        PreparedView::PartlyFailed => {
            "Noise could not be removed from some parts of this file.".to_owned()
        }
    })
}
