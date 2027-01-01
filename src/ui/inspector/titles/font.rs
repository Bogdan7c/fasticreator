//! Шрифт титра: список с поиском, где каждое название набрано своим шрифтом, и начертание.
//!
//! Пока мышь стоит на строке, просмотр показывает титр этим шрифтом.
use super::{
    super::rows::{RIGHT_MARGIN, TALL_ROW_HEIGHT, combo_row, label_column},
    FontTarget, TitleRequest,
    rows::TitleRows,
};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    model::text::{FontChange, TextEdit, TextFont},
    theme::shape::{CONTROL_RADIUS, SMALL_RADIUS},
    widgets::{
        chrome::search_box,
        letter_art,
        menu::{menu_marked_row, menu_row, menu_separator},
    },
};
use egui::{
    Align, Align2, FontId, Key, Layout, Popup, PopupCloseBehavior, Rect, RectAlign, Response,
    ScrollArea, Sense, Stroke, StrokeKind, Tooltip, Ui, Vec2, WidgetInfo, WidgetType,
};
use lettering::{FontFamily, FontOrigin, Fonts};

const LIST_WIDTH: f32 = 280.0;
const LIST_HEIGHT: f32 = 330.0;
const ROW_HEIGHT: f32 = 28.0;
const TEXT_INSET: f32 = 8.0;
/// Высота букв названия в списке.
const NAME_SIZE: f32 = 15.0;
/// Место у правого края под пометку «Imported» и галочку.
const TAG_WIDTH: f32 = 58.0;

impl TitleRows<'_, '_> {
    /// Шрифт выделенных букв, а без выделения — титров целиком. `None` — у титров он разный.
    fn shown_font(&self) -> Option<TextFont> {
        if let Some(part) = &self.part {
            let title = self.selection.single_clip()?.text_presentation()?;
            let style = title.parts().style_at(part.start);
            return Some(style.font(&title.style().format.font));
        }
        let shown = self
            .selection
            .title_style(|style| style.format.font.clone());
        shown.single().cloned()
    }

    fn font_edit(&self, change: FontChange) -> TextEdit {
        match &self.part {
            Some(range) => TextEdit::PartFont {
                range: range.clone(),
                change,
            },
            None => TextEdit::Font(change),
        }
    }

    pub(super) fn font(&mut self, ui: &mut Ui) {
        let shown = self.shown_font();
        let family = shown.as_ref().map(|font| font.family.as_str());
        let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
        let button = ui
            .allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
                label_column(row, "Font", self.config);
                if !self.availability.is_enabled() {
                    row.disable();
                }
                let width = (row.available_width() - RIGHT_MARGIN).max(0.0);
                font_button(row, family.unwrap_or("Mixed"), width, self.config)
                    .leads_to(self.led_font())
            })
            .inner;
        if let Some(family) = family.filter(|family| !Fonts::shared().has_family(family)) {
            ui.colored_label(
                self.config.theme.accent,
                format!("“{family}” is not on this computer, so another font is shown."),
            );
        }
        let popup = Popup::from_toggle_button_response(&button)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .width(LIST_WIDTH);
        popup.show(|list| {
            deed::leading(list, self.led_font(), |list| {
                self.font_list(list, family, button.clicked())
            })
        });
    }

    fn font_list(&mut self, ui: &mut Ui, current: Option<&str>, just_opened: bool) {
        ui.set_width(LIST_WIDTH);
        let query_id = ui.id().with("font-search");
        let mut query = if just_opened {
            String::new()
        } else {
            ui.data(|kept| kept.get_temp::<String>(query_id))
                .unwrap_or_default()
        };
        let field = search_box(ui, &mut query, "Search fonts", "Clear search", self.config);
        if just_opened {
            field.request_focus();
        }
        let searched = field.changed();
        ui.data_mut(|kept| kept.insert_temp(query_id, query.clone()));
        ui.add_space(4.0);
        let families = Fonts::shared().families();
        let wanted = query.trim().to_lowercase();
        let found: Vec<&FontFamily> = families
            .iter()
            .filter(|family| family.name.to_lowercase().contains(&wanted))
            .collect();
        let mut chosen = None;
        if found.is_empty() {
            ui.colored_label(self.config.theme.text_secondary, "No such font.");
        }
        let mut area = ScrollArea::vertical()
            .id_salt("font-list")
            .max_height(LIST_HEIGHT)
            .auto_shrink([false, true]);
        if just_opened && let Some(at) = found.iter().position(|family| is(family, current)) {
            // Список открывается на действующем шрифте.
            area = area.vertical_scroll_offset((at as f32 - 4.0).max(0.0) * ROW_HEIGHT);
        }
        if searched {
            // Найденное видно с начала, куда бы ни докрутили прежний список.
            area = area.vertical_scroll_offset(0.0);
        }
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            area.show_rows(ui, ROW_HEIGHT, found.len(), |rows, visible| {
                for family in &found[visible] {
                    let row = font_row(rows, family, is(family, current), self.config);
                    if row.clicked() {
                        chosen = Some(family.name.clone());
                    }
                    if row.hovered() && !is(family, current) {
                        self.try_on(FontChange::Family(family.name.clone()));
                    }
                }
            });
        });
        // Enter в поиске берёт первое найденное.
        if field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
            chosen = found.first().map(|family| family.name.clone());
        }
        menu_separator(ui, self.config);
        if menu_row(ui, "Import font file…", self.config)
            .leads_to(&["shelf.import"])
            .clicked()
        {
            self.edits.title = Some(TitleRequest::ImportFont(FontTarget {
                clips: self.selection.clip_ids(),
                part: self.part.clone(),
            }));
            ui.close();
        }
        if let Some(family) = chosen {
            self.apply(self.font_edit(FontChange::Family(family)));
            ui.close();
        }
    }

    /// Показывает начертание в просмотре, пока на нём мышь.
    fn try_on(&mut self, change: FontChange) {
        let edit = self.font_edit(change);
        self.edits.preview = Some(self.selection.title_preview(|_| edit.clone()));
    }

    /// Насыщенность и наклон одним списком, как в привычных программах.
    pub(super) fn face(&mut self, ui: &mut Ui) {
        let shown = self.shown_font();
        let label = shown.as_ref().map_or("Mixed".to_owned(), |font| {
            face_label(font.weight, font.italic)
        });
        let (config, availability) = (self.config, self.availability);
        deed::leading(ui, self.led_font(), |ui| {
            combo_row(ui, config, "Style", &label, availability, |menu| {
                let family = shown
                    .as_ref()
                    .and_then(|font| Fonts::shared().family(&font.family));
                let weights = family
                    .as_ref()
                    .map(|family| family.weights.clone())
                    .filter(|weights| !weights.is_empty())
                    .unwrap_or_else(|| match &shown {
                        Some(font) => vec![font.weight],
                        // Шрифты у титров разные: каждый возьмёт ближайшее из своих начертаний.
                        None => COMMON_WEIGHTS.to_vec(),
                    });
                for italic in [false, true] {
                    if italic {
                        menu_separator(menu, config);
                    }
                    for weight in weights.iter().copied() {
                        let marked = shown
                            .as_ref()
                            .is_some_and(|font| (weight, italic) == (font.weight, font.italic));
                        let name = face_label(weight, italic);
                        if menu_marked_row(menu, &name, marked, config).clicked() && !marked {
                            // Обе половины начертания уходят одной правкой истории.
                            let changes = [FontChange::Weight(weight), FontChange::Italic(italic)];
                            let edits = changes.map(|change| self.font_edit(change));
                            self.apply_all(&edits);
                        }
                    }
                }
            })
        });
    }
}

