//! Просмотр эффекта до щелчка: мышь постояла на плитке — эффект виден в большом кадре.
use crate::config::AppConfig;
use crate::widgets::deadline::wake_after;
use egui::{Id, Response};

/// Плитка, на которой стоит мышь.
#[derive(Debug, Clone, Copy)]
struct Rest {
    tile: Id,
    since: f64,
    /// Последний кадр окна, когда мышь была здесь. Пропуск значит, что она уходила.
    frame: u64,
    /// Эффект уже положили: показанный ещё раз, он лёг бы поверх самого себя.
    is_spent: bool,
}

/// Пора ли показать эффект этой плитки. Alt на время прячет его: видно, как было.
pub(super) fn is_due(tile: &Response, config: &AppConfig) -> bool {
    if !tile.contains_pointer() || !tile.hovered() {
        return false;
    }
    let memory = Id::new("hovered-effect-tile");
    let frame = tile.ctx.cumulative_frame_nr();
    let (now, is_pressed, is_held_back) = tile.ctx.input(|input| {
        let pressed = input.pointer.any_down();
        (input.time, pressed, input.modifiers.alt)
    });
    let known = tile.ctx.data(|data| data.get_temp::<Rest>(memory));
    let mut rest = known
        .filter(|rest| rest.tile == tile.id && rest.frame + 1 >= frame)
        .unwrap_or(Rest {
            tile: tile.id,
            since: now,
            frame,
            is_spent: false,
        });
    rest.frame = frame;
    // Плитку нажали или потащили.
    rest.is_spent |= is_pressed || tile.clicked();
    tile.ctx.data_mut(|data| data.insert_temp(memory, rest));
    if rest.is_spent || is_held_back {
        return false;
    }
    let left = config.background.hover_preview_delay.as_secs_f64() - (now - rest.since);
    if left > 0.0 {
        let left = std::time::Duration::from_secs_f64(left);
        wake_after(&tile.ctx, left);
        return false;
    }
    true
}
