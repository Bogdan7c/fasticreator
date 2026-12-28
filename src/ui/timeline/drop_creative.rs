//! Приём плиток библиотеки на дорожках: титр ложится на время под указателем, эффект — на клип
//! или отдельным слоем мимо клипа, переход — на ближайшую склейку этого клипа.

use super::TimelineAction;
use super::clips::{CLIP_VERTICAL_INSET_PX, ClipsContext};
use super::effect_layer;
use crate::library::CreativeEntry;
use crate::model::creative::Joint;
use crate::model::ids::{ClipId, TrackId};
use crate::model::project::Clip;
use crate::model::time::{Time, TimeRange};
use egui::{DragAndDrop, Pos2, Rangef, Rect, Stroke, StrokeKind, Ui};
use property::Id;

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
    Instrument {
        kind: Id,
        at: Time,
        /// Дорожка под рукой. Подойдёт ли она, решает приложение.
        pointed: Option<TrackId>,
    },
    /// Эффект отпустили мимо клипа: он станет слоем.
    Layer {
        entry: CreativeEntry,
        range: TimeRange,
        pointed: Option<TrackId>,
    },
    /// Под указателем нет клипа, а плитке он нужен.
    Missed,
}

pub(super) fn show(
    ui: &mut Ui,
    ctx: ClipsContext<'_>,
    playhead: Time,
    actions: &mut Vec<TimelineAction>,
) {
    // Линейка лежит вплотную над верхней дорожкой: бросок «над клипом» попадает на неё.
    // Она вне области прокрутки, поэтому место указателя сверяется с геометрией напрямую.
    let area = ctx.frame.clips().union(ctx.frame.ruler_clips());
    let Some(entry) = DragAndDrop::payload::<CreativeEntry>(ui.ctx()) else {
        return;
    };
    let Some(pointer) = ui
        .input(|input| input.pointer.latest_pos())
        .filter(|pointer| area.is_positive() && area.contains(*pointer))
    else {
        return;
    };
    let drop = resolve(ctx, *entry, pointer, playhead);
    paint_target(ui, ctx, drop, pointer);
    if ui.input(|input| input.pointer.any_released()) {
        DragAndDrop::clear_payload(ui.ctx());
        actions.push(TimelineAction::Creative(drop));
    }
}

fn resolve(
    ctx: ClipsContext<'_>,
    entry: CreativeEntry,
    pointer: Pos2,
    playhead: Time,
) -> CreativeDrop {
    let at = ctx
        .frame
        .time_at_screen_x(ctx.view, pointer.x)
        .max(Time::ZERO);
    match entry {
        CreativeEntry::Instrument(kind) => CreativeDrop::Instrument {
            kind,
            at: ctx.document.settings().frame_rate().nearest_frame_start(at),
            pointed: row_under(ctx, pointer.y)
                .and_then(|row| ctx.document.tracks().get(row))
                .map(|track| track.id()),
        },
        CreativeEntry::Title
        | CreativeEntry::Subtitle
        | CreativeEntry::TitleStyle(_)
        | CreativeEntry::Shape(_)
        | CreativeEntry::Particles(_)
        | CreativeEntry::World(_)
        | CreativeEntry::Chart(_)
        | CreativeEntry::Counter
        | CreativeEntry::Drawing(_)
        | CreativeEntry::Template(_) => CreativeDrop::Text {
            entry,
            at: ctx.document.settings().frame_rate().nearest_frame_start(at),
        },
        CreativeEntry::Effect { .. }
        | CreativeEntry::LutFile
        | CreativeEntry::Lut(_)
        | CreativeEntry::Transition(_) => {
            let target = effect_layer::target_of(entry);
            let over_clip = clip_under(ctx, pointer.y, at).filter(|_| {
                !target.is_some_and(|target| effect_layer::wants_layer(ctx, target, pointer.y))
            });
            match (over_clip, target) {
                (Some(clip), _) => CreativeDrop::OnClip {
                    entry,
                    clip: clip.id(),
                    at,
                },
                (None, Some(_)) => CreativeDrop::Layer {
                    entry,
                    range: effect_layer::snapped_range(ctx, at, playhead),
                    pointed: effect_layer::pointed_track(ctx, pointer.y),
                },
                (None, None) => CreativeDrop::Missed,
            }
        }
    }
}

/// Строка под указателем. Над линейкой строк нет, даже если дорожки прокручены под неё.
pub(super) fn row_under(ctx: ClipsContext<'_>, y: f32) -> Option<usize> {
    let shown = ctx.frame.clips().y_range().contains(y);
    shown.then(|| ctx.rows.index_at(y)).flatten()
}

/// Последний из перекрывающихся клипов: он нарисован сверху.
fn clip_under(ctx: ClipsContext<'_>, y: f32, at: Time) -> Option<&Clip> {
    let track = ctx.document.tracks().get(row_under(ctx, y)?)?;
    track
        .clips()
        .iter()
        .rfind(|clip| clip.timeline().contains(at))
}

fn paint_target(ui: &Ui, ctx: ClipsContext<'_>, drop: CreativeDrop, pointer: Pos2) {
    let painter = ui.painter().with_clip_rect(ctx.frame.clips());
    let accent = ctx.config.theme.accent;
    let stroke = Stroke::new(HIGHLIGHT_WIDTH, accent);
    let x = |at: Time| ctx.frame.screen_x(ctx.view, at);
    match drop {
        CreativeDrop::Text { at, .. } | CreativeDrop::Instrument { at, .. } => {
            painter.vline(x(at), ctx.frame.playhead_span(), stroke);
        }
        CreativeDrop::OnClip { entry, clip, at } => {
            let joint = match entry {
                CreativeEntry::Transition(_) => ctx.document.joint_at(clip, at).ok(),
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
            let place = joint.and_then(|joint| match joint {
                Joint::Cut { incoming, .. } | Joint::Entrance(incoming) => {
                    Some(ctx.document.clip(incoming)?.start())
                }
                Joint::Exit(outgoing) => Some(ctx.document.clip(outgoing)?.end()),
            });
            match place {
                Some(place) => {
                    painter.vline(x(place), row, Stroke::new(6.0, accent));
                }
                None => {
                    let chip =
                        Rect::from_x_y_ranges(Rangef::new(x(clip.start()), x(clip.end())), row);
                    let fill = accent.gamma_multiply(HIGHLIGHT_FILL_ALPHA);
                    painter.rect(chip, 6.0, fill, stroke, StrokeKind::Inside);
                }
            }
        }
        CreativeDrop::Layer {
            entry,
            range,
            pointed,
        } => {
            if let Some(target) = effect_layer::target_of(entry) {
                effect_layer::paint(ui, ctx, target, range, pointed, pointer);
            }
        }
        CreativeDrop::Missed => {}
    }
}
