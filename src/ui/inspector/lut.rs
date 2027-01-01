//! Строка таблицы цвета в инспекторе: что она получает на вход.
use super::rows::{Edits, combo_row};
use super::selection_view::InspectorSelection;
use crate::config::AppConfig;
use crate::editor::EditorCommand;
use crate::model::ids::{ClipId, EffectId};
use crate::model::lut::LutSettings;
use crate::model::source_color::SourceColor;
use crate::widgets::control::Availability;
use crate::widgets::deed;
use crate::widgets::menu::{menu_marked_row, menu_separator};
use color::{LutInput, Profile};
use egui::Ui;

/// Какой эффект какого клипа правит строка.
#[derive(Clone, Copy)]
pub(super) struct LutPlace {
    pub clip: ClipId,
    pub effect: EffectId,
}

const fn label(input: LutInput) -> &'static str {
    match input {
        LutInput::Screen => "Picture as shown",
        LutInput::Log(profile) => profile.label(),
    }
}

/// Выбор входа и предупреждение, если клип проявляется дважды.
pub(super) fn show_input(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    place: LutPlace,
    settings: &LutSettings,
    availability: Availability,
    edits: &mut Edits,
) {
    let current = settings.input();
    let logs = Profile::ALL
        .into_iter()
        .filter(|profile| profile.is_log())
        .map(LutInput::Log);
    deed::leading(ui, &["effect.set_lut_input"], |ui| {
        combo_row(ui, config, "Input", label(current), availability, |menu| {
            for (index, input) in std::iter::once(LutInput::Screen).chain(logs).enumerate() {
                if index == 1 {
                    menu_separator(menu, config);
                }
                if menu_marked_row(menu, label(input), input == current, config).clicked() {
                    edits.commands.push(EditorCommand::SetClipLutInput {
                        clip: place.clip,
                        effect: place.effect,
                        input,
                    });
                }
            }
        })
    });
    let twice = settings.developed_twice(source_color(selection));
    if let Some(profile) = twice {
        let text = format!(
            "Log is developed twice: by the clip’s color profile and by this LUT. Set Input to {}.",
            profile.label()
        );
        ui.colored_label(config.theme.accent, text);
    }
}

/// Чем снят выбранный клип. У слоя и составного клипа своего файла нет.
fn source_color(selection: &InspectorSelection<'_>) -> SourceColor {
    let sources = selection.source_files();
    let source = sources
        .first()
        .and_then(|media| selection.document().media_source(*media));
    source.map_or(SourceColor::AsRecorded, |source| source.color())
}
