//! Плитки стилей: наведение примеряет стиль в просмотре, щелчок надевает его.
//!
//! Размер и выравнивание остаются свои, а всё, что поменял стиль, открыто для правки ниже.
use super::{
    super::rows::{HeaderButton, section_header_with},
    TitleRequest,
    rows::TitleRows,
};
use crate::ui::name_field;
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    model::text::{TextEdit, TextTemplate},
    theme::shape::CONTROL_RADIUS,
    title_styles::{StylePlace, TitleStyles},
    widgets::{control::Availability, icons::IconKind, letter_art, menu::menu_row},
};
use egui::{
    Align2, FontId, Popup, PopupCloseBehavior, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    Vec2, WidgetInfo, WidgetType,
};

const COLUMNS: usize = 3;
/// Остальные стили открывает ссылка: иначе настройки ниже ушли бы за край панели.
const SHOWN_AT_FIRST: usize = COLUMNS * 2;
const GAP: f32 = 6.0;
const ART_HEIGHT: f32 = 44.0;
const LABEL_HEIGHT: f32 = 16.0;
const SAMPLE: &str = "My title";

pub(super) fn show(ui: &mut Ui, rows: &mut TitleRows<'_, '_>, styles: &TitleStyles) {
    let button = rows.selection.single_clip().map(|_| HeaderButton {
        icon: IconKind::Plus,
        label: "Save this look as a style",
    });
    let save = deed::leading(ui, &["shelf.put"], |ui| {
        section_header_with(ui, rows.config, "Styles", button, rows.availability)
    });
    if let Some(button) = save {
        name_popup(&button.leads_to(&["shelf.put"]), rows);
    }
    let width = (ui.available_width() - GAP * (COLUMNS as f32 - 1.0)) / COLUMNS as f32;
    let tiles: Vec<_> = styles.all().collect();
    let id = egui::Id::new("all-title-styles");
    let mut all = ui.data(|kept| kept.get_temp(id)).unwrap_or(false);
    let shown = if all { tiles.len() } else { SHOWN_AT_FIRST };
    for line in tiles[..shown.min(tiles.len())].chunks(COLUMNS) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for (place, template) in line {
                ui.push_id(place, |ui| {
                    let response = deed::leading(ui, rows.led(&["title.dress"]), |ui| {
                        tile(ui, template, width, rows.availability, rows.config)
                    });
                    follow(&response, rows, template, *place);
                });
            }
        });
    }
    let label = if all { "Fewer styles" } else { "All styles" };
    if tiles.len() > SHOWN_AT_FIRST && ui.link(label).clicked() {
        all = !all;
        ui.data_mut(|kept| kept.insert_temp(id, all));
    }
}

fn follow(
    response: &Response,
    rows: &mut TitleRows<'_, '_>,
    template: &TextTemplate,
    place: StylePlace,
) {
    let dress = TextEdit::Dress(Box::new(template.clone()));
    if response.clicked() {
        rows.apply(dress);
    } else if response.hovered() && rows.availability.is_enabled() {
        rows.edits.preview = Some(rows.selection.title_preview(|_| dress.clone()));
    }
    if matches!(place, StylePlace::Saved(_)) {
        response.context_menu(|menu| {
            if deed::leading(menu, &["shelf.remove"], |menu| {
                menu_row(menu, "Delete style", rows.config)
            })
            .clicked()
            {
                rows.edits.title = Some(TitleRequest::ForgetStyle(template.name.clone()));
                menu.close();
            }
        });
    }
}

fn tile(
    ui: &mut Ui,
    template: &TextTemplate,
    width: f32,
    availability: Availability,
    config: &AppConfig,
) -> Response {
    let theme = &config.theme;
    let size = Vec2::new(width, ART_HEIGHT + LABEL_HEIGHT);
    let response = ui
        .add_enabled_ui(availability.is_enabled(), |ui| {
            ui.allocate_exact_size(size, Sense::click()).1
        })
        .inner;
    let enabled = availability.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, &template.name));
    let art = Rect::from_min_size(response.rect.min, Vec2::new(width, ART_HEIGHT));
    let painter = ui.painter_at(response.rect);
    painter.rect_filled(art, CONTROL_RADIUS, theme.sample.title);
    letter_art::style_sample(&painter, art, &template.style, SAMPLE);
    let edge = if response.hovered() || response.has_focus() {
        theme.focus_ring
    } else {
        theme.field_border
    };
    painter.rect_stroke(
        art,
        CONTROL_RADIUS,
        Stroke::new(1.0, edge),
        StrokeKind::Inside,
    );
    painter.text(
        Pos2::new(art.center().x, art.bottom() + LABEL_HEIGHT / 2.0),
        Align2::CENTER_CENTER,
        &template.name,
        FontId::proportional(10.0),
        theme.text_secondary,
    );
    match availability.reason() {
        Some(reason) => response.on_disabled_hover_text(reason),
        None if template.motions.is_empty() => response,
        None => response.on_hover_text("With animation"),
    }
}

/// Спрашивает имя нового стиля.
fn name_popup(button: &Response, rows: &mut TitleRows<'_, '_>) {
    Popup::from_toggle_button_response(button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            let name = deed::leading(ui, &["shelf.put"], |ui| {
                name_field::show(ui, button, "Style name", rows.config)
            });
            if button.clicked() {
                name.field.request_focus();
            }
            if let Some(name) = name.entered {
                if let Some(clip) = rows.selection.single_clip() {
                    rows.edits.title = Some(TitleRequest::SaveStyle {
                        clip: clip.id(),
                        name,
                        at: rows.selection.playhead(),
                    });
                }
                ui.close();
            }
        });
}
