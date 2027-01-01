//! Как выглядит строка списка: подложка, точка включения и имя.
use super::EffectList;
use crate::theme::shape::{SMALL_ICON, SMALL_RADIUS};
use crate::widgets::deed::LeadsTo as _;
use egui::{
    Align2, Color32, FontId, Id, Pos2, Rect, Response, Sense, Stroke, StrokeKind, TextWrapMode, Ui,
    WidgetInfo, WidgetText, WidgetType, vec2,
};

const ROW_HEIGHT: f32 = 26.0;
pub(super) const ROW_GAP: f32 = 3.0;
pub(super) const DOT_RADIUS: f32 = 4.0;
/// Место точки. Попадать в неё легче, чем кажется на вид.
pub(super) const DOT_WIDTH: f32 = 26.0;
pub(super) const MARK_SIZE: f32 = SMALL_ICON;
pub(super) const NAME_SIZE: f32 = 12.5;
const NOTE_SIZE: f32 = 11.0;
/// Сдвиг правок, которые лежат в папке.
pub(super) const FOLDER_INDENT: f32 = 14.0;

/// Точка слева: что она включает и включено ли оно.
pub(super) struct Switch<'a> {
    pub(super) title: &'a str,
    pub(super) enabled: bool,
    /// Имя языка, которым его переключают.
    pub(super) leads_to: &'static str,
}

impl EffectList<'_> {
    /// Подложка строки: открытая обведена цветом приложения.
    pub(super) fn background(&self, ui: &mut Ui, id: Id, is_chosen: bool) -> Response {
        let size = vec2(ui.available_width(), ROW_HEIGHT);
        let (_, place) = ui.allocate_space(size);
        let row = ui.interact(place, id, Sense::click_and_drag());
        let theme = &self.config.theme;
        let fill = if is_chosen {
            theme.surface_selected
        } else if row.hovered() {
            theme.surface_hover
        } else {
            theme.surface_raised
        };
        ui.painter().rect_filled(place, SMALL_RADIUS, fill);
        if is_chosen {
            let edge = Stroke::new(1.0, theme.accent);
            let inside = StrokeKind::Inside;
            ui.painter().rect_stroke(place, SMALL_RADIUS, edge, inside);
        }
        row
    }

    /// Точка включает и выключает строку, не открывая её. `true` — по ней щёлкнули.
    pub(super) fn switch(&self, ui: &Ui, row: &Response, switch: Switch<'_>) -> bool {
        let area = Rect::from_min_size(row.rect.min, vec2(DOT_WIDTH, ROW_HEIGHT));
        let dot = ui.interact(area, row.id.with("switch"), Sense::click());
        let theme = &self.config.theme;
        let color = |calm| if dot.hovered() { theme.accent } else { calm };
        let center = dot_center(row.rect);
        if switch.enabled {
            let color = color(theme.switch_on);
            ui.painter().circle_filled(center, DOT_RADIUS, color);
        } else {
            // Кольцо, а не бледный кружок: на открытой строке бледный не разглядеть.
            let ring = Stroke::new(1.0, color(theme.text_secondary));
            ui.painter().circle_stroke(center, DOT_RADIUS, ring);
        }
        dot.widget_info(|| {
            let label = format!("Enable {}", switch.title);
            WidgetInfo::selected(WidgetType::Checkbox, true, switch.enabled, label)
        });
        let dot = dot.leads_to(&[switch.leads_to]);
        let is_switched = dot.clicked() && self.availability.is_enabled();
        let hint = if switch.enabled {
            "Turn off"
        } else {
            "Turn on"
        };
        dot.on_hover_text(self.availability.reason().unwrap_or(hint));
        is_switched
    }

    /// Пояснение у правого края. Возвращает занятую ширину.
    pub(super) fn note(&self, ui: &Ui, place: Rect, text: &str) -> f32 {
        let edge = place.right_center() - vec2(8.0, 0.0);
        let font = FontId::proportional(NOTE_SIZE);
        let color = self.config.theme.text_secondary;
        let shown = ui
            .painter()
            .text(edge, Align2::RIGHT_CENTER, text, font, color);
        shown.width() + 8.0
    }

    pub(super) fn name(&self, ui: &Ui, place: Rect, text: &str, marks: f32, color: Color32) {
        let width = (place.width() - DOT_WIDTH - marks - 8.0).max(0.0);
        let font = FontId::proportional(NAME_SIZE);
        let truncate = Some(TextWrapMode::Truncate);
        let line = WidgetText::from(text).into_galley(ui, truncate, width, font);
        let top = place.center().y - line.size().y / 2.0;
        let start = Pos2::new(place.left() + DOT_WIDTH, top);
        ui.painter()
            .galley_with_override_text_color(start, line, color);
    }
}

pub(super) fn dot_center(row: Rect) -> Pos2 {
    row.left_center() + vec2(DOT_WIDTH / 2.0, 0.0)
}
