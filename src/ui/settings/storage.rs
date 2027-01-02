//! Сколько места занимает то, что посчитано впрок, и где оно лежит.
use super::{
    SettingsAction, SettingsView,
    rows::{hint, row, wide},
};
use crate::preferences::touched::Touched;
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    engine::cache_care::{CacheKind, CacheUsage},
    theme::AppTheme,
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
        segmented::segmented,
    },
    workspace::{KeepFor, StorageSettings},
};
use egui::{Align, Color32, Layout, Rect, Sense, Ui, Vec2, pos2};

const BAR_HEIGHT: f32 = 10.0;
const ROW_HEIGHT: f32 = 30.0;
const SWATCH: f32 = 8.0;
const KEEP_WIDTH: f32 = 350.0;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    usage: Option<CacheUsage>,
    actions: &mut Vec<SettingsAction>,
) {
    let theme = &config.theme;
    ui.colored_label(
        theme.text_secondary,
        "Work done ahead is kept on disk. It can always be made again.",
    );
    ui.add_space(6.0);
    let storage = &view.settings.storage;
    let mut wanted = storage.clone();
    deed::leading(ui, deed::OWNER_ONLY, |ui| {
        row(ui, config, "Use up to", |knob| {
            let limits = StorageSettings::LIMITS_GB;
            let spec = NumberSpec::new("settings_cache_limit", "Use up to")
                .range(f64::from(*limits.start())..=f64::from(*limits.end()))
                .suffix(" GB")
                .width(84.0);
            let value = NumberValue::Single(f64::from(storage.limit_gb));
            let field = NumberField::new(spec, value, config);
            if let NumberEdit::Changed(limit) = field.show(knob, Availability::enabled()).edit {
                // Поле уже держит число в своих границах.
                wanted.limit_gb = limit as u32;
            }
        })
    });
    hint(
        ui,
        config,
        "When space runs out, outdated work goes first, then the oldest.",
    );
    let outdated = [
        (KeepFor::TenMinutes, "10 min"),
        (KeepFor::Day, "1 day"),
        (KeepFor::Week, "7 days"),
        (KeepFor::Month, "30 days"),
        (KeepFor::Always, "Always"),
    ];
    deed::leading(ui, deed::OWNER_ONLY, |ui| {
        keep_row(
            ui,
            config,
            "Keep outdated frames",
            &outdated,
            &mut wanted.keep_outdated,
        )
    });
    hint(
        ui,
        config,
        "Frames that no longer match the edit. While they are kept, undo finds them ready.",
    );
    let unused = [
        (KeepFor::Week, "7 days"),
        (KeepFor::Month, "30 days"),
        (KeepFor::ThreeMonths, "90 days"),
        (KeepFor::Always, "Always"),
    ];
    deed::leading(ui, deed::OWNER_ONLY, |ui| {
        keep_row(
            ui,
            config,
            "Keep unused work",
            &unused,
            &mut wanted.keep_unused,
        )
    });
    hint(
        ui,
        config,
        "Anything here that no project has used for this long is removed.",
    );
    let touched = Touched::between(storage.clone(), wanted);
    actions.extend(touched.map(SettingsAction::SetStorage));
    row(ui, config, "Folder", |knob| {
        deed::about(knob, ["storage.folder"], |knob| {
            folder_buttons(knob, config, storage, actions)
        });
    });
    let is_waiting = view.cache_home != view.next_cache_home;
    let shown = view.next_cache_home.display();
    let text = if is_waiting {
        format!("{shown}\nUsed after a restart. The old folder keeps its files.")
    } else {
        shown.to_string()
    };
    hint(ui, config, &text);
    let Some(usage) = usage else {
        ui.colored_label(theme.text_secondary, "Counting…");
        return;
    };
    bar(ui, theme, &usage, storage.limit());
    ui.add_space(4.0);
    for (kind, bytes) in CacheKind::ALL.into_iter().zip(usage.0) {
        kind_row(ui, config, kind, bytes, actions);
    }
}

fn keep_row(
    ui: &mut Ui,
    config: &AppConfig,
    label: &str,
    choices: &[(KeepFor, &str)],
    current: &mut KeepFor,
) {
    row(ui, config, label, |knob| {
        wide(knob, KEEP_WIDTH, |knob| {
            segmented(knob, choices, current, config);
        });
    });
}

