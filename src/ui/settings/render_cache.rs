//! Как готовить кадры впрок и чем их хранить.
use super::{
    SettingsAction, SettingsView,
    rows::{hint, row, wide},
};
use crate::preferences::touched::Touched;
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    engine::format_trials::{FormatTrials, Verdict},
    state::settings_window::Measuring,
    theme::{fonts, shape::CONTROL_RADIUS},
    widgets::{
        button::{ButtonLook, labelled_button},
        chrome::toggle_switch_with,
        control::{Availability, Selection},
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
        segmented::segmented,
    },
    workspace::{FrameChoice, FrameScale, RenderCacheSettings},
};
use egui::{
    Align, Align2, Color32, FontId, Layout, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    WidgetType, pos2,
};
use media_engine::films::{FilmFormat, FilmQuality};

const ROW_HEIGHT: f32 = 26.0;
const HEADING_HEIGHT: f32 = 30.0;
const TEXT_SIZE: f32 = 12.5;
/// Где начинаются столбцы, в долях ширины таблицы.
const COLUMNS: [f32; 5] = [0.0, 0.42, 0.59, 0.74, 0.87];
const HEADS: [&str; COLUMNS.len()] = ["Format", "1 min, 1080p", "Read", "Write", "Color"];
const DOT: f32 = 4.0;
/// Место под отметку выбранной строки.
const DOT_COLUMN: f32 = 26.0;
const FRAMES_IN_MINUTE: u64 = 30 * 60;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    let current = view.settings.render_cache;
    let mut wanted = current;
    let theme = &config.theme;
    ui.colored_label(
        theme.text_secondary,
        "Slow frames are made ahead and kept on disk, so playback stays smooth.",
    );
    ui.add_space(6.0);
    when(ui, config, &mut wanted);
    what(ui, config, &mut wanted);
    let style = wanted.style(view.formats);
    row(ui, config, "Quality", |knob| {
        if style.format.has_quality() {
            wide(knob, 270.0, |knob| {
                let choices = [
                    (FilmQuality::Compact, "Compact"),
                    (FilmQuality::Balanced, "Balanced"),
                    (FilmQuality::High, "High"),
                ];
                segmented(knob, &choices, &mut wanted.quality, config);
            });
        } else {
            knob.colored_label(theme.text_secondary, "Set by the format itself");
        }
    });
    hint(
        ui,
        config,
        "Used for new frames. What is already made stays as it is.",
    );
    heading(ui, config, (view.formats, view.measuring), actions);
    deed::about(ui, ["render_cache.video"], |ui| {
        table(ui, config, view.formats, &mut wanted)
    });
    ui.add_space(6.0);
    ui.colored_label(theme.text_secondary, good_for(style.format));
    let touched = Touched::between(current, wanted);
    actions.extend(touched.map(SettingsAction::SetRenderCache));
}

/// Считать ли в фоне и через сколько после правки.
fn when(ui: &mut Ui, config: &AppConfig, wanted: &mut RenderCacheSettings) {
    const LABEL: &str = "Render in background";
    row(ui, config, LABEL, |knob| {
        let on = Selection::of(wanted.in_background);
        if toggle_switch_with(knob, on, LABEL, Availability::enabled(), config).clicked() {
            wanted.in_background = !wanted.in_background;
        }
        if !wanted.in_background {
            knob.colored_label(config.theme.text_secondary, "frames are made on export");
            return;
        }
        knob.colored_label(config.theme.text_secondary, "starts after");
        let waits = RenderCacheSettings::WAITS_SECONDS;
        let spec = NumberSpec::new("settings_cache_wait", "Starts after")
            .range(f64::from(*waits.start())..=f64::from(*waits.end()))
            .suffix(" s")
            .width(56.0);
        let value = NumberValue::Single(f64::from(wanted.start_after_seconds));
        let field = NumberField::new(spec, value, config);
        if let NumberEdit::Changed(seconds) = field.show(knob, Availability::enabled()).edit {
            // Поле уже держит число в своих границах.
            wanted.start_after_seconds = seconds as u32;
        }
        knob.colored_label(config.theme.text_secondary, "without edits");
    });
}

