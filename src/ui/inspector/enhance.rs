//! Раздел «Enhance»: спасает картинку, которой не хватило света.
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
    state::prepared::PreparedView,
    widgets::{
        chrome::{SliderScale, toggle_switch_with},
        control::{Availability, Selection},
    },
};
use egui::Ui;

/// Что разделу нужно знать кроме самих клипов.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct EnhanceView {
    /// Как идёт чистка выделенного клипа.
    pub(crate) noise: PreparedView,
    /// С какой силой чистка включается, в процентах.
    pub(crate) starts_with: u8,
}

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
    let is_on = noise_switch(ui, config, selection, view.starts_with, availability, edits);
    if !is_on {
        return;
    }
    let spec = NumberRowSpec {
        label: "Noise strength",
        id_salt: "noise-strength",
        // До нуля ползунок не доходит: выключает чистку переключатель, и строка не исчезает из-под мыши посреди
        // протяжки.
        range: 1.0..=100.0,
        typed: TypedRange::AsSlider,
        suffix: "%",
        decimals: 0,
        step: 1.0,
        scale: SliderScale::Linear,
        home: Home::At(100.0),
    };
    let strength = selection.clip_value(|clip| f32::from(clip.style().denoise));
    let row = number_row(ui, config, spec, strength, availability, &mut edits.drag);
    if let Some(percent) = row.value {
        let percent = percent.round().clamp(1.0, 100.0) as u8;
        edits
            .commands
            .extend(selection.change_style(|style| style.denoise = percent));
    }
    if let Some(text) = state_text(view.noise) {
        ui.colored_label(config.theme.text_secondary, text);
    }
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
        "Compares neighbouring frames and keeps what they share. The file stays untouched.";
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
    })
}
