//! Приём плиток библиотеки на дорожках: титр ложится на время под указателем, эффект — на клип,
//! переход — на ближайшую склейку этого клипа.

use super::TimelineAction;
use super::clips::{CLIP_VERTICAL_INSET_PX, ClipsContext};
use crate::library::CreativeEntry;
use crate::model::ids::ClipId;
use crate::model::project::Clip;
use crate::model::time::Time;
use egui::{Pos2, Rangef, Rect, Sense, Stroke, StrokeKind, Ui};

const HIGHLIGHT_WIDTH: f32 = 2.0;
const HIGHLIGHT_FILL_ALPHA: f32 = 0.25;

/// Куда отпустили плитку. Как применить её, решает приложение: те же правила, что у щелчка.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CreativeDrop {
    Text {
        entry: CreativeEntry,
        at: Time,
    },
    OnClip {
        entry: CreativeEntry,
        clip: ClipId,
        at: Time,
    },
    /// Под указателем нет клипа, а плитке он нужен.
    Missed,
}

pub(super) fn show(ui: &mut Ui, ctx: ClipsContext<'_>, actions: &mut Vec<TimelineAction>) {
    let area = ctx.frame.clips();
    if !area.is_positive() {
        return;
    }
    let id = ui.make_persistent_id("timeline_creative_drop");
    let response = ui.interact(area, id, Sense::hover());
    let Some(entry) = response.dnd_hover_payload::<CreativeEntry>() else {
        return;
    };
    let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) else {
        return;
    };
    let drop = resolve(ctx, *entry, pointer);
    paint_target(ui, ctx, drop);
    if response.dnd_release_payload::<CreativeEntry>().is_some() {
        actions.push(TimelineAction::Creative(drop));
    }
}

fn resolve(ctx: ClipsContext<'_>, entry: CreativeEntry, pointer: Pos2) -> CreativeDrop {
    let at = ctx
        .frame
        .time_at_screen_x(ctx.view, pointer.x)
        .max(Time::ZERO);
    match entry {
        CreativeEntry::Title | CreativeEntry::Subtitle => CreativeDrop::Text {
            entry,
            at: ctx.document.settings().frame_rate().nearest_frame_start(at),
        },
        CreativeEntry::Effect(_) | CreativeEntry::LutFile | CreativeEntry::Transition(_) => {
            match clip_under(ctx, pointer.y, at) {
                Some(clip) => CreativeDrop::OnClip {
                    entry,
                    clip: clip.id(),
                    at,
                },
                None => CreativeDrop::Missed,
            }
        }
    }
}

/// Последний из перекрывающихся клипов: он нарисован сверху.
fn clip_under(ctx: ClipsContext<'_>, y: f32, at: Time) -> Option<&Clip> {
    let track = ctx.document.tracks().get(ctx.rows.index_at(y)?)?;
    track
        .clips()
        .iter()
        .rfind(|clip| clip.timeline().contains(at))
}

fn paint_target(ui: &Ui, ctx: ClipsContext<'_>, drop: CreativeDrop) {
    let painter = ui.painter().with_clip_rect(ctx.frame.clips());
    let accent = ctx.config.theme.accent;
    let stroke = Stroke::new(HIGHLIGHT_WIDTH, accent);
    let x = |at: Time| ctx.frame.screen_x(ctx.view, at);
    match drop {
        CreativeDrop::Text { at, .. } => {
            painter.vline(x(at), ctx.frame.playhead_span(), stroke);
        }
        CreativeDrop::OnClip { entry, clip, at } => {
            let cut = match entry {
                CreativeEntry::Transition(_) => ctx.document.transition_cut(&[clip], at).ok(),
                _ => None,
            };
            let index = ctx
                .document
                .tracks()
                .iter()
                .position(|track| track.clip(clip).is_some());
            let (Some(clip), Some(row)) = (
                ctx.document.clip(clip),
                index.and_then(|index| ctx.rows.span(index)),
            ) else {
                return;
            };
            let row = row.shrink(CLIP_VERTICAL_INSET_PX);
            match cut.and_then(|(_, incoming)| ctx.document.clip(incoming)) {
                Some(incoming) => {
                    painter.vline(x(incoming.start()), row, Stroke::new(6.0, accent));
                }
                None => {
                    let chip =
                        Rect::from_x_y_ranges(Rangef::new(x(clip.start()), x(clip.end())), row);
                    let fill = accent.gamma_multiply(HIGHLIGHT_FILL_ALPHA);
                    painter.rect(chip, 6.0, fill, stroke, StrokeKind::Inside);
                }
            }
        }
        CreativeDrop::Missed => {}
    }
}
