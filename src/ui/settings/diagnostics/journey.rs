//! Раскрытое происшествие: на что ушло время, что из чего выросло и чем кончилось.
use super::{CARD_PADDING, words};
use crate::{
    black_box::{Cause, Incident, Journey, JourneyLink, Kin, Opened},
    config::AppConfig,
    theme::{
        fonts,
        shape::{CONTROL_RADIUS, SMALL_RADIUS},
    },
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
    },
    workspace::{BlackBoxSettings, Detail},
};
use egui::{Align, Label, Layout, Rect, RichText, Sense, Ui, Vec2};
use std::time::Duration;
use trace::Id;

const TIME_WIDTH: f32 = 76.0;
const STRIP: Vec2 = Vec2::new(120.0, 8.0);
/// Уже этого полоску не разглядеть.
const LEAST_BAR: f32 = 3.0;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    (incident, opened): (&Incident, &Opened),
    wanted: &mut BlackBoxSettings,
) {
    let theme = &config.theme;
    let frame = egui::Frame::new()
        .fill(theme.card_bg)
        .stroke(egui::Stroke::new(1.0, theme.panel_edge))
        .corner_radius(CONTROL_RADIUS)
        .inner_margin(CARD_PADDING);
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        match opened {
            Opened::Reading => {
                ui.colored_label(theme.text_secondary, "Reading the records\u{2026}");
            }
            Opened::Gone => {
                ui.colored_label(theme.text_secondary, "This moment is no longer kept.");
            }
            Opened::Told(journey) => {
                if incident.cause == Cause::NeedsTimings {
                    offer_timings(ui, config, wanted);
                }
                told(ui, config, journey);
            }
        }
    });
}

/// Причину без длительностей не назвать. Включить их для следующего раза можно прямо отсюда.
fn offer_timings(ui: &mut Ui, config: &AppConfig, wanted: &mut BlackBoxSettings) {
    ui.colored_label(config.theme.text_primary, words::NO_TIMINGS);
    if wanted.detail() == Detail::Timings {
        ui.colored_label(config.theme.text_secondary, words::TIMINGS_ARE_ON);
    } else {
        let ready = Availability::enabled();
        let look = ButtonLook::Raised;
        let label = "Record timings from now on";
        if labelled_button(ui, None, label, look, ready, config).clicked() {
            wanted.set_detail(Detail::Timings);
        }
    }
    ui.add_space(6.0);
}

fn told(ui: &mut Ui, config: &AppConfig, journey: &Journey) {
    let theme = &config.theme;
    let quiet = theme.text_secondary;
    if journey.links.is_empty() {
        let why = if journey.is_complete {
            words::NOTHING_TO_FOLLOW
        } else {
            words::BEGINNING_IS_GONE
        };
        ui.colored_label(quiet, why);
        return;
    }
    if !journey.delays.is_empty() {
        title(ui, config, "Where the time went");
        for (step, length) in &journey.delays {
            line(
                ui,
                config,
                &words::length_text(*length),
                words::step_text(*step),
            );
        }
        ui.add_space(6.0);
    }
    let whole = whole_length(journey);
    for (kin, heading) in [
        (Kin::Origin, "What led to it"),
        (Kin::Itself, "The moment itself"),
        (Kin::Consequence, "What came of it"),
    ] {
        let links: Vec<_> = journey
            .links
            .iter()
            .filter(|link| link.kin == kin)
            .collect();
        if links.is_empty() {
            continue;
        }
        title(ui, config, heading);
        for link in links {
            line_with(
                ui,
                config,
                &begins_text(link.begins),
                &link_text(link),
                |cell| {
                    strip(cell, config, link, whole);
                },
            );
        }
        ui.add_space(6.0);
    }
    title(ui, config, "How it ended");
    if journey.ends.is_empty() {
        ui.colored_label(quiet, words::NEVER_ARRIVED);
    }
    for end in &journey.ends {
        line(
            ui,
            config,
            &begins_text(Some(end.after)),
            arrival_text(&end.by),
        );
    }
    ui.add_space(6.0);
    for note in notes(journey) {
        ui.colored_label(quiet, note);
    }
}

fn title(ui: &mut Ui, config: &AppConfig, text: &str) {
    ui.label(fonts::strong(text, 13.0, config.theme.text_primary));
}

/// Время слева столбцом, слова справа.
fn line(ui: &mut Ui, config: &AppConfig, time: &str, text: &str) {
    line_with(ui, config, time, text, |_| {});
}

/// То же, а между временем и словами — `between`.
fn line_with(
    ui: &mut Ui,
    config: &AppConfig,
    time: &str,
    text: &str,
    between: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|line| {
        let time = RichText::new(time).monospace().size(12.0);
        let time = Label::new(time.color(config.theme.text_secondary));
        let height = line.spacing().interact_size.y;
        let place = Layout::left_to_right(Align::Center);
        line.allocate_ui_with_layout(Vec2::new(TIME_WIDTH, height), place, |cell| {
            cell.set_min_width(TIME_WIDTH);
            cell.add(time);
        });
        between(line);
        line.colored_label(config.theme.text_primary, text);
    });
}

