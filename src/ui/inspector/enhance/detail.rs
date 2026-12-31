//! Детали: переключатель, во сколько раз больше, быстро или правдиво, сила.
use super::{as_percent, strength_row};
use crate::{
    config::AppConfig,
    model::detail::{DetailCare, DetailQuality, DetailSize},
    state::{enhance::EnhanceView, prepared::PreparedView},
    ui::inspector::{
        rows::{Edits, label_column, number_row},
        selection_view::InspectorSelection,
    },
    widgets::{
        chrome::toggle_switch_with,
        control::{Availability, Selection},
        segmented::{self, segmented},
    },
    workspace::DetailSettings,
};
use egui::{Align, Layout, Ui, Vec2};
use media_engine::detail as engine;
use std::time::Duration;

const RIGHT_MARGIN: f32 = 65.0;
const SIZES: [(Option<DetailSize>, &str); 3] = [
    (Some(DetailSize::Same), "Same"),
    (Some(DetailSize::Double), "2x"),
    (Some(DetailSize::Quadruple), "4x"),
];
const QUALITIES: [(Option<DetailQuality>, &str); 2] = [
    (Some(DetailQuality::Fast), "Fast"),
    (Some(DetailQuality::Best), "Best"),
];

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    view: EnhanceView,
    availability: Availability,
    edits: &mut Edits,
) {
    let mut change = |change: &dyn Fn(&mut DetailCare)| {
        edits
            .commands
            .extend(selection.change_style(|style| change(&mut style.detail)));
    };
    let is_on = selection.clips().all(|clip| clip.style().detail.is_on());
    if switch(ui, config, is_on, availability) {
        change(&|care| *care = toggled(*care, is_on, view.detail_start));
    }
    if !is_on {
        return;
    }
    let size = selection.clip_value(|clip| clip.style().detail.size);
    let hint = "How many times more pixels the picture gets. Same only makes it sharper. The size on the canvas never changes, so more pixels let you zoom in further.";
    let known = size.single().copied();
    if let Some(size) = choice(
        ui,
        config,
        ("Resolution", hint),
        &SIZES,
        known,
        availability,
    ) {
        change(&|care| care.size = size);
    }
    let quality = selection.clip_value(|clip| clip.style().detail.quality);
    let hint = "Best draws fur, skin and fabric more truthfully and takes many times longer.";
    let known = quality.single().copied();
    if let Some(quality) = choice(
        ui,
        config,
        ("Quality", hint),
        &QUALITIES,
        known,
        availability,
    ) {
        change(&|care| care.quality = quality);
    }
    let strength = selection.clip_value(|clip| f32::from(clip.style().detail.strength));
    let spec = strength_row("Detail strength", "detail-strength");
    let row = number_row(ui, config, spec, strength, availability, &mut edits.drag);
    if let Some(strength) = row.value.map(as_percent) {
        let commands = selection.change_style(|style| style.detail.strength = strength);
        edits.commands.extend(commands);
    }
    let quality = known;
    let left = match quality {
        Some(DetailQuality::Fast) => view.detail_waits.fast,
        Some(DetailQuality::Best) => view.detail_waits.best,
        None => None,
    };
    if let Some(text) = state_text(view.detail, left) {
        ui.colored_label(config.theme.text_secondary, text);
    }
    // О часах ожидания говорят до щелчка, а не после.
    if let (Some(DetailQuality::Fast), Some(best)) = (quality, view.detail_waits.best)
        && !best.is_zero()
    {
        let text = format!("Best would take {} for this clip.", span(best));
        ui.colored_label(config.theme.text_secondary, text);
    }
}

/// Щёлкнули ли по переключателю.
fn switch(ui: &mut Ui, config: &AppConfig, is_on: bool, availability: Availability) -> bool {
    const LABEL: &str = "Restore detail";
    const HINT: &str = "A neural network draws the texture the camera or compression lost. The file stays untouched.";
    let row = ui.horizontal(|row| {
        label_column(row, LABEL, config);
        toggle_switch_with(row, Selection::of(is_on), LABEL, availability, config)
    });
    row.inner.on_hover_text(HINT).clicked()
}

