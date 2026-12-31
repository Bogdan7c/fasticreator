//! Какие моменты файлов нужны монтажу.
use super::Wanted;
use crate::{
    time::{MediaRange, MediaTime},
    timeline::{
        FrameFill, Material, MediaSegment, RetouchMark, Timeline, VisualClip, VisualContent,
        VisualTrack,
    },
};
use std::{collections::HashSet, path::PathBuf};

/// Скорость, которую от обычной не отличить: смазывать нечего.
const NORMAL_SPEED: f64 = 1.01;

/// Кадры, которых ждёт один клип, по порядку показа.
#[derive(Clone, Debug, PartialEq)]
pub struct SmoothNeed {
    /// Номер клипа. У содержимого составного клипа — свой.
    pub clip: u64,
    pub source: PathBuf,
    /// Ретушь: рисуют уже по готовому материалу.
    pub retouch: RetouchMark,
    pub frames: Vec<Wanted>,
    /// Где в открытом монтаже это видно: ближнее к плейхеду нужнее.
    pub shown: MediaRange,
}

impl Wanted {
    /// Кадр монтажа, который начинается через `offset` от начала клипа и длится `frame`. `shutter` — какую долю
    /// кадра открыт затвор.
    pub(crate) fn of(
        segment: &MediaSegment,
        offset: MediaTime,
        frame: MediaTime,
        shutter: f32,
    ) -> Self {
        let at = segment.source_time(offset);
        let step = segment
            .source_time(offset.saturating_add(frame))
            .saturating_sub(at)
            .ticks();
        let is_fast = step.unsigned_abs() as f64 > frame.ticks() as f64 * NORMAL_SPEED;
        let open = if is_fast {
            (step as f64 * f64::from(shutter)).round() as i64
        } else {
            0
        };
        Self {
            at: at.ticks().max(0),
            step,
            open,
        }
    }
}

impl Timeline {
    /// Все кадры, которые ждут клипы с плавным ходом, вместе с содержимым составных клипов.
    /// `span` — какой отрезок монтажа покажут: кадры отсчитываются от его начала.
    pub fn frames_to_smooth(&self, span: MediaRange) -> Vec<SmoothNeed> {
        let mut needs = Vec::new();
        self.collect_smooth(span, None, &mut HashSet::new(), &mut needs);
        needs
    }

    fn collect_smooth(
        &self,
        span: MediaRange,
        outer: Option<MediaRange>,
        seen: &mut HashSet<u64>,
        needs: &mut Vec<SmoothNeed>,
    ) {
        for track in self.drawn_tracks() {
            for clip in &track.clips {
                let VisualContent::Media(segment) = &clip.content else {
                    continue;
                };
                // Один составной клип бывает показан много раз.
                if !seen.insert(clip.id) {
                    continue;
                }
                let shown = outer.unwrap_or(clip.range);
                match &segment.material {
                    Material::Silence => {}
                    Material::Montage(inner) => {
                        // Составной клип показывают со своего места и своим ходом: нужен он весь.
                        let whole = MediaRange::new(MediaTime::ZERO, inner.duration);
                        inner.collect_smooth(whole, Some(shown), seen, needs);
                    }
                    Material::File(source) => {
                        let frames = self.smooth_frames(span, track, clip, segment);
                        if !frames.is_empty() {
                            needs.push(SmoothNeed {
                                clip: clip.id,
                                source: source.clone(),
                                retouch: segment.retouched().mark(),
                                frames,
                                shown,
                            });
                        }
                    }
                }
            }
        }
    }

    fn smooth_frames(
        &self,
        span: MediaRange,
        track: &VisualTrack,
        clip: &VisualClip,
        segment: &MediaSegment,
    ) -> Vec<Wanted> {
        let FrameFill::Smooth(shelf) = &segment.frames else {
            return Vec::new();
        };
        if segment.pace.is_frozen() {
            return Vec::new();
        }
        let seen = track.seen_range(clip);
        let rate = self.frame_rate;
        let first = rate.frame_index(seen.start.saturating_sub(span.start).max(MediaTime::ZERO));
        let numbers = first..;
        let moments = numbers.map(|number| span.start.saturating_add(rate.frame_start(number)));
        let frame = rate.frame_start(1);
        let mut frames: Vec<Wanted> = moments
            .skip_while(|at| *at < seen.start)
            .take_while(|at| *at < seen.end.min(span.end))
            .map(|at| {
                let offset = at.saturating_sub(clip.range.start);
                Wanted::of(segment, offset, frame, shelf.shutter())
            })
            // Кадры, снятые на ходу и выправленные, складывать в один нельзя: каждый выправлен по-своему.
            .filter(|wanted| clip.steady.ready().is_none() || !wanted.is_smeared())
            .collect();
        frames.dedup();
        frames
    }
}