/// Какие кадры монтажа готовить и в каком размере.
fn what(ui: &mut Ui, config: &AppConfig, wanted: &mut RenderCacheSettings) {
    row(ui, config, "What to render", |knob| {
        wide(knob, 350.0, |knob| {
            let choices = [
                (FrameChoice::Off, "Off"),
                (FrameChoice::Smart, "Smart"),
                (FrameChoice::Everything, "Everything"),
                (FrameChoice::ByHand, "By hand"),
            ];
            segmented(knob, &choices, &mut wanted.frames, config);
        });
    });
    let about = match wanted.frames {
        FrameChoice::Off => "The montage is always drawn live.",
        FrameChoice::Smart => "Renders only what this computer cannot play live.",
        FrameChoice::Everything => "Renders the whole montage. Takes the most disk space.",
        FrameChoice::ByHand => "Renders a range when you ask: right-click the ruler, Render range.",
    };
    hint(ui, config, about);
    if wanted.frames == FrameChoice::Smart {
        const LABEL: &str = "Count as slow";
        row(ui, config, LABEL, |knob| {
            knob.colored_label(config.theme.text_secondary, "above");
            let shares = RenderCacheSettings::SLOW_PERCENTS;
            let spec = NumberSpec::new("settings_cache_slow", LABEL)
                .range(f64::from(*shares.start())..=f64::from(*shares.end()))
                .suffix(" %")
                .width(56.0);
            let value = NumberValue::Single(f64::from(wanted.slow_percent));
            let field = NumberField::new(spec, value, config);
            if let NumberEdit::Changed(percent) = field.show(knob, Availability::enabled()).edit {
                wanted.slow_percent = percent as u32;
            }
            knob.colored_label(config.theme.text_secondary, "of the time a frame has");
        });
    }
    row(ui, config, "Size", |knob| {
        wide(knob, 200.0, |knob| {
            let choices = [
                (FrameScale::AsProject, "As project"),
                (FrameScale::Half, "Half"),
            ];
            segmented(knob, &choices, &mut wanted.size, config);
        });
    });
    hint(
        ui,
        config,
        "Half is quicker and four times lighter. Export never uses these frames.",
    );
}

/// Название таблицы, откуда в ней числа и кнопка нового замера.
fn heading(
    ui: &mut Ui,
    config: &AppConfig,
    (formats, measuring): (&FormatTrials, Option<Measuring>),
    actions: &mut Vec<SettingsAction>,
) {
    ui.add_space(4.0);
    // Высота известна заранее: иначе кнопка встала бы ниже подписи.
    let size = Vec2::new(ui.available_width(), HEADING_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |line| {
        line.label(fonts::strong(
            "Video format",
            13.5,
            config.theme.text_primary,
        ));
        let text = match measuring {
            // Все пробы сорвались: чисел нет ни одного.
            None if formats.is_blank() => "not measured yet".to_owned(),
            None => "measured on this computer".to_owned(),
            Some(Measuring { format: None, .. }) => "waiting for the video card…".to_owned(),
            Some(Measuring {
                format: Some(format),
                left,
            }) => {
                let number = FilmFormat::ALL.len() + 1 - left.min(FilmFormat::ALL.len());
                let all = FilmFormat::ALL.len();
                format!("measuring {}, {number} of {all}…", name(format))
            }
        };
        line.colored_label(config.theme.text_secondary, text);
        let availability = if measuring.is_some() {
            Availability::disabled("Already measuring")
        } else {
            Availability::enabled()
        };
        let look = ButtonLook::Raised;
        if labelled_button(line, None, "Measure again", look, availability, config)
            .leads_to(&["cache.measure"])
            .clicked()
        {
            actions.push(SettingsAction::MeasureFormats);
        }
    });
    ui.add_space(4.0);
}

fn table(
    ui: &mut Ui,
    config: &AppConfig,
    formats: &FormatTrials,
    wanted: &mut RenderCacheSettings,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let size = Vec2::new(ui.available_width(), ROW_HEIGHT);
    let (head, _) = ui.allocate_exact_size(size, Sense::hover());
    cells(ui, head, HEADS, config.theme.text_disabled);
    let auto = format!("Auto · {}", name(formats.best()));
    if format_row(ui, config, &auto, Numbers::Hidden, wanted.video.is_none()) {
        wanted.video = None;
    }
    for format in FilmFormat::ALL {
        let numbers = match (formats.of(format), formats.broken(format)) {
            (None, Some(_)) => Numbers::Unfinished(format),
            (verdict, _) => Numbers::Of(format, verdict),
        };
        let is_chosen = wanted.video == Some(format);
        if format_row(ui, config, name(format), numbers, is_chosen) {
            wanted.video = Some(format);
        }
    }
}

/// Что стоит в строке после названия.
#[derive(Clone, Copy)]
enum Numbers {
    /// Строка Auto: её числа — это числа выбранного ею формата, они есть ниже.
    Hidden,
    Of(FilmFormat, Option<Verdict>),
    /// Проба сорвалась и ничего о формате не сказала.
    Unfinished(FilmFormat),
}

