//! Голос клипа: очистка от шума и ровная громкость.
//!
//! У составного клипа своего файла нет: голос внутри него правится там, где он лежит.
use super::rows::{Edits, Home, NumberRowSpec, TypedRange, label_column, number_row};
use super::selection_view::InspectorSelection;
use crate::config::AppConfig;
use crate::model::ids::ClipId;
use crate::model::project::Clip;
use crate::model::sound_care::VoiceCare;
use crate::state::voice::VoiceCleaningView;
use crate::widgets::chrome::{SliderScale, toggle_switch_with};
use crate::widgets::control::{Availability, Selection};
use egui::Ui;
use std::collections::HashMap;

/// Очистка в полную силу: с неё она начинается.
const WHOLE_STRENGTH: f32 = 100.0;

/// Как идёт очистка клипов, у которых она ещё не готова.
pub(crate) type CleaningViews = HashMap<ClipId, VoiceCleaningView>;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    cleaning: &CleaningViews,
    availability: Availability,
    edits: &mut Edits,
) {
    if !selection.clips().all(Clip::has_own_voice) {
        return;
    }
    let percent = |label, id_salt, lowest: f32, home: f32| NumberRowSpec {
        label,
        id_salt,
        range: lowest..=100.0,
        typed: TypedRange::AsSlider,
        suffix: "%",
        decimals: 0,
        step: 1.0,
        scale: SliderScale::Linear,
        home: Home::At(home),
    };
    if clean_switch(ui, config, selection, availability, edits) {
        let strength = selection.clip_value(|clip| clip.voice_care().cleaning());
        // До нуля ползунок не доходит: выключает очистку переключатель, и строка не исчезает
        // из-под мыши посреди протяжки.
        let spec = percent("Clean strength", "clean-strength", 1.0, WHOLE_STRENGTH);
        let row = number_row(ui, config, spec, strength, availability, &mut edits.drag);
        if let Some(percent) = row.value {
            let clean = |care: VoiceCare| care.with_cleaning(percent);
            edits.commands.extend(selection.change_voice_care(clean));
        }
        if let Some(view) = shown_state(selection, cleaning) {
            ui.colored_label(config.theme.text_secondary, state_text(view));
        }
    }
    let evenness = selection.clip_value(|clip| clip.voice_care().evenness());
    let spec = percent(
        "Even voice",
        "even-voice",
        0.0,
        VoiceCare::default().evenness(),
    );
    let row = number_row(ui, config, spec, evenness, availability, &mut edits.drag);
    if let Some(percent) = row.value {
        let even = |care: VoiceCare| care.with_evenness(percent);
        edits.commands.extend(selection.change_voice_care(even));
    }
}

/// Переключатель очистки. Отвечает, включена ли она у всех выбранных клипов.
fn clean_switch(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) -> bool {
    const LABEL: &str = "Clean voice";
    const HINT: &str =
        "Removes background noise and keeps speech. Music fades too. The file stays untouched.";
    let on = selection.clips().all(|clip| clip.voice_care().is_cleaned());
    ui.horizontal(|row| {
        label_column(row, LABEL, config);
        let switch = toggle_switch_with(row, Selection::of(on), LABEL, availability, config);
        if switch.on_hover_text(HINT).clicked() {
            let change = |care: VoiceCare| {
                if on {
                    care.with_cleaning(0.0)
                } else if care.is_cleaned() {
                    // У части выбранных клипов сила уже подобрана.
                    care
                } else {
                    care.with_cleaning(WHOLE_STRENGTH)
                }
            };
            edits.commands.extend(selection.change_voice_care(change));
        }
    });
    on
}

/// Самое важное о выбранных клипах: сначала неудача, потом тот, кому ждать дольше всех.
fn shown_state<'a>(
    selection: &InspectorSelection<'_>,
    cleaning: &'a CleaningViews,
) -> Option<&'a VoiceCleaningView> {
    let views = selection
        .clips()
        .filter_map(|clip| cleaning.get(&clip.id()));
    views.min_by(|left, right| left.readiness().total_cmp(&right.readiness()))
}

fn state_text(view: &VoiceCleaningView) -> String {
    match view {
        VoiceCleaningView::Working(share) => {
            format!("Cleaning the voice: {:.0}%", (share * 100.0).floor())
        }
        VoiceCleaningView::Failed(reason) => format!("The original sound plays. {reason}"),
    }
}
