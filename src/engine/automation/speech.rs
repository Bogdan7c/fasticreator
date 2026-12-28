//! Где в монтаже говорят и как под эту речь убавляется музыка.
use super::hearing::Sources;
use super::{Span, heard_tracks, to_media_time, to_project_time};
use crate::engine::plan::{MontagePlan, PlaybackPlan, PlaybackTrack, track::PlaybackClip};
use crate::model::ids::{CompoundId, TrackId};
use crate::model::project::{ClipContent, ClipMotion};
use crate::model::sound_care::SoundRole;
use crate::model::time::Time;
use media_engine::time::{MediaRange, MediaTime};
use media_engine::timeline::{GainCurve, GainPoint};
use std::collections::HashMap;
use std::rc::Rc;

/// Музыка стихает заранее: к первому слову она уже тихая.
const FADE_DOWN_SECONDS: f64 = 0.35;
/// После последнего слова музыка чуть ждёт и плавно возвращается.
const WAIT_SECONDS: f64 = 0.3;
const FADE_UP_SECONDS: f64 = 0.9;
/// В паузе короче этой музыка не всплывает: иначе она «дышит» между фразами.
const SHORTEST_RETURN_SECONDS: f64 = 1.0;
/// Голос тише этого музыке не мешает.
const AUDIBLE_GAIN: f32 = 0.03;
/// Кусок фразы, внутри которого громкость клипа считается одинаковой.
const LONGEST_PIECE_SECONDS: f64 = 0.5;

pub(super) struct Speech<'a> {
    plan: &'a PlaybackPlan,
    sources: &'a Sources<'a>,
    roles: &'a HashMap<TrackId, SoundRole>,
    /// Речь каждого составного клипа в его собственном времени.
    compounds: HashMap<CompoundId, Rc<[Span]>>,
}

impl<'a> Speech<'a> {
    pub(super) fn new(
        plan: &'a PlaybackPlan,
        sources: &'a Sources<'a>,
        roles: &'a HashMap<TrackId, SoundRole>,
    ) -> Self {
        Self {
            plan,
            sources,
            roles,
            compounds: HashMap::new(),
        }
    }

    /// Кривая, с которой дорожка `ducked` уступает речи своего монтажа.
    pub(super) fn ducking(&mut self, montage: &MontagePlan, ducked: &PlaybackTrack) -> GainCurve {
        // Сама себе дорожка не помеха, даже если на ней тоже говорят.
        let speech = self.in_montage(montage, |track| track.id() != ducked.id());
        curve(&speech, ducked.mix().ducking.db() as f32)
    }

    /// Отрезки речи монтажа по порядку, без наложений.
    fn in_montage(
        &mut self,
        montage: &MontagePlan,
        listens_to: impl Fn(&PlaybackTrack) -> bool,
    ) -> Vec<Span> {
        let mut spans = Vec::new();
        for track in heard_tracks(montage) {
            if self.roles.get(&track.id()) == Some(&SoundRole::Voice) && listens_to(track) {
                for clip in track.clips().iter().filter(|clip| clip.enabled()) {
                    self.in_clip(clip, &mut spans);
                }
            }
        }
        spans.sort_unstable();
        merged(&spans, MediaTime::ZERO)
    }

    fn in_clip(&mut self, clip: &PlaybackClip, spans: &mut Vec<Span>) {
        if clip.motion() == ClipMotion::Hold {
            return;
        }
        match clip.content() {
            ClipContent::Media(_) => {
                if let Some(heard) = self.sources.heard(clip) {
                    let phrases = heard.phrases().iter();
                    spans.extend(phrases.flat_map(|phrase| shown(clip, *phrase)));
                }
            }
            ClipContent::Compound(compound) => {
                let inside = self.in_compound(*compound);
                let phrases = inside.iter();
                spans.extend(
                    phrases.flat_map(|(start, end)| shown(clip, MediaRange::new(*start, *end))),
                );
            }
            ClipContent::Text { .. }
            | ClipContent::Shape(_)
            | ClipContent::Simulation(_)
            | ClipContent::Matter
            | ClipContent::Instrument(_)
            | ClipContent::Adjustment
            | ClipContent::Group { .. }
            | ClipContent::Force => {}
        }
    }

