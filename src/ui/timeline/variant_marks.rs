//! Отметки на клипах, пока открыта панель «Take changes»: что ветка поменяла, что убрала и о чём спорят обе.
use crate::{config::AppConfig, state::variants::ClipMark, theme::shape::CARD_RADIUS};
use egui::{Painter, Pos2, Rect, Shape, Stroke, StrokeKind};

/// Обводит плашку снаружи: внутри уже стоит рамка выделения, и видно их обе.
pub(super) fn paint(painter: &Painter, chip: Rect, mark: ClipMark, config: &AppConfig) {
    let theme = &config.theme;
    let layout = &config.layout.variants;
    let color = match mark {
        ClipMark::Changed => theme.accent,
        ClipMark::Disputed => theme.conflict,
        // Клип ещё на месте, но в ветке его нет.
        ClipMark::Removed => theme.text_primary,
    };
    let line = Stroke::new(layout.mark, color);
    if mark != ClipMark::Removed {
        painter.rect_stroke(chip, CARD_RADIUS, line, StrokeKind::Outside);
        return;
    }
    dashed(painter, chip, line, layout.dash);
}

/// Плашка вместе с отметкой.
pub(super) fn around(chip: Rect, config: &AppConfig) -> Rect {
    chip.expand(config.layout.variants.mark)
}

/// Штриховая рамка снаружи плашки.
pub(super) fn dashed(painter: &Painter, chip: Rect, line: Stroke, [dash, gap]: [f32; 2]) {
    let edge = seen_part(painter, chip).expand(line.width / 2.0);
    let around = [
        edge.left_top(),
        edge.right_top(),
        edge.right_bottom(),
        edge.left_bottom(),
        edge.left_top(),
    ];
    painter.extend(Shape::dashed_line(&around, line, dash, gap));
}

/// Видимая часть плашки с запасом по краям. Клип длиннее экрана в сотни раз дал бы тысячи невидимых штрихов.
pub(super) fn seen_part(painter: &Painter, chip: Rect) -> Rect {
    let view = painter.clip_rect().expand(chip.height());
    Rect::from_min_max(
        Pos2::new(chip.left().max(view.left()), chip.top()),
        Pos2::new(chip.right().min(view.right()), chip.bottom()),
    )
}
