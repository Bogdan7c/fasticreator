//! Стрелка у строки настроек, которую человек поменял: возвращает обычное значение. Та же, что у ручек инспектора. У нетронутой строки её нет.
//!
//! Рисует её сама строка ([`super::rows::row`]): что на странице меняли, ей говорит страница. Какая настройка в какой строке, сказано здесь, в одном списке.
use crate::{
    config::AppConfig,
    preferences::tree::tree_of,
    state::settings_window::SettingsPage,
    widgets::{
        chrome::{IconButtonSpec, icon_button_with},
        control::{Availability, Selection},
        deed::{self, LeadsTo as _},
        icons::IconKind,
    },
    workspace::{Setting, WorkspaceSettings, setting_named},
};
use egui::{Id, Pos2, Rect, Ui, UiBuilder, Vec2};
use std::sync::Arc;

const SIDE: f32 = 16.0;

/// Подпись строки и настройки, которые она меняет.
type Row = (&'static str, &'static [&'static str]);

/// Строки страницы. Чего здесь нет, у того обычное значение выбирают иначе, и причина названа в проверке.
const fn rows_of(page: SettingsPage) -> &'static [Row] {
    match page {
        SettingsPage::General => &[
            ("Theme", &["interface.theme"]),
            ("Interface size", &["interface.scale"]),
            ("Autosave", &["project.autosave"]),
            ("Save every", &["project.autosave_seconds"]),
            ("Safety copies", &["unsaved_work.safety_copies"]),
            ("Copy every", &["unsaved_work.every_seconds"]),
            ("Keep discarded work", &["unsaved_work.discarded_days"]),
            ("Keep music whole", &["speech.keep_music"]),
            ("Voice countdown", &["voice.countdown_seconds"]),
            ("Round motion paths", &["motion.round_paths"]),
            ("Snap on the picture", &["frame_snap.on"]),
            ("Same animation length", &["motion.seconds"]),
        ],
        SettingsPage::Timeline => &[
            ("Clip dropped on another", &["occupied.clip"]),
            ("Press against a neighbor", &["occupied.press_within"]),
        ],
        SettingsPage::Playback => &[
            ("Pause while scrubbing", &["playback.pause_on_scrub"]),
            ("Preview effects on hover", &["library.hover_previews"]),
            ("Select clips on the picture", &["preview.picture_picking"]),
            ("Without a selection", &["originals.seconds"]),
            ("Play when ready", &["originals.play_when_ready"]),
            ("Repeat", &["originals.repeat"]),
        ],
        SettingsPage::RenderCache => &[
            (
                "Render in background",
                &[
                    "render_cache.in_background",
                    "render_cache.start_after_seconds",
                ],
            ),
            ("What to render", &["render_cache.frames"]),
            ("Count as slow", &["render_cache.slow_percent"]),
            ("Size", &["render_cache.size"]),
            ("Quality", &["render_cache.quality"]),
        ],
        SettingsPage::Proxies => &[
            ("Use proxies", &["proxies.in_use"]),
            ("Make for", &["proxies.files"]),
            ("Count as heavy", &["proxies.heavy_percent"]),
            ("Size", &["proxies.size"]),
            ("Part", &["proxies.divisor"]),
            ("Never smaller than", &["proxies.least_side"]),
            ("Resolution", &["proxies.long_side"]),
            ("Written by", &["proxies.coder"]),
            ("Encoder options", &["proxies.options"]),
            ("Space is set by", &["proxies.measure"]),
            ("Quality", &["proxies.quality"]),
            ("Bitrate", &["proxies.megabits"]),
            ("Key frame every", &["proxies.key_every"]),
            ("Sharpen on pause", &["proxies.sharpen_stills"]),
            ("After", &["proxies.sharpen_after_ms"]),
        ],
        SettingsPage::Tracking => &[
            ("Neural network", &["tracking.network"]),
            ("Look every", &["tracking.every_frames"]),
            ("Object model", &["tracking.model"]),
            ("Surface model", &["tracking.surfaces"]),
            ("Title on a face", &["tracking.title_on_face"]),
            ("Title on an object", &["tracking.title_on_object"]),
            ("Effect, face hidden", &["tracking.effect_on_hidden_face"]),
            ("Dropping picks", &["tracking.prefers_surfaces"]),
            ("Skip background", &["tracking.skips_background"]),
            ("Face confidence", &["tracking.face_confidence"]),
        ],
        SettingsPage::ObjectMasks => &[
            ("Start after picking", &["object_masks.start_at_once"]),
            ("Order", &["object_masks.order"]),
            ("Edge detail", &["object_masks.edge_size"]),
        ],
        SettingsPage::Detail => &[
            ("Starting resolution", &["detail.size"]),
            ("Starting quality", &["detail.quality"]),
            ("Starting strength", &["detail.strength"]),
            ("Calm flicker", &["detail.calm"]),
            ("Longest side", &["detail.longest"]),
        ],
        SettingsPage::Noise => &[
            ("Neighboring frames", &["noise.frames"]),
            ("Starting strength", &["noise.strength"]),
        ],
        SettingsPage::SmoothMotion => &[
            ("Motion detail", &["smooth_motion.detail"]),
            ("Motion blur", &["smooth_motion.shutter"]),
            ("Blur frames", &["smooth_motion.samples"]),
            ("Find cuts inside clips", &["smooth_motion.find_cuts"]),
            ("Skip repeated frames", &["smooth_motion.repeats"]),
        ],
        SettingsPage::Storage => &[
            ("Use up to", &["storage.limit_gb"]),
            ("Keep outdated frames", &["storage.keep_outdated"]),
            ("Keep unused work", &["storage.keep_unused"]),
        ],
        // У записи чёрного ящика свой общий сброс, а кого и куда пускать, обычного значения не имеет.
        SettingsPage::Diagnostics | SettingsPage::Connections => &[],
    }
}

/// Что на открытой странице стоит не как обычно и что из этого попросили вернуть.
#[derive(Clone, Default)]
struct Page {
    rows: &'static [Row],
    changed: Arc<[(&'static str, Vec<&'static Setting>)]>,
    asked: Vec<&'static Setting>,
}

fn page_id() -> Id {
    Id::new("settings_returns")
}

/// Рисует страницу и отдаёт настройки, которым человек вернул обычное значение.
pub(super) fn on_page(
    ui: &mut Ui,
    page: SettingsPage,
    settings: &WorkspaceSettings,
    draw: impl FnOnce(&mut Ui),
) -> Vec<&'static Setting> {
    let now = tree_of(settings);
    let changed = rows_of(page).iter().filter_map(|(label, names)| {
        let own = names.iter().filter_map(|name| setting_named(name));
        let changed: Vec<_> = own.filter(|own| !own.is_usual_in(&now)).collect();
        (!changed.is_empty()).then_some((*label, changed))
    });
    let shown = Page {
        rows: rows_of(page),
        changed: changed.collect(),
        asked: Vec::new(),
    };
    ui.data_mut(|memory| memory.insert_temp(page_id(), shown));
    draw(ui);
    let shown = ui.data_mut(|memory| memory.remove_temp::<Page>(page_id()));
    shown.unwrap_or_default().asked
}

