//! Подпись о том, что сделала чужая программа: на что указала или какое место открыла. Стоит в служебной полосе внизу окна: кадра
//! и дорожек не закрывает и под руку не попадает.
use crate::{
    config::AppConfig,
    state::pointing::{Note, NoteWish, Pointed, PointingBoard},
    theme::{fonts, shape::SMALL_RADIUS},
    widgets::{
        chrome::{draw_focus_ring, icon_button, report_button_accessibility},
        control::{Availability, ControlState, ControlStyle, Selection, allocate_control},
        icons::IconKind,
    },
};
use egui::{Align2, FontId, Label, RichText, Sense, TextFormat, Ui, Vec2, text::LayoutJob};

const BUTTON_INSET: f32 = 9.0;
const GAP: f32 = 8.0;
const DOT: f32 = 3.5;

/// Рисует последнюю подпись справа налево: кнопки видны всегда, а длинные слова обрезаются. Пока человек не закончил `waits_for`,
/// Show погашен: он принял бы начатое или бросил его.
pub fn show(
    row: &mut Ui,
    board: &PointingBoard,
    waits_for: Option<&'static str>,
    config: &AppConfig,
) -> Option<NoteWish> {
    let note = board.shown()?;
    let theme = &config.theme;
    let size = config.layout.pointing.button;
    row.spacing_mut().item_spacing.x = GAP;
    let mut wish = None;
    let color = theme.text_secondary;
    let close = icon_button(
        row,
        size,
        IconKind::Close,
        color,
        Selection::Normal,
        "Close the note",
        config,
    );
    if close.clicked() {
        wish = Some(NoteWish::Close);
    }
    let ready = waits_for.map_or_else(Availability::enabled, Availability::disabled);
    if button(row, "Show", ready, config) {
        wish = Some(NoteWish::Show);
    }
    if let Some(waits_for) = waits_for {
        let size = config.layout.pointing.button_text;
        row.label(RichText::new(waits_for).size(size).color(color));
    }
    let words = words(note, board.waiting(), config);
    let whole = words.text.clone();
    let shown = row.add(Label::new(words).truncate().sense(Sense::hover()));
    shown.on_hover_text(whole);
    let (dot, _) = row.allocate_exact_size(Vec2::splat(2.0 * DOT), Sense::hover());
    row.painter().circle_filled(dot.center(), DOT, theme.accent);
    wish
}

/// «Helper points at talk.mp4 (mask): the light drops here · 1 more».
fn words(note: &Note, waiting: usize, config: &AppConfig) -> LayoutJob {
    let theme = &config.theme;
    let size = config.layout.pointing.button_text;
    let quiet = TextFormat::simple(FontId::proportional(size), theme.text_secondary);
    let plain = TextFormat::simple(FontId::proportional(size), theme.text_primary);
    // Место не на экране: на него не указать, его советуют открыть.
    let is_elsewhere = note.what == Pointed::Place || note.what.table().is_some();
    let deed = if is_elsewhere {
        " suggests looking at "
    } else {
        " points at "
    };
    let mut line = LayoutJob::default();
    line.append(
        &note.name,
        0.0,
        fonts::strong_format(size, theme.text_primary),
    );
    line.append(deed, 0.0, quiet.clone());
    line.append(&note.title, 0.0, plain.clone());
    if let Some(why) = &note.why {
        line.append(": ", 0.0, quiet.clone());
        line.append(why, 0.0, plain);
    }
    if waiting > 0 {
        line.append(&format!(" · {waiting} more"), 0.0, quiet);
    }
    line
}

/// Кнопка по росту полосы: обычная в неё не помещается.
fn button(ui: &mut Ui, label: &str, ready: Availability, config: &AppConfig) -> bool {
    let layout = &config.layout.pointing;
    let theme = &config.theme;
    let font = FontId::proportional(layout.button_text);
    let painter = ui.painter();
    let measured = painter.layout_no_wrap(label.to_owned(), font.clone(), theme.on_accent);
    let size = Vec2::new(measured.size().x + 2.0 * BUTTON_INSET, layout.button);
    let response = allocate_control(ui, size.ceil(), Sense::click(), ready);
    let state = ControlState::of(&response, Selection::Normal, ready);
    let style = ControlStyle::accent(theme);
    let rect = response.rect;
    ui.painter()
        .rect_filled(rect, SMALL_RADIUS, style.fill(state));
    let ink = style.text(state);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, label, font, ink);
    draw_focus_ring(ui, rect, SMALL_RADIUS, state, config);
    report_button_accessibility(&response, ready, label);
    response.clicked()
}