/// Когда кончилось последнее звено. От начала до него растянута каждая полоска.
fn whole_length(journey: &Journey) -> Duration {
    let ends = journey.links.iter();
    let ends = ends.filter_map(|link| Some(link.begins? + link.lasted));
    ends.max().unwrap_or_default()
}

/// Место звена на общей дороге: полоски друг под другом показывают, что шло одновременно. Сама она молчит: время и длина уже
/// сказаны словами.
fn strip(ui: &mut Ui, config: &AppConfig, link: &JourneyLink, whole: Duration) {
    let theme = &config.theme;
    let (track, _) = ui.allocate_exact_size(STRIP, Sense::hover());
    ui.painter()
        .rect_filled(track, SMALL_RADIUS, theme.field_bg);
    let Some(begins) = link.begins else {
        return;
    };
    let share = |at: Duration| match whole.is_zero() {
        true => 0.0,
        false => at.as_secs_f32() / whole.as_secs_f32(),
    };
    // Мгновенное тоже должно быть видно, и за край дороги оно не выходит.
    let left = track.left() + (track.width() - LEAST_BAR) * share(begins);
    let width = (track.width() * share(link.lasted)).max(LEAST_BAR);
    let right = (left + width).min(track.right());
    let bar = Rect::from_x_y_ranges(left..=right, track.y_range());
    let color = if link.kin == Kin::Itself {
        theme.accent
    } else {
        theme.text_secondary
    };
    ui.painter().rect_filled(bar, SMALL_RADIUS, color);
}

fn begins_text(begins: Option<Duration>) -> String {
    begins.map_or_else(
        || "?".to_owned(),
        |begins| format!("+{}", words::length_text(begins)),
    )
}

/// Звено одной строкой: что это, сколько длилось и во что разветвилось.
fn link_text(link: &JourneyLink) -> String {
    let mut parts = vec![what(link).to_owned()];
    if link.lasted >= Duration::from_millis(1) {
        parts.push(format!("took {}", words::length_text(link.lasted)));
    }
    if link.effects > 1 {
        parts.push(format!("led to {} things", link.effects));
    }
    parts.join(" \u{b7} ")
}

fn what(link: &JourneyLink) -> &'static str {
    match link.id {
        Id::Operation(_) => "A change was asked for",
        Id::Revision(_) => "The project got a new version",
        Id::Variant(_) => "A variant of the project",
        Id::Plan(_) => "The timeline was put together for playing",
        Id::Frame(_) => "A frame",
        Id::Submission(_) => "Work of the video card",
        // Работа и отдельная запись о себе ничего не говорят: слова даёт первая метка.
        Id::Job(_) | Id::Event(_) => link
            .said
            .iter()
            .find_map(|name| work(name))
            .unwrap_or(OTHER),
    }
}

const OTHER: &str = "Other work";

/// Чем занималась работа. Имена меток — из `docs/core/events.md`.
fn work(label: &str) -> Option<&'static str> {
    const WORKS: &[(&str, &str)] = &[
        ("decoding.wait_open", "Waiting for a file to open"),
        ("decoding.open", "Opening a file"),
        ("decoding.import", "Handing the picture to the video card"),
        ("decoding.", "Reading a file"),
        ("playback.window_away", "The window was away"),
        (
            "playback.thread_away",
            "The editor was busy with something else",
        ),
        ("playback.", "Preparing a frame"),
        ("sound.", "Sound"),
        ("card.", "Work of the video card"),
        ("color.", "Taking a color table to the video card"),
        ("physics.", "Physics"),
        ("networks.", "A neural network"),
        ("tools.", "A helper program"),
        ("timeline.", "The timeline was put together"),
        ("interface.", "The window drew itself"),
        ("export.", "Export"),
        ("clients.", "A frame for a connected program"),
        ("project.", "Saving the project"),
        ("jobs.", "Background work"),
        ("cache.", "Looking for a finished result"),
    ];
    let known = WORKS.iter().find(|(start, _)| label.starts_with(start));
    known.map(|(_, words)| *words)
}

fn arrival_text(label: &str) -> &'static str {
    match label {
        "card.present.passed" => "It passed the screen",
        "card.present.accepted" => "It was accepted for the screen",
        "clients.frame" => "It went to a connected program",
        "export.finished" => "The file was ready",
        "project.saved" => "The project was saved",
        _ => "It was done",
    }
}

fn notes(journey: &Journey) -> Vec<String> {
    let mut notes = Vec::new();
    let hidden = journey.links_in_all.saturating_sub(journey.links.len());
    if hidden > 0 {
        notes.push(format!(
            "And {hidden} more steps. The report holds them all."
        ));
    }
    if !journey.clock_error.is_zero() {
        let error = journey.clock_error.as_secs_f64() * 1e3;
        notes.push(format!("Times are true to {error:.2} ms."));
    }
    // Обрезанный список — не потеря записей: о нём сказано строкой выше.
    if !journey.is_complete && hidden == 0 {
        notes.push(words::MAY_BE_MORE.to_owned());
    }
    notes
}
