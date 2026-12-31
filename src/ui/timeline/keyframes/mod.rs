//! Панель ключей под тулбаром таймлайна: ряды или график выбранного клипа.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `header` | Название, переключатели, плавность выбранных ключей, стрелки |
//! | `lanes` | Ряд ключей одной ручки |
//! | `curves` | График: кривые, усы, рамка выделения |
//! | `plot` | Перевод времени и высоты в точки экрана и обратно |
//! | `strokes` | Рисование графика |
//! | `hand` | Выбор и перенос ключей, общие для рядов и графика |
//! | `ends` | Защищённые края клипа |
//! | `marks` | Отметки ключей на самом клипе |
//!
//! Ключи читаются из документа, а любая правка возвращается как `EditorCommand`: окно документ не
//! меняет.
mod curves;
mod ends;
mod hand;
mod header;
mod lanes;
mod marks;
mod plot;
mod strokes;

use crate::widgets::clicks::Clicks as _;
pub(super) use header::paint_disclosure;
pub(super) use marks::paint_marks;

use crate::{
    config::AppConfig,
    model::{
        project::{Clip, EndLengths, Project},
        settings::{FrameRate, FrameSize},
        time::Time,
    },
    state::{UiState, key_desk::KeyView, last_choice::LastChoice},
    timeline::{layout::TimelineFrame, view::TimelineView},
    ui::timeline::TimelineAction,
};
use egui::{
    Align, Align2, CursorIcon, FontId, Layout, Pos2, Rect, ScrollArea, Sense, Stroke, Ui,
    UiBuilder, Vec2,
};

const HEADER_HEIGHT: f32 = 26.0;
/// Высота одной дорожки ключей.
const LANE_HEIGHT: f32 = 22.0;
/// Место отводится сразу под столько дорожек: иначе дорожки клипов прыгали бы вверх и вниз
/// при каждом выборе клипа. Остальные прокручиваются.
const RESERVED_LANES: f32 = 5.0;
/// Половина диагонали ромба, за которую его можно взять: визуально ключ маленький, попадание — удобнее.
const KEY_HALF_SIZE: f32 = 6.0;
/// Полоска у нижнего края графика, за которую тянут его высоту.
const GRIP: f32 = 5.0;

/// Сколько места занимает раскрытая панель.
pub(super) fn area_height(state: &UiState, config: &AppConfig) -> f32 {
    let desk = &state.timeline.keys;
    if !desk.is_open() {
        return 0.0;
    }
    let layout = &config.layout.curves;
    HEADER_HEIGHT
        + match desk.view {
            KeyView::Keys => LANE_HEIGHT * RESERVED_LANES,
            KeyView::Curves => desk
                .curves_height
                .unwrap_or(layout.height)
                .max(layout.least_height),
        }
}

/// Всё, что рядам и графику нужно знать о клипе. Прав менять документ здесь нет.
struct LaneContext<'a> {
    frame: TimelineFrame,
    view: TimelineView,
    clip: &'a Clip,
    /// Ключи на закрытой дорожке можно выбрать, но не двигать.
    locked: bool,
    rate: FrameRate,
    frame_size: FrameSize,
    /// Появление и уход, которые сохранят скорость, когда клип изменит длину.
    ends: Option<EndLengths>,
    config: &'a AppConfig,
}

impl LaneContext<'_> {
    /// Где на экране момент `local` от начала клипа.
    fn x_of(&self, local: Time) -> f32 {
        let at = self.clip.start().ticks().saturating_add(local.ticks());
        self.frame.screen_x(self.view, Time::from_ticks(at))
    }
}

