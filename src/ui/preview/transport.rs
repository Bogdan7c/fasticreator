//! Полоса под кадром: время слева, управление воспроизведением по центру, вид кадра справа.
//!
//! Play стоит посередине плеера при любой ширине: руку к нему ведёт привычка, а не взгляд.

use super::timecode::{self, TimecodeEntry};
use super::transport_fit::{self, GAP, PLAY_SIZE, SIDE_INSET, TransportParts};
use super::{PreviewAction, aspect_menu, voice};
use crate::config::AppConfig;
use crate::model::settings::ProjectSettings;
use crate::model::time::Time;
use crate::state::player::{PlayerState, TransportAction};
use crate::state::{UiState, format_timecode};
use crate::theme::fonts;
use crate::theme::shape::{ICON_BUTTON, icon_in};
use crate::widgets::chrome::{draw_focus_ring, icon_button, report_button_accessibility};
use crate::widgets::control::{Availability, ControlState, ControlStyle, Selection};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::widgets::icons::{IconKind, draw_icon};
use crate::widgets::level_meter::level_meter;
use egui::{Align, Layout, Pos2, Rect, Sense, Ui, UiBuilder, Vec2};

pub(super) const HEIGHT: f32 = 46.0;
const TIME_SIZE: f32 = 12.0;

/// Рисует полосу во всю ширину панели.
pub(super) fn show(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
    settings: ProjectSettings,
    duration: Time,
    actions: &mut Vec<PreviewAction>,
) {
    let height = ui.available_height().clamp(0.0, HEIGHT);
    let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let shuttle = shuttle_label(&state.player);
    let parts = transport_fit::parts_for(bar.width(), shuttle.is_some());

    let mut left = ui.new_child(
        UiBuilder::new()
            .max_rect(bar)
            .layout(Layout::left_to_right(Align::Center)),
    );
    left.spacing_mut().item_spacing.x = GAP;
    left.add_space(SIDE_INSET);
    show_time(&mut left, state, config, settings, duration, parts, actions);
    // Ускоренный или обратный ход подписываем: обычная скорость очевидна и так.
    if let Some(label) = shuttle {
        left.label(fonts::strong(label, TIME_SIZE, config.theme.accent));
    }

    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(bar)
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = GAP;
    right.add_space(SIDE_INSET);
    show_view(&mut right, state, config, settings, parts, actions);

    // Центр уступает соседям, только если им тесно.
    let width = transport_fit::playback_width(parts);
    let whole = width
        + if parts.record {
            transport_fit::RECORD
        } else {
            0.0
        };
    let room = left.min_rect().right() + GAP..=right.min_rect().left() - GAP;
    let start = (bar.center().x - width / 2.0)
        .min(room.end() - whole)
        .max(*room.start());
    let center = Rect::from_min_size(Pos2::new(start, bar.top()), Vec2::new(whole, bar.height()));
    let mut playback = ui.new_child(
        UiBuilder::new()
            .max_rect(center)
            .layout(Layout::left_to_right(Align::Center)),
    );
    playback.spacing_mut().item_spacing.x = GAP;
    show_playback(&mut playback, state, config, parts, actions);
}

fn show_time(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
    settings: ProjectSettings,
    duration: Time,
    parts: TransportParts,
    actions: &mut Vec<PreviewAction>,
) {
    let rate = settings.frame_rate();
    if parts.timecode {
        // Поле показывает текущее время и переводит к точному кадру.
        let entry = deed::leading(ui, &["player.seek"], |ui| {
            timecode::show(ui, state.player.playhead(), rate, config)
        });
        match entry {
            Some(TimecodeEntry::GoTo(at)) => {
                actions.push(PreviewAction::Transport(TransportAction::Seek(at)));
            }
            Some(TimecodeEntry::Unreadable) => state.notify(timecode::UNREADABLE),
            None => {}
        }
    }
    if parts.duration {
        // Длительность — граница проекта, а не отдельные часы просмотра.
        ui.label(
            egui::RichText::new(format_timecode(duration, rate))
                .font(fonts::digits(TIME_SIZE))
                .color(config.theme.text_secondary),
        );
    }
}