fn folder_buttons(
    ui: &mut Ui,
    config: &AppConfig,
    storage: &StorageSettings,
    actions: &mut Vec<SettingsAction>,
) {
    let mut button = |label: &str| {
        let ready = Availability::enabled();
        labelled_button(ui, None, label, ButtonLook::Raised, ready, config).clicked()
    };
    if button("Change folder…") {
        actions.push(SettingsAction::ChooseCacheFolder);
    }
    if storage.folder.is_some() && button("Use the usual folder") {
        actions.push(SettingsAction::UseUsualCacheFolder);
    }
}

/// Серые от светлого к тёмному. Готовые кадры и копии занимают больше всего места, и только у них
/// есть оттенок.
fn color_of(kind: CacheKind, theme: &AppTheme) -> Color32 {
    match kind {
        CacheKind::CleanVoices => theme.text_primary,
        CacheKind::Cutouts => theme.accent,
        CacheKind::Covers => theme.slider_fill,
        CacheKind::CameraMotion => theme.text_secondary,
        CacheKind::Edges => theme.switch_off,
        CacheKind::CleanFootage => theme.clip_text,
        CacheKind::DetailedFootage => theme.clip_compound,
        CacheKind::SmoothFrames => theme.clip_audio,
        CacheKind::Frames => theme.accent_soft,
        CacheKind::Originals => theme.contrast_pressed,
        CacheKind::Proxies => theme.clip_video,
        CacheKind::Transcripts => theme.text_disabled,
    }
}

fn bar(ui: &mut Ui, theme: &AppTheme, usage: &CacheUsage, limit: u64) {
    let size = Vec2::new(ui.available_width(), BAR_HEIGHT);
    let (track, _) = ui.allocate_exact_size(size, Sense::hover());
    let radius = BAR_HEIGHT / 2.0;
    ui.painter().rect_filled(track, radius, theme.slider_track);
    // Занято может быть и больше предела: свежее не убирают сразу.
    let whole = limit.max(usage.whole()).max(1) as f32;
    let mut left = track.left();
    for (kind, bytes) in CacheKind::ALL.into_iter().zip(usage.0) {
        let right = left + track.width() * bytes as f32 / whole;
        let part = Rect::from_min_max(pos2(left, track.top()), pos2(right, track.bottom()));
        // Скругление принадлежит дорожке, поэтому каждая часть — её же вырезка.
        let painter = ui.painter().with_clip_rect(part);
        painter.rect_filled(track, radius, color_of(kind, theme));
        left = right;
    }
}

fn kind_row(
    ui: &mut Ui,
    config: &AppConfig,
    kind: CacheKind,
    bytes: u64,
    actions: &mut Vec<SettingsAction>,
) {
    let theme = &config.theme;
    let size = Vec2::new(ui.available_width(), ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        let (swatch, _) = row.allocate_exact_size(Vec2::splat(SWATCH), Sense::hover());
        let color = color_of(kind, theme);
        row.painter().rect_filled(swatch, SWATCH / 4.0, color);
        row.label(kind.label());
        row.with_layout(Layout::right_to_left(Align::Center), |end| {
            let availability = if bytes > 0 {
                Availability::enabled()
            } else {
                Availability::disabled("Nothing to clear")
            };
            let look = ButtonLook::Raised;
            let clear = labelled_button(end, None, "Clear", look, availability, config);
            let clear = clear.leads_to(&["cache.clear"]).about([kind.label()]);
            if clear.clicked() {
                actions.push(SettingsAction::ClearCache(kind));
            }
            end.colored_label(theme.text_secondary, size_text(bytes));
        });
    });
}

/// Размер словами. Мелочь меньше десятой доли мегабайта — это ещё не ноль.
pub(crate) fn size_text(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1e6;
    match bytes {
        0 => "Empty".to_owned(),
        1..100_000 => "< 0.1 MB".to_owned(),
        100_000..1_000_000_000 => format!("{megabytes:.1} MB"),
        _ => format!("{:.1} GB", megabytes / 1000.0),
    }
}

/// Сколько места дала очистка.
pub(crate) fn freed_text(bytes: u64) -> String {
    match bytes {
        0 => "There was nothing to clear.".to_owned(),
        _ => format!("Cleared {} from the disk.", size_text(bytes)),
    }
}

#[cfg(test)]
mod tests {
    use super::size_text;

    #[test]
    fn sizes_are_read_at_a_glance() {
        assert_eq!(size_text(0), "Empty");
        assert_eq!(size_text(40), "< 0.1 MB");
        assert_eq!(size_text(1_040_000), "1.0 MB");
        assert_eq!(size_text(4_620_000_000), "4.6 GB");
    }
}
