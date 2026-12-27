//! Путь над дорожками: в каком составном клипе мы находимся и как выйти.

use super::TimelineAction;
use crate::config::AppConfig;
use crate::model::project::{Project, SequenceId};
use crate::state::sequence::SequenceTrail;
use crate::theme::shape::CONTROL_RADIUS;
use crate::timeline::layout::TimelineFrame;
use crate::timeline::view::TimelineView;
use crate::widgets::chrome::draw_focus_ring;
use crate::widgets::control::{
    Availability, ControlState, ControlStyle, Selection, allocate_control,
};
use egui::{Align2, FontId, Rangef, Rect, Sense, Stroke, Ui, Vec2, WidgetInfo, WidgetType};

const HEIGHT: f32 = 28.0;
const CRUMB_PADDING: f32 = 7.0;
const CRUMB_HEIGHT: f32 = 20.0;
const CHEVRON: f32 = 12.0;
/// Длиннее имя в пути обрезается: путь обязан помещаться целиком.
const CRUMB_MAX_WIDTH: f32 = 180.0;
const FONT_SIZE: f32 = 12.0;

/// В главном монтаже пути нет, и места он не занимает.
pub(super) fn height(trail: &SequenceTrail) -> f32 {
    if trail.crumbs().is_empty() {
        0.0
    } else {
        HEIGHT
    }
}

pub(super) fn show(
    ui: &mut Ui,
    area: Rect,
    trail: &SequenceTrail,
    document: &Project,
    config: &AppConfig,
) -> Option<TimelineAction> {
    if area.height() <= 0.0 {
        return None;
    }
    ui.painter()
        .rect_filled(area, 0.0, config.theme.timeline_bg);
    let crumbs = trail.crumbs();
    let names = crumbs.iter().map(|crumb| {
        let name = document.compound(crumb.compound).map(|found| found.name());
        (SequenceId::Compound(crumb.compound), name.unwrap_or("?"))
    });
    let names: Vec<_> = std::iter::once((SequenceId::Root, "Project"))
        .chain(names)
        .collect();
    let mut wanted = None;
    let row = egui::UiBuilder::new()
        .max_rect(area.shrink2(Vec2::new(8.0, 0.0)))
        .layout(egui::Layout::left_to_right(egui::Align::Center));
    ui.scope_builder(row, |row| {
        row.spacing_mut().item_spacing.x = 2.0;
        for (index, (sequence, name)) in names.iter().enumerate() {
            if index > 0 {
                let (rect, _) = row.allocate_exact_size(Vec2::splat(CHEVRON), Sense::hover());
                row.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "›",
                    FontId::proportional(FONT_SIZE),
                    config.theme.text_secondary,
                );
            }
            let here = index + 1 == names.len();
            if crumb(row, name, Selection::of(here), config) && !here {
                wanted = Some(TimelineAction::OpenSequence(*sequence));
            }
        }
    });
    wanted
}

/// Один шаг пути; отвечает, нажали ли его.
fn crumb(ui: &mut Ui, name: &str, selection: Selection, config: &AppConfig) -> bool {
    let mut job = egui::text::LayoutJob::simple_singleline(
        name.to_owned(),
        FontId::proportional(FONT_SIZE),
        config.theme.text_primary,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(CRUMB_MAX_WIDTH);
    let text = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let size = Vec2::new(text.size().x + CRUMB_PADDING * 2.0, CRUMB_HEIGHT);
    let response = allocate_control(ui, size, Sense::click(), Availability::enabled());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Button, true, selection.is_selected(), name)
    });
    let state = ControlState::of(&response, selection, Availability::enabled());
    let style = ControlStyle::ghost(&config.theme);
    // Последний шаг — это место, где мы стоим: он не кнопка, а заголовок.
    let color = if selection.is_selected() {
        config.theme.text_primary
    } else {
        ui.painter()
            .rect_filled(response.rect, CONTROL_RADIUS, style.fill(state));
        style.text(state)
    };
    let corner = response.rect.center() - text.size() / 2.0;
    ui.painter()
        .galley_with_override_text_color(corner, text, color);
    draw_focus_ring(ui, response.rect, CONTROL_RADIUS, state, config);
    response.clicked()
}

/// Внутри составного клипа видно, где его обрезали снаружи: остальное погашено.
pub(super) fn paint_window(
    ui: &Ui,
    frame: TimelineFrame,
    view: TimelineView,
    trail: &SequenceTrail,
    document: &Project,
    config: &AppConfig,
) {
    let Some(window) = trail.window(document) else {
        return;
    };
    let [left, right] = [window.start(), window.end()].map(|at| frame.screen_x(view, at));
    let area = frame.clips();
    let painter = ui.painter().with_clip_rect(area);
    let shade = config.theme.clip_veil;
    for hidden in [
        Rangef::new(area.left(), left),
        Rangef::new(right, area.right()),
    ] {
        if hidden.span() > 0.0 {
            painter.rect_filled(Rect::from_x_y_ranges(hidden, area.y_range()), 0.0, shade);
        }
    }
    let edge = Stroke::new(1.0, config.theme.accent);
    for x in [left, right] {
        painter.vline(x, area.y_range(), edge);
    }
}