fn show_playback(
    ui: &mut Ui,
    state: &UiState,
    config: &AppConfig,
    parts: TransportParts,
    actions: &mut Vec<PreviewAction>,
) {
    let mut button = |ui: &mut Ui, shown: bool, icon, label, action: TransportAction| {
        let color = config.theme.text_secondary;
        if shown
            && icon_button(
                ui,
                ICON_BUTTON,
                icon,
                color,
                Selection::Normal,
                label,
                config,
            )
            .leads_to(action.leads_to())
            .clicked()
        {
            actions.push(PreviewAction::Transport(action));
        }
    };
    button(
        ui,
        parts.jumps,
        IconKind::JumpStart,
        "Go to beginning",
        TransportAction::GoToStart,
    );
    button(
        ui,
        parts.steps,
        IconKind::StepBack,
        "Previous frame",
        TransportAction::StepFrames(-1),
    );
    let play = play_button(ui, state.player.is_playing(), config);
    button(
        ui,
        parts.steps,
        IconKind::StepForward,
        "Next frame",
        TransportAction::StepFrames(1),
    );
    button(
        ui,
        parts.jumps,
        IconKind::JumpEnd,
        "Go to end",
        TransportAction::GoToEnd,
    );
    if parts.record && voice::record_button(ui, state.voice.as_ref(), config) {
        actions.push(PreviewAction::RecordVoice);
    }
    if play {
        actions.push(PreviewAction::Transport(TransportAction::TogglePlayback));
    }
}

/// Круглая кнопка Play: самая заметная в плеере. Отдаёт `true` при нажатии.
fn play_button(ui: &mut Ui, playing: bool, config: &AppConfig) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(PLAY_SIZE), Sense::click());
    let state = ControlState::of(&response, Selection::Normal, Availability::enabled());
    let style = ControlStyle::contrast(&config.theme);
    let painter = ui.painter();
    painter.circle_filled(rect.center(), PLAY_SIZE / 2.0, style.fill(state));
    let kind = if playing {
        IconKind::Pause
    } else {
        IconKind::Play
    };
    let square = Rect::from_center_size(rect.center(), Vec2::splat(icon_in(PLAY_SIZE)));
    draw_icon(painter, square, kind, style.text(state));
    draw_focus_ring(ui, rect, PLAY_SIZE / 2.0, state, config);
    report_button_accessibility(&response, Availability::enabled(), "Play / pause");
    response
        .leads_to(TransportAction::TogglePlayback.leads_to())
        .on_hover_text("Play / pause (Space)")
        .clicked()
}

fn show_view(
    ui: &mut Ui,
    state: &UiState,
    config: &AppConfig,
    settings: ProjectSettings,
    parts: TransportParts,
    actions: &mut Vec<PreviewAction>,
) {
    let theme = &config.theme;
    let fit = icon_button(
        ui,
        ICON_BUTTON,
        IconKind::FitFrame,
        theme.text_secondary,
        Selection::Normal,
        "Fit to view",
        config,
    );
    if fit.clicked() {
        actions.push(PreviewAction::Transport(TransportAction::FitToView));
    }
    if parts.aspect {
        aspect_menu(ui, settings.frame_size(), config, actions);
    }
    if parts.monitor {
        let monitored = Selection::of(state.player.monitor_audio);
        let color = if monitored.is_selected() {
            theme.text_primary
        } else {
            theme.text_disabled
        };
        let monitor = icon_button(
            ui,
            ICON_BUTTON,
            IconKind::Volume,
            color,
            // Включённый звук — обычное состояние: подложка выделяла бы его без причины.
            Selection::Normal,
            "Monitor preview audio",
            config,
        );
        if monitor.clicked() {
            let toggle = TransportAction::ToggleAudioMonitoring;
            actions.push(PreviewAction::Transport(toggle));
        }
    }
    if parts.meter {
        let levels = state.player.levels();
        level_meter(ui, levels.output, levels.reduction_db, config);
    }
}

fn shuttle_label(player: &PlayerState) -> Option<String> {
    let rate = player.rate();
    (player.is_playing() && rate != 1.0).then(|| format!("{rate}×").replace('-', "−"))
}
