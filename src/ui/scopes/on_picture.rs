//! Приборы в просмотре: вид поверх кадра, маленький прибор и подсказка у указателя.
use super::graph::{self, Detail, Graph};
use super::words::describe;
use crate::config::AppConfig;
use crate::state::scopes::{ScopePlace, ScopesState};
use crate::theme::UNTINTED;
use crate::theme::shape::CONTROL_RADIUS;
use crate::workspace::scopes::{ScopeKind, ScopeSettings, SmallScope};
use egui::{FontId, Pos2, Rect, Ui, Vec2};

/// Наибольшая ширина маленького прибора и его доля от кадра.
const WIDTH: f32 = 220.0;
const PICTURE_SHARE: f32 = 0.4;
const RATIO: f32 = 0.56;
const EDGE_GAP: f32 = 10.0;
const HINT_OFFSET: Vec2 = Vec2::new(16.0, 18.0);

/// Где в просмотре лежит кадр.
#[derive(Clone, Copy)]
pub(in crate::ui) struct PictureStage {
    pub(in crate::ui) frame: Rect,
    /// Видимая часть просмотра: увеличенный кадр выходит за неё.
    pub(in crate::ui) visible: Rect,
    pub(in crate::ui) words: PointerWords,
}

/// Кто говорит у указателя.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum PointerWords {
    /// Приборы называют цвет под ним.
    Color,
    /// На кадре работает инструмент: у него своя подсказка.
    Hand,
}

/// Кладёт на кадр то, о чём говорят приборы, и запоминает, где стоит указатель.
pub(in crate::ui) fn show_on_picture(
    ui: &mut Ui,
    stage: PictureStage,
    settings: ScopeSettings,
    state: &mut ScopesState,
    config: &AppConfig,
) {
    let scale = ui.pixels_per_point();
    let sides = [stage.frame.width(), stage.frame.height()];
    state.picture_pixels = sides.map(|side| (side * scale).round() as u32);
    let seen = stage.frame.intersect(stage.visible);
    if let Some(over) = state.shown.over_picture {
        let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let painter = ui.painter().with_clip_rect(stage.visible);
        painter.image(over, stage.frame, whole, UNTINTED);
    }
    let small = small_scope(settings, state.adjusting);
    let pointer = ui
        .rect_contains_pointer(seen)
        .then(|| ui.input(|input| input.pointer.hover_pos()))
        .flatten()
        .filter(|_| settings.open || small.is_some());
    state.pointer = pointer.map(|at| {
        let place = (at - stage.frame.min) / stage.frame.size();
        [place.x, place.y]
    });
    if let Some(kind) = small {
        let rect = small_place(seen, kind, pointer);
        let graph = Graph {
            place: ScopePlace::Picture,
            kind,
            zoom: settings.zoom.factor(),
            detail: Detail::Bare,
        };
        graph::show(ui, rect, &graph, state, config);
    }
    if settings.open
        && stage.words == PointerWords::Color
        && let (Some(at), Some(color)) = (pointer, state.shown.probed)
        // Пока что-то тянут, подсказка закрывала бы место работы.
        && !ui.input(|input| input.pointer.any_down())
    {
        plate(ui, at, stage.visible, &describe(color), config);
    }
}

/// Какой прибор показать поверх кадра.
fn small_scope(settings: ScopeSettings, adjusting: Option<ScopeKind>) -> Option<ScopeKind> {
    // Большие приборы уже на виду.
    if settings.open {
        return None;
    }
    match settings.on_picture {
        SmallScope::Never => None,
        SmallScope::WhileAdjusting => adjusting,
        SmallScope::Always => adjusting.or(settings.kinds.first().copied()),
    }
}

/// Левый нижний угол кадра, а если там указатель — правый.
fn small_place(seen: Rect, kind: ScopeKind, pointer: Option<Pos2>) -> Rect {
    let width = WIDTH.min(seen.width() * PICTURE_SHARE);
    let height = (width * RATIO).min(seen.height() * PICTURE_SHARE);
    let size = if kind == ScopeKind::Vectorscope {
        Vec2::splat(height)
    } else {
        Vec2::new(width, height)
    };
    let left = Rect::from_min_size(
        Pos2::new(seen.left() + EDGE_GAP, seen.bottom() - EDGE_GAP - size.y),
        size,
    );
    let is_covered = pointer.is_some_and(|at| left.expand(EDGE_GAP * 2.0).contains(at));
    if is_covered {
        left.translate(Vec2::new(seen.width() - 2.0 * EDGE_GAP - size.x, 0.0))
    } else {
        left
    }
}

/// Слова на тёмной плашке у указателя.
pub(in crate::ui) fn plate(ui: &Ui, pointer: Pos2, visible: Rect, text: &str, config: &AppConfig) {
    let theme = &config.theme;
    let font = FontId::proportional(12.0);
    let ink = theme.overlay_text;
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, ink);
    let size = galley.size() + Vec2::new(16.0, 10.0);
    let mut plate = Rect::from_min_size(pointer + HINT_OFFSET, size);
    // У края просмотра подсказка переходит на другую сторону указателя.
    if plate.right() > visible.right() {
        plate = plate.translate(Vec2::new(-size.x - 2.0 * HINT_OFFSET.x, 0.0));
    }
    if plate.bottom() > visible.bottom() {
        plate = plate.translate(Vec2::new(0.0, -size.y - 2.0 * HINT_OFFSET.y));
    }
    ui.painter()
        .rect_filled(plate, CONTROL_RADIUS, theme.overlay_bg);
    let corner = plate.center() - galley.size() / 2.0;
    ui.painter().galley(corner, galley, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_small_scope_follows_the_knob_and_the_setting() {
        let mut settings = ScopeSettings::default();
        let knob = Some(ScopeKind::Vectorscope);
        assert_eq!(small_scope(settings, None), None);
        assert_eq!(small_scope(settings, knob), knob);
        settings.on_picture = SmallScope::Always;
        assert_eq!(small_scope(settings, None), Some(ScopeKind::Waveform));
        assert_eq!(small_scope(settings, knob), knob);
        settings.open = true;
        assert_eq!(small_scope(settings, knob), None);
        settings.open = false;
        settings.on_picture = SmallScope::Never;
        assert_eq!(small_scope(settings, knob), None);
    }

    #[test]
    fn the_small_scope_steps_away_from_the_pointer() {
        let seen = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(800.0, 450.0));
        let calm = small_place(seen, ScopeKind::Waveform, None);
        assert!(seen.contains_rect(calm));
        let moved = small_place(seen, ScopeKind::Waveform, Some(calm.center()));
        assert!(seen.contains_rect(moved) && !moved.contains(calm.center()));
    }
}
