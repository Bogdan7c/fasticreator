//! Указатель, который берёт цвет с кадра: место под ним и кружок вокруг.
use crate::config::AppConfig;
use egui::{Pos2, Rect, Stroke, Ui, Vec2};

const RING: f32 = 9.0;
const RING_WIDTH: f32 = 2.0;

/// Кадр в просмотре и видимая часть просмотра.
#[derive(Clone, Copy)]
pub(super) struct PickArea {
    pub(super) frame: Rect,
    pub(super) visible: Rect,
}

impl PickArea {
    /// Место на кадре в долях его сторон. `None` — указатель вне кадра.
    pub(super) fn place(&self, pointer: Option<Pos2>) -> Option<[f32; 2]> {
        let seen = self.frame.intersect(self.visible);
        let pointer = pointer.filter(|at| seen.contains(*at))?;
        let place = (pointer - self.frame.min) / self.frame.size();
        Some(place.into())
    }

    /// Точка экрана, где лежит место `at`.
    pub(super) fn show(&self, at: [f32; 2]) -> Pos2 {
        self.frame.lerp_inside(Vec2::from(at))
    }

    /// Кружок вокруг места, за которое взялись. Внутри он пуст: там виден сам цвет.
    pub(super) fn ring(&self, ui: &Ui, at: Pos2, config: &AppConfig) {
        let theme = &config.theme;
        let painter = ui.painter().with_clip_rect(self.visible);
        let edge = Stroke::new(RING_WIDTH, theme.overlay_bg);
        painter.circle_stroke(at, RING + RING_WIDTH, edge);
        let rim = Stroke::new(RING_WIDTH, theme.overlay_text);
        painter.circle_stroke(at, RING, rim);
    }
}
