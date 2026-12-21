//! Лезвие: режет клип там, куда нажали, и показывает будущий разрез под указателем.

use super::clips::ClipsContext;
use crate::editor::EditorCommand;
use crate::model::project::{Clip, LinkPolicy};
use crate::model::time::Time;
use crate::state::UiState;
use crate::state::timeline::TimelineTool;
use crate::timeline::snap::{snap_time, targets};
use egui::{CursorIcon, Rect, Response, Stroke, Ui};

/// Что заденет разрез.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    Clip,
    AllTracks,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Cut {
    at: Time,
    reach: Reach,
}

impl Cut {
    pub(super) fn command(self, ctx: &ClipsContext<'_>, clip: &Clip) -> EditorCommand {
        let clips = match self.reach {
            Reach::Clip => vec![clip.id()],
            Reach::AllTracks => ctx
                .document
                .tracks()
                .iter()
                .filter(|track| !track.locked())
                .flat_map(|track| track.clips())
                .map(Clip::id)
                .collect(),
        };
        EditorCommand::SplitClips {
            clips,
            at: self.at,
            links: LinkPolicy::of(ctx.modes.linked),
        }
    }
}

/// Разрез под указателем: на границе кадра, с прилипанием к курсору, маркерам и склейкам.
pub(super) fn cut_under(
    ctx: &ClipsContext<'_>,
    state: &UiState,
    response: &Response,
) -> Option<Cut> {
    let pointer = response
        .interact_pointer_pos()
        .or_else(|| response.hover_pos())?;
    let pointed = ctx.frame.time_at_screen_x(ctx.view, pointer.x);
    let snapped = ctx.modes.snapping.then(|| {
        let targets = targets(ctx.document, state.player.playhead(), &[]);
        snap_time(ctx.view, pointed, &targets, ctx.modes.snap_threshold_px)
    });
    let at = match snapped {
        Some(snapped) if snapped.target.is_some() => snapped.at,
        _ => frame_start(ctx, pointed),
    };
    let reach = if response.ctx.input(|input| input.modifiers.shift) {
        Reach::AllTracks
    } else {
        Reach::Clip
    };
    Some(Cut { at, reach })
}

/// Линия будущего разреза над клипом (с Shift — над всеми дорожками).
pub(super) fn show_guide(
    ui: &Ui,
    ctx: &ClipsContext<'_>,
    state: &UiState,
    response: &Response,
    clip: Rect,
) {
    if state.timeline.tool != TimelineTool::Split || !response.hovered() {
        return;
    }
    let Some(cut) = cut_under(ctx, state, response) else {
        return;
    };
    ui.ctx().set_cursor_icon(CursorIcon::VerticalText);
    let x = ctx.frame.screen_x(ctx.view, cut.at);
    let span = match cut.reach {
        Reach::Clip => clip.y_range(),
        Reach::AllTracks => ctx.frame.playhead_span(),
    };
    // Линия рисуется поверх соседних рядов, поэтому слой общий для всей панели дорожек.
    ui.painter().with_clip_rect(ctx.frame.clips()).vline(
        x,
        span,
        Stroke::new(1.5, ctx.config.theme.accent),
    );
}

/// Начало кадра проекта, на который показывает указатель.
fn frame_start(ctx: &ClipsContext<'_>, at: Time) -> Time {
    let rate = ctx.document.settings().frame_rate();
    let frame = i64::try_from(rate.frame_index_at(at)).unwrap_or(i64::MAX);
    Time::from_ticks(rate.frame_duration().ticks().saturating_mul(frame))
}