/// Строка таблицы. Отвечает, выбрали ли её.
fn format_row(
    ui: &mut Ui,
    config: &AppConfig,
    label: &str,
    numbers: Numbers,
    is_chosen: bool,
) -> bool {
    let theme = &config.theme;
    let is_broken = matches!(numbers, Numbers::Of(_, Some(Verdict::Fails)));
    let sense = if is_broken {
        Sense::hover()
    } else {
        Sense::click()
    };
    let size = Vec2::new(ui.available_width(), ROW_HEIGHT);
    let (rect, row) = ui.allocate_exact_size(size, sense);
    row.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, !is_broken, is_chosen, label));
    let fill = if is_chosen {
        Some(theme.surface_selected)
    } else {
        (!is_broken && (row.hovered() || row.has_focus())).then_some(theme.surface_hover)
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, CONTROL_RADIUS, fill);
    }
    if is_chosen {
        let center = pos2(rect.left() + DOT_COLUMN / 2.0, rect.center().y);
        ui.painter().circle_filled(center, DOT, theme.accent);
    } else {
        let line = Stroke::new(1.0, theme.panel_edge);
        let bottom = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 1.0), rect.max);
        ui.painter()
            .rect_stroke(bottom, 0.0, line, StrokeKind::Inside);
    }
    let (size, read, write, color) = numbers_text(numbers);
    let ink = if is_broken {
        theme.text_disabled
    } else {
        theme.text_primary
    };
    cells(ui, rect, [label, &size, &read, &write, color], ink);
    let clicked = row.clicked();
    if is_broken {
        row.on_hover_text("This computer cannot write or read this format");
    } else if matches!(numbers, Numbers::Unfinished(_)) {
        row.on_hover_text(
            "The check did not finish and says nothing about this format. Measure again",
        );
    }
    clicked && !is_chosen
}

fn numbers_text(numbers: Numbers) -> (String, String, String, &'static str) {
    let dash = || "—".to_owned();
    let (format, verdict) = match numbers {
        Numbers::Hidden => return Default::default(),
        Numbers::Unfinished(format) => {
            return ("no answer".to_owned(), dash(), dash(), color_of(format));
        }
        Numbers::Of(format, verdict) => (format, verdict),
    };
    let color = color_of(format);
    match verdict {
        Some(Verdict::Works(trial)) => {
            let milliseconds = |time: std::time::Duration| {
                let time = time.as_secs_f64() * 1000.0;
                format!("{time:.1} ms")
            };
            let minute = (trial.frame_bytes * FRAMES_IN_MINUTE) as f64 / 1e9;
            (
                format!("{minute:.2} GB"),
                milliseconds(trial.read),
                milliseconds(trial.write),
                color,
            )
        }
        Some(Verdict::Fails) => ("not supported".to_owned(), dash(), dash(), color),
        None => (dash(), dash(), dash(), color),
    }
}

fn cells(ui: &Ui, rect: Rect, texts: [&str; COLUMNS.len()], ink: Color32) {
    let left = rect.left() + DOT_COLUMN;
    let width = rect.right() - left;
    for (text, column) in texts.into_iter().zip(COLUMNS) {
        let place = pos2(left + width * column, rect.center().y);
        let font = FontId::proportional(TEXT_SIZE);
        ui.painter()
            .text(place, Align2::LEFT_CENTER, text, font, ink);
    }
}

pub(super) const fn name(format: FilmFormat) -> &'static str {
    match format {
        FilmFormat::Hevc => "HEVC",
        FilmFormat::HevcSparse => "HEVC, key every 15 frames",
        FilmFormat::Av1 => "AV1",
        FilmFormat::H264 => "H.264",
        FilmFormat::ProResLight => "ProRes 422 LT",
        FilmFormat::ProRes => "ProRes 422",
        FilmFormat::ProResHigh => "ProRes 422 HQ",
        FilmFormat::Apv => "APV 422",
    }
}

const fn color_of(format: FilmFormat) -> &'static str {
    match format {
        FilmFormat::Hevc | FilmFormat::HevcSparse | FilmFormat::Av1 => "10-bit 4:2:0",
        FilmFormat::H264 => "8-bit 4:2:0",
        FilmFormat::ProResLight | FilmFormat::ProRes | FilmFormat::ProResHigh | FilmFormat::Apv => {
            "10-bit 4:2:2"
        }
    }
}

pub(super) const fn good_for(format: FilmFormat) -> &'static str {
    match format {
        FilmFormat::Hevc => "HEVC: small files, and any frame opens at once.",
        FilmFormat::HevcSparse => "Sparse key frames: the smallest files, but jumps are slower.",
        FilmFormat::Av1 => "AV1: a little smaller than HEVC. Older video cards cannot write it.",
        FilmFormat::H264 => "H.264: for older video cards. Smooth skies may show steps.",
        FilmFormat::ProResLight => "ProRes LT: finer color edges for moderate space.",
        FilmFormat::ProRes => "ProRes 422: finer color edges, holds strong grading.",
        FilmFormat::ProResHigh => "ProRes HQ: the closest to the original, and the largest.",
        FilmFormat::Apv => "APV: color as fine as in ProRes for less space.",
    }
}
