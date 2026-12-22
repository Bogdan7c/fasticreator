//! Вкладка каталога: значок над подписью, выбранная стоит на светлой подложке.

use crate::config::AppConfig;
use crate::library::LibraryTab;
use crate::theme::shape::CONTROL_RADIUS;
use crate::widgets::chrome::draw_focus_ring;
use crate::widgets::control::{Availability, ControlState, ControlStyle, Selection};
use crate::widgets::icons::{IconState, draw_icon_state, for_tab};
use egui::{FontId, Pos2, Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType};

pub(super) const HEIGHT: f32 = 54.0;
/// Подложка не касается соседних вкладок.
const PLATE_INSET: Vec2 = Vec2::new(2.0, 3.0);
const ICON_SIZE: f32 = 18.0;
const ICON_CENTER: f32 = 19.0;
const LABEL_SIZE: f32 = 10.0;
const LABEL_MIN_SIZE: f32 = 8.0;
const LABEL_TOP: f32 = 33.0;

/// Рисует вкладку и отдаёт `true` при нажатии.
pub(super) fn tab_button(
    ui: &mut Ui,
    tab: LibraryTab,
    width: f32,
    selection: Selection,
    config: &AppConfig,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, HEIGHT), Sense::click());
    let painter = ui.painter_at(rect);
    let state = ControlState::of(&response, selection, Availability::enabled());
    let style = ControlStyle::tool(&config.theme);
    let plate = rect.shrink2(PLATE_INSET);
    painter.rect_filled(plate, CONTROL_RADIUS, style.fill(state));
    let ink = style.text(state);
    // Выбранная вкладка рисуется залитым значком, остальные — контурным.
    let icon_state = match selection {
        Selection::Selected => IconState::Active,
        Selection::Normal => IconState::Rest,
    };
    let square = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.top() + ICON_CENTER),
        Vec2::splat(ICON_SIZE),
    );
    draw_icon_state(&painter, square, for_tab(tab), icon_state, ink);
    let label =
        |size: f32| painter.layout_no_wrap(tab.label().to_owned(), FontId::proportional(size), ink);
    let mut text = label(LABEL_SIZE);
    // В узкой панели длинная подпись мельчает: обрезанное слово читается хуже.
    let room = plate.width();
    if text.size().x > room {
        text = label((LABEL_SIZE * room / text.size().x).max(LABEL_MIN_SIZE));
    }
    let left = rect.center().x - text.size().x / 2.0;
    painter.galley(Pos2::new(left, rect.top() + LABEL_TOP), text, ink);
    draw_focus_ring(ui, plate, CONTROL_RADIUS, state, config);
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            true,
            selection.is_selected(),
            tab.label(),
        )
    });
    response.clicked()
}