pub(super) fn show(
    ui: &mut Ui,
    area: Rect,
    (frame, view): (TimelineFrame, TimelineView),
    state: &mut UiState,
    config: &AppConfig,
    document: &Project,
) -> Vec<TimelineAction> {
    let mut actions = Vec::new();
    if area.height() <= 0.0 {
        return actions;
    }
    let height = area.height().min(HEADER_HEIGHT);
    let header = Rect::from_min_size(area.min, Vec2::new(area.width(), height));
    ui.painter().rect_filled(header, 0.0, config.theme.panel_bg);
    ui.painter().line_segment(
        [header.left_bottom(), header.right_bottom()],
        Stroke::new(1.0, config.theme.border_control),
    );
    header::title(ui, header, state, config);
    let note = |ui: &Ui, at: Pos2, text: &str| {
        let color = config.theme.text_secondary;
        let font = FontId::proportional(11.0);
        ui.painter()
            .text(at, Align2::LEFT_CENTER, text, font, color);
    };
    let below = Pos2::new(frame.clips().min.x, header.max.y + 14.0);
    let Some(clip) = document.sole_subject(state.selection().clips()) else {
        note(ui, below, "Select one clip to see its keyframes.");
        return actions;
    };
    let mut tracks = document.tracks().iter();
    let context = LaneContext {
        frame,
        view,
        clip,
        locked: tracks.any(|track| track.locked() && track.clip(clip.id()).is_some()),
        rate: document.settings().frame_rate(),
        frame_size: document.settings().frame_size(),
        ends: document.kept_ends(clip),
        config,
    };
    header::draw_navigation(ui, header, clip, state, config, &mut actions);
    if !state.timeline.keys.is_open() || area.height() <= HEADER_HEIGHT {
        return actions;
    }
    let parameters = clip.animated_parameters();
    if parameters.is_empty() {
        note(
            ui,
            below,
            "Click a diamond next to a property in the inspector to animate it.",
        );
        return actions;
    }
    header::tools(ui, header, state, &mut actions, &context);
    let body = Rect::from_min_max(Pos2::new(area.min.x, header.max.y), area.max);
    ui.painter().rect_filled(body, 0.0, config.theme.lane_bg);
    if state.timeline.keys.view == KeyView::Curves {
        curves::show(ui, body, &parameters, state, &mut actions, &context);
        grip(ui, body, state, config);
        return actions;
    }
    let time = body.intersect(Rect::from_x_y_ranges(frame.clips_x(), body.y_range()));
    ends::shade(ui, time, &context);
    state.see(LastChoice::Keys);
    let mut list = place_in(ui, body);
    list.spacing_mut().item_spacing = Vec2::ZERO;
    ScrollArea::vertical()
        .id_salt(("keyframe-lanes", clip.id().value()))
        .auto_shrink([false, false])
        .show(&mut list, |ui| {
            for parameter in parameters {
                let size = Vec2::new(ui.available_width(), LANE_HEIGHT);
                let (lane, _) = ui.allocate_exact_size(size, Sense::hover());
                if ui.is_rect_visible(lane) {
                    lanes::show_lane(ui, lane, parameter, state, &mut actions, &context);
                }
            }
        });
    ends::show(ui, time, &mut actions, &context);
    actions
}

/// Место внутри панели. Её части посчитаны заранее, поэтому родитель о содержимом не узнаёт: иначе
/// панель таймлайна подрастала бы под него с каждым кадром.
fn place_in(ui: &mut Ui, place: Rect) -> Ui {
    let builder = UiBuilder::new().max_rect(place);
    let mut inside = ui.new_child(builder.layout(Layout::top_down(Align::Min)));
    inside.shrink_clip_rect(place);
    inside
}

/// Нижний край графика: за него тянут высоту, двойной щелчок возвращает обычную.
fn grip(ui: &Ui, body: Rect, state: &mut UiState, config: &AppConfig) {
    let place = body.with_min_y(body.bottom() - GRIP);
    let id = ui.make_persistent_id("curves-height");
    let response = ui
        .interact(place, id, Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeVertical);
    let color = if response.hovered() || response.dragged() {
        config.theme.accent
    } else {
        config.theme.border_control
    };
    let line = Stroke::new(1.0, color);
    ui.painter()
        .hline(body.x_range(), body.bottom() - 1.0, line);
    let desk = &mut state.timeline.keys;
    if response.was_double_clicked() {
        desk.curves_height = None;
    } else if response.dragged()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let least = config.layout.curves.least_height;
        desk.curves_height = Some((pointer.y - body.top()).max(least));
    }
}
