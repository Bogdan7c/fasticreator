//! Перевод времени и высоты в точки экрана и обратно. Время то же, что у линейки таймлайна.
use super::LaneContext;
use crate::{
    model::{
        keyframe::{Graph, Tip, Whisker},
        time::Time,
    },
    state::key_desk::CurveKind,
};
use egui::{Pos2, Rect};

/// Точек на один отрезок между ключами.
pub(super) const STEPS: u32 = 40;

/// Что у точки графика отложено вверх.
pub(super) const fn height_of(tip: Tip, kind: CurveKind) -> f64 {
    match kind {
        CurveKind::Value => tip.level,
        CurveKind::Speed => tip.speed,
    }
}

/// Шкала, на которой видна вся кривая вместе с усами.
pub(super) fn scale_of(graph: &Graph, kind: CurveKind) -> (f64, f64) {
    let segments = 0..graph.keys().len().saturating_sub(1);
    let line = segments.flat_map(|index| {
        (0..=STEPS).filter_map(move |step| {
            let tip = graph.point(index, f64::from(step) / f64::from(STEPS))?;
            Some(height_of(tip, kind))
        })
    });
    let tips = (0..graph.keys().len()).flat_map(|index| {
        let tips = Whisker::BOTH.into_iter();
        tips.filter_map(move |side| graph.tip(index, side))
            .map(|tip| height_of(tip, kind))
    });
    let own = graph.keys().iter().map(|key| match kind {
        CurveKind::Value => key.level,
        // Ноль виден всегда: по нему понятно, где значение стоит.
        CurveKind::Speed => 0.0,
    });
    let all = line
        .chain(tips)
        .chain(own)
        .filter(|height| height.is_finite());
    let (low, high) = all.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), height| {
        (low.min(height), high.max(height))
    });
    if low > high {
        return (0.0, 1.0);
    }
    if high - low < 1e-6 {
        // Ровная линия идёт посередине.
        let spare = (low.abs() * 0.1).max(1.0);
        return (low - spare, high + spare);
    }
    (low, high)
}

pub(super) struct Plot<'a> {
    pub(super) area: Rect,
    /// Нижнее и верхнее значения шкалы.
    pub(super) scale: (f64, f64),
    pub(super) context: &'a LaneContext<'a>,
}

impl Plot<'_> {
    /// Место без полей: на нём помещается вся шкала.
    fn inner(&self) -> Rect {
        let margin = self.context.config.layout.curves.margin;
        let margin = margin.min(self.area.height() / 4.0);
        self.area.shrink2(egui::Vec2::new(0.0, margin))
    }

    pub(super) fn x(&self, seconds: f64) -> f32 {
        let local = Time::try_from_secs_f64(seconds).unwrap_or(Time::ZERO);
        self.context.x_of(local)
    }

    pub(super) fn y(&self, height: f64) -> f32 {
        let (low, high) = self.scale;
        let inner = self.inner();
        let share = (height - low) / (high - low);
        inner.bottom() - inner.height() * share as f32
    }

    pub(super) fn at(&self, tip: Tip, kind: CurveKind) -> Pos2 {
        Pos2::new(self.x(tip.seconds), self.y(height_of(tip, kind)))
    }

    pub(super) fn height_at(&self, y: f32) -> f64 {
        let (low, high) = self.scale;
        let inner = self.inner();
        low + f64::from((inner.bottom() - y) / inner.height()) * (high - low)
    }

    /// Секунды от начала клипа.
    pub(super) fn seconds_at(&self, x: f32) -> f64 {
        let context = self.context;
        let at = context.frame.time_at_screen_x(context.view, x);
        at.as_secs_f64() - context.clip.start().as_secs_f64()
    }

    /// Ровные отметки шкалы: 1, 2 или 5 с нулями, не чаще, чем через `gap` точек.
    pub(super) fn ticks(&self, gap: f32) -> Vec<f64> {
        let (low, high) = self.scale;
        let rough = (high - low) * f64::from(gap / self.inner().height().max(1.0));
        if !(rough.is_finite() && rough > 0.0) {
            return Vec::new();
        }
        let power = 10_f64.powf(rough.log10().floor());
        let steps = [1.0, 2.0, 5.0, 10.0].map(|step| step * power);
        let step = steps.into_iter().find(|step| *step >= rough);
        let step = step.unwrap_or(10.0 * power);
        let first = (low / step).ceil() as i64;
        let last = (high / step).floor() as i64;
        (first..=last).map(|index| index as f64 * step).collect()
    }
}
