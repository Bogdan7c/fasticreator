//! Отметки ключей на самом клипе.
use crate::{
    model::{
        keyframe::{KeyframeParameter, TrackRef},
        project::Clip,
        time::Time,
    },
    theme::AppTheme,
};
use egui::{Pos2, Rect, Shape, Stroke, Vec2};

/// Отметки ключей на самом клипе: видно, что он анимирован и где. Щелчки проходят сквозь них.
/// Ключи `shown_elsewhere` пропускаются: их уже видно в другом месте клипа.
pub fn paint_marks(
    painter: &egui::Painter,
    rect: Rect,
    clip: &Clip,
    shown_elsewhere: Option<KeyframeParameter>,
    theme: &AppTheme,
) {
    const HALF: f32 = 4.0;
    // Обводка отделяет отметку от кадров любой пестроты.
    let outline = Stroke::new(1.5, theme.lane_bg);
    let duration = clip.duration().ticks() as f32;
    if duration <= 0.0 {
        return;
    }
    let visible = painter.clip_rect().expand(HALF);
    let mut moments: Vec<Time> = clip
        .animated_parameters()
        .into_iter()
        .filter(|parameter| Some(*parameter) != shown_elsewhere)
        .filter_map(|parameter| clip.keyframe_track(parameter))
        .flat_map(TrackRef::keys)
        .map(|key| key.at)
        .collect();
    moments.sort_unstable();
    moments.dedup();
    for at in moments {
        let x = rect.left() + rect.width() * at.ticks() as f32 / duration;
        // Отметка у самого края целиком остаётся на клипе.
        let inside = (rect.left() + HALF)..=(rect.right() - HALF).max(rect.left() + HALF);
        let x = x.clamp(*inside.start(), *inside.end());
        if !visible.x_range().contains(x) {
            continue;
        }
        let center = Pos2::new(x, rect.bottom() - HALF - 2.0);
        let points = [(0.0, -HALF), (HALF, 0.0), (0.0, HALF), (-HALF, 0.0)];
        let points = points.map(|(x, y)| center + Vec2::new(x, y));
        let mark = Shape::convex_polygon(points.to_vec(), theme.clip_label, outline);
        painter.add(mark);
    }
}