/// Настройки строки `label`, как их зовёт язык: у ручки о них и спрашивают.
pub(super) fn named_by(ui: &Ui, label: &str) -> &'static [&'static str] {
    let page = ui.data(|memory| memory.get_temp::<Page>(page_id()));
    let rows = page.map_or::<&[Row], _>(&[], |page| page.rows);
    let own = rows.iter().find(|(known, _)| *known == label);
    own.map_or(&[], |(_, names)| names)
}

/// Стрелка строки `label` с серединой в `center`. Нечего возвращать — не рисует ничего.
pub(super) fn beside(ui: &mut Ui, config: &AppConfig, label: &str, center: Pos2) {
    let Some(shown) = ui.data(|memory| memory.get_temp::<Page>(page_id())) else {
        return;
    };
    let Some((_, changed)) = shown.changed.iter().find(|(own, _)| *own == label) else {
        return;
    };
    let hint = format!("Reset {label}");
    let button = IconButtonSpec {
        size: SIDE,
        kind: IconKind::Reset,
        color: config.theme.text_secondary,
        selection: Selection::Normal,
        tooltip: &hint,
    };
    let place = Rect::from_center_size(center, Vec2::splat(SIDE));
    let mut beside = ui.new_child(UiBuilder::new().id_salt(("reset", label)).max_rect(place));
    let arrow = icon_button_with(&mut beside, button, Availability::enabled(), config);
    // Закрытое для программ возвращает один владелец.
    let is_closed = changed.iter().all(|own| own.is_closed());
    let arrow = if is_closed {
        arrow.leads_to(deed::OWNER_ONLY)
    } else {
        arrow.leads_to(&["settings.reset"])
    };
    let arrow = arrow.about(changed.iter().map(|own| &own.name));
    if arrow.clicked() {
        let asked = Page {
            asked: changed.clone(),
            ..shown.clone()
        };
        ui.data_mut(|memory| memory.insert_temp(page_id(), asked));
    }
}

#[cfg(test)]
pub(crate) fn rows_with_arrows() -> impl Iterator<Item = (SettingsPage, Row)> {
    let pages = SettingsPage::ALL.into_iter();
    pages.flat_map(|page| rows_of(page).iter().map(move |row| (page, *row)))
}
