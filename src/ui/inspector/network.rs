//! Предложение скачать нейросети и ход скачивания.
use super::{creative::small_button, rows::TALL_ROW_HEIGHT};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    state::track_tool::NetworkView,
    ui::notices,
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        icons::IconKind,
    },
};
use egui::{Align, Layout, Ui, Vec2};

/// Просвет вокруг кнопки скачивания.
const NETWORK_GAP: f32 = 6.0;

/// Что нажали.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NetworkAnswer {
    Fetch,
    Stop,
}

/// `offer` говорит, зачем нужна сеть, по числу байт, которых не хватает.
pub(super) fn network_rows(
    ui: &mut Ui,
    config: &AppConfig,
    network: &NetworkView,
    offer: fn(u64) -> String,
) -> Option<NetworkAnswer> {
    let secondary = config.theme.text_secondary;
    let ready = Availability::enabled();
    let mut answer = None;
    match network {
        NetworkView::Settled => {}
        NetworkView::Missing {
            bytes,
            is_partial,
            failure,
        } => {
            let text = failure.clone().unwrap_or_else(|| offer(*bytes));
            ui.colored_label(secondary, text);
            ui.add_space(NETWORK_GAP);
            let label = if *is_partial {
                "Resume download"
            } else {
                "Download"
            };
            if labelled_button(ui, None, label, ButtonLook::Raised, ready, config)
                .leads_to(&["models.fetch"])
                .clicked()
            {
                answer = Some(NetworkAnswer::Fetch);
            }
            ui.add_space(NETWORK_GAP);
        }
        NetworkView::Downloading { done, total } => {
            let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
            ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
                let text = notices::downloaded_text(*done, *total);
                row.colored_label(secondary, format!("Downloading… {text}"));
                row.with_layout(Layout::right_to_left(Align::Center), |end| {
                    end.add_space(4.0);
                    if deed::leading(end, &["job.cancel"], |end| {
                        small_button(end, IconKind::Close, "Stop download", ready, config)
                    }) {
                        answer = Some(NetworkAnswer::Stop);
                    }
                });
            });
        }
    }
    answer
}
