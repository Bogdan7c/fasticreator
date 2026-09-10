//! Центральный Player: кадр заполняет панель, транспорт совпадает с эталоном.

use eframe::egui::{Align, Align2, FontId, Layout, Ui, Vec2};

use crate::config::AppConfig;
use crate::model::project::Clip;
use crate::state::{UiState, format_timecode};
use crate::widgets::chrome::icon_button;
use crate::widgets::icons::IconKind;
use crate::widgets::scene::{SceneParams, concert_frame};

pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
    selected_clip: Option<&Clip>,
    media_duration: f64,
) {
    ui.horizontal(|row| {
        row.add_space(10.0);
        row.colored_label(config.theme.text_primary, "Player");
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.add_space(8.0);
            let _ = icon_button(
                right,
                22.0,
                IconKind::Menu,
                config.theme.text_secondary,
                None,
                "More options",
            );
        });
    });
    let transport = 36.0;
    let available = ui.available_size();
    let frame_area = (available.y - transport).max(80.0);
    let factor = (state.player.preview_zoom / 100.0).clamp(0.5, 1.0);
    let frame_width = (available.x.min(frame_area * config.layout.preview_aspect))
        * factor;
    let frame_height = frame_width / config.layout.preview_aspect;
    // Без выделенного клипа показываем нейтральный кадр без рамки преобразования.
    let params = selected_clip
        .map(|clip| SceneParams {
            scale: clip.style.scale,
            offset_x: clip.style.pos_x,
            offset_y: clip.style.pos_y,
            opacity: clip.style.opacity,
        })
        .unwrap_or(SceneParams {
            scale: 100.0,
            offset_x: 0.0,
            offset_y: 0.0,
            opacity: 0.0,
        });
    ui.allocate_ui_with_layout(
        Vec2::new(available.x, frame_area),
        Layout::top_down(Align::Center),
        |center| {
            center.add_space(((frame_area - frame_height) * 0.5).max(0.0));
            concert_frame(
                center,
                Vec2::new(frame_width, frame_height),
                params,
            );
        },
    );
    ui.horizontal(|transport| {
        transport.spacing_mut().item_spacing.x = 8.0;
        transport.add_space(10.0);
        transport.colored_label(
            config.theme.accent,
            format_timecode(state.player.playhead_secs),
        );
        transport.colored_label(
            config.theme.text_secondary,
            format_timecode(media_duration),
        );
        let _ = icon_button(
            transport,
            22.0,
            IconKind::Volume,
            config.theme.text_secondary,
            None,
            "Sound preview",
        );
        let play_kind = if state.player.is_playing {
            IconKind::Pause
        } else {
            IconKind::Play
        };
        if icon_button(
            transport,
            24.0,
            play_kind,
            config.theme.text_primary,
            None,
            "Play / pause",
        )
        .clicked()
        {
            state.toggle_playback();
        }
        transport.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.spacing_mut().item_spacing.x = 6.0;
            right.add_space(8.0);
            let _ = icon_button(
                right,
                22.0,
                IconKind::Fullscreen,
                config.theme.text_secondary,
                None,
                "Full screen preview",
            );
            right.colored_label(config.theme.text_secondary, "16:9");
            let _ = icon_button(
                right,
                22.0,
                IconKind::Aspect,
                config.theme.text_secondary,
                None,
                "Aspect ratio",
            );
            let _ = icon_button(
                right,
                22.0,
                IconKind::FitFrame,
                config.theme.text_secondary,
                None,
                "Fit to screen",
            );
            right.colored_label(config.theme.text_secondary, "Full");
        });
        let _ = FontId::proportional(11.0);
        let _ = Align2::CENTER_CENTER;
    });
}
