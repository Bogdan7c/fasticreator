//! Ползунок сведения. Тянется от того места, где его взяли, поэтому случайный щелчок
//! громкости не меняет; двойной щелчок возвращает обычное значение.
//!
//! Виджет рисует и отдаёт отклик. Что именно меняется, знает его хозяин.
use super::control::{Availability, ControlState, Selection, focus_stroke};
use super::level_meter::{MeterAxis, MeterReading, paint_beside_fader};
use crate::config::AppConfig;
use crate::theme::shape::SMALL_RADIUS;
use egui::{
    CursorIcon, EventFilter, Id, Key, Modifiers, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2,
    WidgetInfo,
};

const GROOVE: f32 = 3.0;
/// Полоски уровня внутри лежачего ползунка.
const INNER_METER: f32 = 5.0;
const LYING_KNOB: Vec2 = Vec2::new(5.0, 14.0);
const STANDING_KNOB: Vec2 = Vec2::new(20.0, 9.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaderAxis {
    Horizontal,
    Vertical,
}

impl FaderAxis {
    const fn knob(self) -> Vec2 {
        match self {
            Self::Horizontal => LYING_KNOB,
            Self::Vertical => STANDING_KNOB,
        }
    }

    /// Отрезок, по которому ходит середина бегунка: в крайних положениях он виден целиком.
    pub fn path(self, rect: Rect) -> Rect {
        match self {
            Self::Horizontal => rect.shrink2(Vec2::new(LYING_KNOB.x / 2.0, 0.0)),
            Self::Vertical => rect.shrink2(Vec2::new(0.0, STANDING_KNOB.y / 2.0)),
        }
    }

    /// Какую долю хода рука прошла от `pressed` до `pointer`.
    pub fn travel(self, rect: Rect, pressed: Pos2, pointer: Pos2) -> f32 {
        let path = self.path(rect);
        match self {
            Self::Horizontal => (pointer.x - pressed.x) / path.width().max(1.0),
            Self::Vertical => (pressed.y - pointer.y) / path.height().max(1.0),
        }
    }

    pub fn point(self, rect: Rect, share: f32) -> Pos2 {
        let path = self.path(rect);
        match self {
            Self::Horizontal => Pos2::new(path.left() + path.width() * share, path.center().y),
            Self::Vertical => Pos2::new(path.center().x, path.bottom() - path.height() * share),
        }
    }
}

pub struct FaderSpec<'a> {
    pub id: Id,
    pub rect: Rect,
    pub axis: FaderAxis,
    /// Имя для программы чтения с экрана.
    pub label: &'a str,
    /// Число, которое она прочтёт.
    pub spoken: f64,
    pub hint: &'a str,
    /// Положение бегунка от 0 до 1.
    pub share: f32,
    /// Обычное положение: там стоит засечка, и туда возвращает двойной щелчок.
    pub usual: f32,
    /// Уровень звука, который ползунок показывает внутри себя.
    pub level: Option<MeterReading>,
}

/// На сколько шагов сдвинули ползунок стрелками, пока он выбран с клавиатуры.
pub fn arrow_steps(ui: &Ui, fader: &Response) -> f64 {
    if !fader.has_focus() {
        return 0.0;
    }
    // Стрелки принадлежат ползунку, а не переходу к соседнему элементу и не кадрам монтажа.
    let arrows = EventFilter {
        horizontal_arrows: true,
        vertical_arrows: true,
        ..EventFilter::default()
    };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(fader.id, arrows));
    ui.input_mut(|input| {
        let mut pressed = |key| input.count_and_consume_key(Modifiers::NONE, key) as f64;
        pressed(Key::ArrowUp) + pressed(Key::ArrowRight)
            - pressed(Key::ArrowDown)
            - pressed(Key::ArrowLeft)
    })
}

pub fn fader(ui: &Ui, spec: &FaderSpec<'_>, config: &AppConfig) -> Response {
    let response = ui.interact(spec.rect, spec.id, Sense::click_and_drag());
    let theme = &config.theme;
    let painter = ui.painter();
    let path = spec.axis.path(spec.rect);
    let usual = spec.axis.point(spec.rect, spec.usual);
    let notch = Stroke::new(1.0, theme.text_disabled);
    match spec.axis {
        FaderAxis::Horizontal => {
            if let Some(level) = &spec.level {
                let bars =
                    Rect::from_center_size(path.center(), Vec2::new(path.width(), INNER_METER));
                paint_beside_fader(painter, bars, MeterAxis::Rightward, level, config);
            } else {
                let groove = Rect::from_center_size(path.center(), Vec2::new(path.width(), GROOVE));
                painter.rect_filled(groove, GROOVE / 2.0, theme.slider_track);
            }
            painter.vline(usual.x, usual.y - 6.0..=usual.y + 6.0, notch);
        }
        FaderAxis::Vertical => {
            let groove = Rect::from_center_size(path.center(), Vec2::new(GROOVE, path.height()));
            painter.rect_filled(groove, GROOVE / 2.0, theme.slider_track);
            painter.hline(usual.x - 8.0..=usual.x + 8.0, usual.y, notch);
        }
    }
    let state = ControlState::of(&response, Selection::Normal, Availability::enabled());
    let center = spec.axis.point(spec.rect, spec.share);
    let knob = Rect::from_center_size(center, spec.axis.knob());
    let fill = if response.dragged() {
        theme.accent
    } else {
        theme.slider_knob
    };
    painter.rect(
        knob,
        2.0,
        fill,
        Stroke::new(1.0, theme.window_bg),
        egui::StrokeKind::Outside,
    );
    if spec.axis == FaderAxis::Vertical {
        let line = Stroke::new(1.0, theme.window_bg);
        painter.hline(knob.x_range().shrink(3.0), center.y, line);
    }
    painter.rect_stroke(
        spec.rect,
        SMALL_RADIUS,
        focus_stroke(theme, state, 1.5),
        egui::StrokeKind::Inside,
    );
    response.widget_info(|| WidgetInfo::slider(true, spec.spoken, spec.label));
    let cursor = match spec.axis {
        FaderAxis::Horizontal => CursorIcon::ResizeHorizontal,
        FaderAxis::Vertical => CursorIcon::ResizeVertical,
    };
    let response = response.on_hover_and_drag_cursor(cursor);
    if response.dragged() || response.ctx.input(|input| input.pointer.any_down()) {
        response
    } else {
        response.on_hover_text(spec.hint)
    }
}
