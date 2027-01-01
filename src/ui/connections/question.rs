//! Плашка с просьбой чужой программы. Она видна поверх редактора, где бы человек ни был, и работы не останавливает: не ответили
//! — значит, нет.
use super::words;
use crate::{
    config::AppConfig,
    session::door::DoorQuestion,
    theme::{fonts, shape::CONTROL_RADIUS},
    ui::variants::name_of,
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
    },
};
use egui::{Align2, Area, Frame, Id, Margin, Order, Stroke, Ui, Vec2};
use kernel::Answer;
use protocol::Variant;
use std::time::Duration;

const FROM_TOP: f32 = 54.0;
const WIDTH: f32 = 560.0;

/// Показывает самую старую просьбу и отдаёт ответ на неё.
pub fn show(
    ui: &mut Ui,
    config: &AppConfig,
    questions: &[DoorQuestion],
    variants: &[Variant],
    allow_for: Duration,
) -> Option<(protocol::QuestionId, Answer)> {
    let asked = questions.first()?;
    let theme = &config.theme;
    let mut answer = None;
    let place = Area::new(Id::new("door_question"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_TOP, Vec2::new(0.0, FROM_TOP));
    place.show(ui.ctx(), |ui| {
        let frame = Frame::new()
            .fill(theme.card_bg)
            .stroke(Stroke::new(1.0, theme.accent))
            .corner_radius(CONTROL_RADIUS)
            .shadow(egui::Shadow {
                offset: [0, 6],
                blur: 18,
                spread: 0,
                color: theme.popup_shadow,
            })
            .inner_margin(Margin::same(12));
        frame.show(ui, |ui| {
            ui.set_max_width(WIDTH);
            let branch = variants
                .iter()
                .find(|own| Some(own.id) == asked.question.variant);
            let wish = words::wish(&asked.question, branch.map(name_of));
            let title = format!("{} {wish}", asked.name);
            ui.label(fonts::strong(&title, 13.0, theme.text_primary));
            // Разовое согласие достаётся только этому делу, поэтому называют и его, а не одно лишь право.
            let action = asked.question.action.as_deref();
            if let Some(wanted) = action.and_then(words::wanted) {
                ui.colored_label(theme.text_secondary, format!("To {wanted}"));
            }
            let minutes = allow_for.as_secs() / 60;
            if let Some(more) = words::consent(&asked.question, minutes) {
                ui.colored_label(theme.text_secondary, more);
            }
            let left = Duration::from_millis(asked.question.expires_in_ms).as_secs();
            let more = match questions.len() - 1 {
                0 => String::new(),
                more => format!(" · {more} more"),
            };
            ui.colored_label(theme.text_secondary, format!("{left} s left{more}"));
            ui.add_space(8.0);
            ui.horizontal(|line| {
                let mut button = |label: &str, look| {
                    let ready = Availability::enabled();
                    labelled_button(line, None, label, look, ready, config).clicked()
                };
                if button("Allow once", ButtonLook::Contrast) {
                    answer = Some(Answer::Once);
                }
                if button(&format!("Allow for {minutes} min"), ButtonLook::Raised) {
                    answer = Some(Answer::For(allow_for));
                }
                if button("Don’t allow", ButtonLook::Raised) {
                    answer = Some(Answer::No);
                }
            });
        });
    });
    answer.map(|answer| (asked.question.id, answer))
}