/// Что станет с клипом после щелчка по переключателю. Включается он с тем, что выбрано в настройках, а у клипа, где
/// детали уже есть, выбор остаётся.
fn toggled(care: DetailCare, is_on: bool, start: DetailSettings) -> DetailCare {
    match (is_on, care.is_on()) {
        (true, _) => DetailCare::default(),
        (false, true) => care,
        (false, false) => DetailCare {
            strength: start.strength(),
            size: match start.size {
                engine::DetailSize::Same => DetailSize::Same,
                engine::DetailSize::Double => DetailSize::Double,
                engine::DetailSize::Quadruple => DetailSize::Quadruple,
            },
            quality: match start.quality {
                engine::DetailQuality::Fast => DetailQuality::Fast,
                engine::DetailQuality::Best => DetailQuality::Best,
            },
        },
    }
}

/// Ряд кнопок. Отдаёт новый выбор. `known` — `None`, если у выбранных клипов он разный.
fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    config: &AppConfig,
    (label, hint): (&str, &str),
    choices: &[(Option<T>, &str)],
    known: Option<T>,
    availability: Availability,
) -> Option<T> {
    let mut wanted = known;
    let size = Vec2::new(ui.available_width(), segmented::HEIGHT);
    let row = ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        label_column(row, label, config);
        let width = (row.available_width() - RIGHT_MARGIN).max(0.0);
        row.allocate_ui(Vec2::new(width, segmented::HEIGHT), |place| {
            if !availability.is_enabled() {
                place.disable();
            }
            segmented(place, choices, &mut wanted, config);
        });
    });
    row.response.on_hover_text(hint);
    wanted.filter(|_| wanted != known)
}

fn state_text(detail: PreparedView, left: Option<Duration>) -> Option<String> {
    Some(match detail {
        PreparedView::Settled => return None,
        PreparedView::Working(share) => {
            let percent = (share * 100.0).floor();
            let left = left.map(|left| format!(", {} left", span(left)));
            format!(
                "Restoring detail… {percent:.0}%{}",
                left.unwrap_or_default()
            )
        }
        PreparedView::OnExport => {
            "Background rendering is off, so detail is restored on export.".to_owned()
        }
        PreparedView::Failed => "Detail cannot be restored in this file.".to_owned(),
        PreparedView::PartlyFailed => {
            "Detail could not be restored in some parts of this file.".to_owned()
        }
    })
}

/// Сколько ждать, словами: точнее минуты оценка не бывает.
fn span(wait: Duration) -> String {
    let minutes = wait.as_secs().div_ceil(60);
    match (minutes / 60, minutes % 60) {
        (0, 0 | 1) => "less than a minute".to_owned(),
        (0, minutes) => format!("about {minutes} min"),
        (hours, 0) => format!("about {hours} h"),
        (hours, minutes) => format!("about {hours} h {minutes} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_is_told_in_minutes_and_hours() {
        let told = |seconds| span(Duration::from_secs(seconds));
        assert_eq!(told(20), "less than a minute");
        assert_eq!(told(61), "about 2 min");
        assert_eq!(told(3 * 3600 + 25 * 60), "about 3 h 25 min");
    }

    #[test]
    fn the_switch_starts_with_settings_and_keeps_a_choice_already_made() {
        let start = DetailSettings {
            strength: 70,
            quality: engine::DetailQuality::Best,
            ..DetailSettings::default()
        };
        let off = DetailCare::default();
        let on = toggled(off, false, start);
        assert_eq!((on.strength, on.quality), (70, DetailQuality::Best));
        // У части выбранных клипов детали уже есть: включение остальных их не трогает.
        let own = DetailCare {
            strength: 30,
            ..off
        };
        assert_eq!(toggled(own, false, start), own);
        assert_eq!(toggled(own, true, start), off);
    }
}
