//! Кнопка «сбалансировать звук»: спрашивает только, для чего ролик, остальное считает сама.
use super::TimelineAction;
use super::toolbar::tool_response;
use crate::config::AppConfig;
use crate::model::project::{Project, SequenceId, TrackKind};
use crate::model::sound_care::LoudnessTarget;
use crate::widgets::control::{Availability, Selection};
use crate::widgets::deed::LeadsTo as _;
use crate::widgets::menu::{MENU_WIDTH, menu_header, menu_hint_row};
use crate::widgets::timeline_icons::TimelineIconKind;
use egui::{Popup, Rect, Response, Ui, Vec2};

const LABEL: &str = "Balance sound";
/// Полоска хода расчёта под значком.
const PROGRESS_SIZE: Vec2 = Vec2::new(18.0, 2.0);
const PROGRESS_LIFT: f32 = 4.0;

const fn target_name(target: LoudnessTarget) -> &'static str {
    match target {
        LoudnessTarget::WebVideo => "Web video",
        LoudnessTarget::Podcast => "Podcast",
        LoudnessTarget::Broadcast => "TV broadcast",
    }
}

/// Когда кнопка работает. Общий выход у проекта один, поэтому громкость ролика подбирают по
/// главному монтажу, а не по составному клипу.
pub(super) fn availability(document: &Project) -> Availability {
    let mut sounds = document.tracks().iter();
    if document.open_sequence() != SequenceId::Root {
        Availability::disabled("leave the compound clip first")
    } else if sounds.any(|track| track.kind() == TrackKind::Audio && !track.clips().is_empty()) {
        Availability::enabled()
    } else {
        Availability::disabled("there is no sound yet")
    }
}

/// `progress` — доля сделанного, пока расчёт идёт: тогда кнопка его останавливает.
pub(super) fn show(
    row: &mut Ui,
    availability: Availability,
    progress: Option<f32>,
    config: &AppConfig,
    actions: &mut Vec<TimelineAction>,
) {
    let icon = TimelineIconKind::Balance;
    if let Some(progress) = progress {
        let label = "Stop balancing sound";
        let enabled = Availability::enabled();
        let response = tool_response(row, icon, label, Selection::Selected, enabled, config);
        paint_progress(row, &response, progress, config);
        if response.leads_to(&["job.cancel"]).clicked() {
            actions.push(TimelineAction::StopBalancingSound);
        }
        return;
    }
    let response = tool_response(row, icon, LABEL, Selection::Normal, availability, config);
    Popup::menu(&response).show(|menu| {
        menu.set_min_width(MENU_WIDTH);
        menu_header(menu, "Balance sound for", config);
        for target in LoudnessTarget::ALL {
            let loudness = format!("{:.0} LUFS", target.lufs());
            if menu_hint_row(menu, target_name(target), &loudness, config)
                .leads_to(&["sound.balance"])
                .clicked()
            {
                actions.push(TimelineAction::BalanceSound(target));
                menu.close();
            }
        }
    });
}

fn paint_progress(ui: &Ui, button: &Response, progress: f32, config: &AppConfig) {
    let center = button.rect.center_bottom() - Vec2::new(0.0, PROGRESS_LIFT);
    let whole = Rect::from_center_size(center, PROGRESS_SIZE);
    let mut done = whole;
    done.max.x = whole.left() + whole.width() * progress;
    let painter = ui.painter();
    painter.rect_filled(whole, 1.0, config.theme.border_control);
    painter.rect_filled(done, 1.0, config.theme.accent);
}