fn is(family: &FontFamily, current: Option<&str>) -> bool {
    current.is_some_and(|current| current.eq_ignore_ascii_case(&family.name))
}

/// Начертания, которые есть почти в каждом шрифте.
const COMMON_WEIGHTS: [u16; 2] = [400, 700];

/// Привычные имена насыщенностей; промежуточные называются числом.
fn face_label(weight: u16, italic: bool) -> String {
    let name = match weight {
        100 => "Thin",
        200 => "Extra Light",
        300 => "Light",
        400 => "Regular",
        500 => "Medium",
        600 => "Semi Bold",
        700 => "Bold",
        800 => "Extra Bold",
        900 => "Black",
        other => return format!("{other}{}", if italic { " Italic" } else { "" }),
    };
    match (weight, italic) {
        (400, true) => "Italic".to_owned(),
        (_, true) => format!("{name} Italic"),
        (_, false) => name.to_owned(),
    }
}

fn font_button(ui: &mut Ui, family: &str, width: f32, config: &AppConfig) -> Response {
    let theme = &config.theme;
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, TALL_ROW_HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, ui.is_enabled(), "Font"));
    let (fill, edge) = if response.hovered() || response.has_focus() {
        (theme.surface_hover, theme.border_control)
    } else {
        (theme.field_bg, theme.field_border)
    };
    ui.painter().rect(
        rect,
        CONTROL_RADIUS,
        fill,
        Stroke::new(1.0, edge),
        StrokeKind::Inside,
    );
    let place = rect.shrink2(Vec2::new(TEXT_INSET, 1.0));
    let painter = ui.painter_at(place);
    letter_art::font_name(&painter, place, family, NAME_SIZE - 1.0, theme.text_primary);
    response.on_hover_text(family)
}

fn font_row(ui: &mut Ui, family: &FontFamily, current: bool, config: &AppConfig) -> Response {
    let theme = &config.theme;
    let size = Vec2::new(ui.available_width(), ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, true, current, &family.name)
    });
    if current {
        ui.painter()
            .rect_filled(rect, SMALL_RADIUS, theme.surface_selected);
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, SMALL_RADIUS, theme.surface_hover);
    }
    let mut place = rect.shrink2(Vec2::new(TEXT_INSET, 0.0));
    if family.origin == FontOrigin::Imported {
        ui.painter().text(
            place.right_center(),
            Align2::RIGHT_CENTER,
            "Imported",
            FontId::proportional(10.0),
            theme.text_secondary,
        );
        place = Rect::from_min_max(place.min, place.max - Vec2::new(TAG_WIDTH, 0.0));
    }
    let painter = ui.painter_at(place);
    letter_art::font_name(&painter, place, &family.name, NAME_SIZE, theme.text_primary);
    // Значки вместо букв бывают и в названии: имя обычными буквами есть в подсказке. Она стоит
    // сбоку, чтобы не закрывать соседние шрифты.
    let mut hint = Tooltip::for_enabled(&response);
    hint.popup = hint.popup.align(RectAlign::LEFT);
    hint.show(|hint| hint.label(&family.name));
    response
}

#[cfg(test)]
mod tests {
    use super::face_label;

    #[test]
    fn faces_have_familiar_names() {
        assert_eq!(face_label(400, false), "Regular");
        assert_eq!(face_label(400, true), "Italic");
        assert_eq!(face_label(700, true), "Bold Italic");
        assert_eq!(face_label(650, true), "650 Italic");
    }
}