    /// Клип не бывает вложен сам в себя — это держит документ, поэтому спуск заканчивается.
    fn in_compound(&mut self, compound: CompoundId) -> Rc<[Span]> {
        if let Some(known) = self.compounds.get(&compound) {
            return known.clone();
        }
        let plan = self.plan;
        let speech = plan
            .compound(compound)
            .map(|montage| self.in_montage(montage, |_| true))
            .unwrap_or_default();
        let speech: Rc<[Span]> = speech.into();
        self.compounds.insert(compound, speech.clone());
        speech
    }
}

/// Где фраза материала слышна на монтаже. Места за краем клипа и те, где клип тих, выпадают.
fn shown(clip: &PlaybackClip, phrase: MediaRange) -> Vec<Span> {
    let on_timeline = |source| clip.timeline_time_of(to_project_time(source));
    let (one, other) = (on_timeline(phrase.start), on_timeline(phrase.end));
    let timeline = clip.timeline();
    // У обратного хода конец фразы звучит раньше её начала.
    let start = one.min(other).max(timeline.start());
    let end = one.max(other).min(timeline.end());
    if start >= end {
        return Vec::new();
    }
    // Громкость клипа меняется и посреди фразы, поэтому слышимость решается по кускам.
    let length = end.ticks() - start.ticks();
    let seconds = (to_media_time(end).saturating_sub(to_media_time(start))).as_secs_f64();
    let pieces = (seconds / LONGEST_PIECE_SECONDS).ceil().max(2.0) as i64;
    let edge = |index: i64| {
        let passed = i128::from(length) * i128::from(index) / i128::from(pieces);
        Time::from_ticks(start.ticks() + passed as i64)
    };
    let is_audible = |at| clip.loudness_at(clip.local_time(at)) > AUDIBLE_GAIN;
    let mut spans = Vec::new();
    let mut opens_audible = is_audible(start);
    for index in 0..pieces {
        let (from, to) = (edge(index), edge(index + 1));
        let closes_audible = is_audible(to);
        if opens_audible || closes_audible {
            spans.push((to_media_time(from), to_media_time(to)));
        }
        opens_audible = closes_audible;
    }
    merged(&spans, MediaTime::ZERO)
}

/// Соединяет отрезки, между которыми не больше `gap`. Отрезки идут по порядку.
fn merged(spans: &[Span], gap: MediaTime) -> Vec<Span> {
    let mut joined: Vec<Span> = Vec::new();
    for (start, end) in spans {
        match joined.last_mut() {
            Some((_, last)) if *start <= last.saturating_add(gap) => *last = (*last).max(*end),
            _ => joined.push((*start, *end)),
        }
    }
    joined
}

fn curve(speech: &[Span], depth_db: f32) -> GainCurve {
    let [down, wait, up, rest] = [
        FADE_DOWN_SECONDS,
        WAIT_SECONDS,
        FADE_UP_SECONDS,
        SHORTEST_RETURN_SECONDS,
    ]
    .map(MediaTime::from_secs_f64);
    let point = |at, db| GainPoint { at, db };
    let gap = [down, wait, up, rest]
        .into_iter()
        .fold(MediaTime::ZERO, MediaTime::saturating_add);
    let mut points = Vec::new();
    for (start, end) in merged(speech, gap) {
        let quiet_until = end.saturating_add(wait);
        points.extend([
            point(start.saturating_sub(down), 0.0),
            point(start, -depth_db),
            point(quiet_until, -depth_db),
            point(quiet_until.saturating_add(up), 0.0),
        ]);
    }
    GainCurve::new(points)
}
