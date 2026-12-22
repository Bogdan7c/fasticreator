//! Начинка составного клипа на дорожке: кадры и волна того, что лежит внутри.
//!
//! Кадры берутся у файлов содержимого, а не рисуются заново: ими уже владеет таймлайн,
//! и отдельной работы видеокарте не прибавляется. Титры и эффекты в полоске не видны.

use super::clip_body::{ClipVisuals, frame_step};
use crate::config::AppTheme;
use crate::model::ids::CompoundId;
use crate::model::media::{MediaContentKey, MediaKind};
use crate::model::project::{Clip, ClipContent, MontageView, Project, SequenceId, TrackKind};
use crate::model::time::Time;
use crate::theme::UNTINTED;
use crate::ui::waveform::{self, SourceSpan};
use egui::{Painter, Pos2, Rangef, Rect, Vec2};

pub(super) struct CompoundBody<'a> {
    pub(super) document: &'a Project,
    pub(super) visuals: &'a dyn ClipVisuals,
    pub(super) theme: &'a AppTheme,
}

impl<'a> CompoundBody<'a> {
    /// `span` — какой кусок содержимого показывает клип, слева направо.
    pub(super) fn paint(
        &self,
        painter: &Painter,
        rect: Rect,
        clip: &Clip,
        compound: CompoundId,
        span: SourceSpan,
    ) {
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        match clip.stream() {
            MediaKind::Video => self.paint_frames(&painter, rect, compound, span),
            MediaKind::Audio => {
                let gain = (clip.style().volume / 100.0).max(0.0);
                self.paint_sound(&painter, rect, compound, span, gain);
            }
        }
    }

    fn montage(&self, compound: CompoundId) -> Option<MontageView<'a>> {
        self.document.montage(SequenceId::Compound(compound))
    }

    fn paint_frames(&self, painter: &Painter, rect: Rect, compound: CompoundId, span: SourceSpan) {
        let visible = rect.intersect(painter.clip_rect());
        let width = rect.height() * self.document.settings().frame_size().aspect_ratio();
        if !visible.is_positive() || width < 1.0 {
            return;
        }
        let seconds_per_point = (span.end - span.start) / f64::from(rect.width());
        let step = frame_step(seconds_per_point.abs() * f64::from(width));
        let first = ((visible.left() - rect.left()) / width).floor() as usize;
        let last = ((visible.right() - rect.left()) / width).ceil() as usize;
        for index in first..last {
            let left = rect.left() + index as f32 * width;
            let at = span.start + f64::from(left - rect.left()) * seconds_per_point;
            let shown = Time::try_from_secs_f64(at.max(0.0))
                .ok()
                .and_then(|at| self.picture_at(compound, at));
            let Some((content, at)) = shown else { continue };
            // Сетка моментов — у файла: соседние плитки и соседние копии просят одни кадры.
            let grid = (at.as_secs_f64() / step).floor() * step;
            let Ok(at) = Time::try_from_secs_f64(grid.max(0.0)) else {
                continue;
            };
            let Some(texture) = self.visuals.frame(content, at) else {
                continue;
            };
            // Кадр другой формы вписывается в плитку, как и в самом монтаже.
            let tile = Vec2::new(width, rect.height());
            let fitted = texture.size * (tile / texture.size).min_elem();
            let center = Pos2::new(left + width / 2.0, rect.center().y);
            painter.image(
                texture.id,
                Rect::from_center_size(center, fitted),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                UNTINTED,
            );
        }
    }

    /// Файл, чья картинка лежит выше остальных в этот момент содержимого.
    fn picture_at(&self, compound: CompoundId, at: Time) -> Option<(MediaContentKey, Time)> {
        let montage = self.montage(compound)?;
        let tracks = montage
            .tracks()
            .iter()
            .filter(|track| track.kind() == TrackKind::Video && track.visible());
        tracks
            .flat_map(|track| track.clips())
            .filter(|clip| clip.enabled() && clip.timeline().contains(at))
            .find_map(|clip| match clip.content() {
                ClipContent::Media(media) => {
                    let source = self.document.media_source(*media)?;
                    let found = !self.visuals.is_missing(*media);
                    found.then(|| (source.content_key(), clip.source_time_at(at)))
                }
                ClipContent::Compound(inner) => self.picture_at(*inner, clip.source_time_at(at)),
                ClipContent::Text { .. } | ClipContent::Adjustment => None,
            })
    }

    fn paint_sound(
        &self,
        painter: &Painter,
        rect: Rect,
        compound: CompoundId,
        span: SourceSpan,
        gain: f32,
    ) {
        let Some(montage) = self.montage(compound) else {
            return;
        };
        let length = span.end - span.start;
        if length == 0.0 {
            return;
        }
        let x_of = |at: Time| {
            let share = (at.as_secs_f64() - span.start) / length;
            rect.left() + (share * f64::from(rect.width())) as f32
        };
        let sounding = montage
            .tracks()
            .iter()
            .filter(|track| track.kind() == TrackKind::Audio && !track.muted());
        for clip in sounding
            .flat_map(|track| track.clips())
            .filter(|clip| clip.enabled())
        {
            let range = clip.timeline();
            // У обратного хода снаружи начало клипа оказывается справа.
            let (left, right) = if length > 0.0 {
                (range.start(), range.end())
            } else {
                (range.end(), range.start())
            };
            let part = Rect::from_x_y_ranges(Rangef::new(x_of(left), x_of(right)), rect.y_range());
            if !part.intersects(painter.clip_rect()) {
                continue;
            }
            let part_span = SourceSpan {
                start: clip.source_time_at(left).as_secs_f64(),
                end: clip.source_time_at(right).as_secs_f64(),
            };
            let gain = gain * (clip.style().volume / 100.0).max(0.0);
            match clip.content() {
                ClipContent::Media(media) => {
                    let Some(source) = self.document.media_source(*media) else {
                        continue;
                    };
                    if let Some(wave) = self.visuals.waveform(source.content_key()) {
                        let color = self.theme.clip_waveform;
                        waveform::paint(painter, part, wave, part_span, gain, color);
                    }
                }
                ClipContent::Compound(inner) => {
                    let painter = painter.with_clip_rect(part.intersect(painter.clip_rect()));
                    self.paint_sound(&painter, part, *inner, part_span, gain);
                }
                ClipContent::Text { .. } | ClipContent::Adjustment => {}
            }
        }
    }
}
