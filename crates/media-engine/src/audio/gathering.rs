//! Блоки графов всех дорожек и клипов — в одну отправку.
//!
//! Обычно собирать их нарочно незачем: граф работает на несколько блоков вперёд, и ответ, который ему нужен сейчас, уехал
//! ещё с прошлым куском. Но в начале звучания, после прыжка и на длинном куске ответ нужен тут же. Если бы дорожки
//! читались по одной, каждая отправляла бы своё и ждала. Поэтому сначала вход получают все графы разом, пока не упрутся
//! в общую отправку, потом она уходит, и так до готового куска.
use super::{
    Faults, Scene, Stack,
    effects::{EffectRun, Fed, PORTION, Request},
    on_card::Departure,
};
use crate::{
    error::Result,
    time::MediaTime,
    timeline::{AudioClip, AudioEffect, AudioTrack, Effects},
};
use std::collections::BTreeSet;

/// Кусок звука одной высоты.
#[derive(Clone, Copy)]
struct Piece {
    height: usize,
    start: i64,
    frames: usize,
}

impl Stack {
    /// Подаёт вход графам дорожек `heights` на кусок в `frames` отсчётов с отсчёта `start`. Самих отсчётов не отдаёт:
    /// дорожки потом читаются как обычно и находят их готовыми.
    pub(super) fn gather(
        &mut self,
        scene: Scene<'_>,
        heights: &BTreeSet<usize>,
        (start, frames): (i64, usize),
        faults: &mut Faults,
    ) {
        let pieces = heights.iter().map(|height| Piece {
            height: *height,
            start,
            frames,
        });
        let pieces: Vec<Piece> = pieces
            .filter(|piece| has_graphs(scene, piece.height))
            .collect();
        loop {
            let mut needs_departure = false;
            for piece in &pieces {
                needs_departure |= self.gather_track(scene, *piece, faults);
            }
            // Уехать сейчас нельзя: дальше каждый граф ждёт или опаздывает сам, по своим срокам.
            if !needs_departure || scene.listener.convoy.depart_early() != Departure::Left {
                return;
            }
        }
    }

    /// Отвечает, нужна ли дорожке отправка, чтобы продолжить.
    fn gather_track(&mut self, scene: Scene<'_>, piece: Piece, faults: &mut Faults) -> bool {
        let track = scene.track(piece.height);
        if track.is_some_and(|track| track.gain == 0.0) {
            // Молчащую дорожку не читают, а ту, что стихает прямо сейчас, прочтут как обычно.
            return false;
        }
        let at = MediaTime::from_samples(piece.start, scene.format.sample_rate);
        let affected =
            track.filter(|track| !track.effects.at(at).is_empty() && !faults.is_broken(track.id));
        let Some(track) = affected else {
            return self.gather_clips(scene, piece, faults);
        };
        // На время чтения эффекты забираем: внутри читаются клипы этой же стопки.
        let mut run = self.track_effects.remove(&track.id).unwrap_or_default();
        match self.feed_track(scene, (track, &mut run), piece, faults) {
            Ok(needs_departure) => {
                self.track_effects.insert(track.id, run);
                needs_departure
            }
            Err(error) => {
                faults.record(track.id, error);
                false
            }
        }
    }

    fn feed_track(
        &mut self,
        scene: Scene<'_>,
        (track, run): (&AudioTrack, &mut EffectRun),
        piece: Piece,
        faults: &mut Faults,
    ) -> Result<bool> {
        let request = Request {
            format: scene.format,
            listener: scene.listener,
            effects: &track.effects,
            origin: MediaTime::ZERO,
            start: piece.start,
            length: piece.frames * scene.channels(),
        };
        // Сначала вход нужен графам клипов: дорожка читает только то, что у них уже готово.
        let mut ready_until = i64::MIN;
        loop {
            let fed = run.feed(&request, ready_until, |at, portion| {
                self.add_clips(scene, piece.height, at, portion, faults);
                Ok(())
            })?;
            let from = match fed {
                Fed::Enough => return Ok(false),
                Fed::NeedsDeparture => return Ok(true),
                Fed::NeedsEntry { from } => from,
            };
            let clips = Piece {
                start: from,
                frames: piece.frames.max(PORTION),
                ..piece
            };
            if self.gather_clips(scene, clips, faults) {
                return Ok(true);
            }
            ready_until = from + clips.frames as i64;
        }
    }

    /// Подаёт вход графам клипов одной дорожки.
    fn gather_clips(&mut self, scene: Scene<'_>, piece: Piece, faults: &mut Faults) -> bool {
        let end = piece.start + piece.frames as i64;
        let clips = scene.timeline.audio_clips.iter().filter(|clip| {
            let (from, to) = scene.samples(clip.range);
            clip.height == piece.height
                && to > piece.start
                && from < end
                && !clip.segment.pace.is_frozen()
                && holds_graph(&clip.effects, clip.range.start)
        });
        let clips: Vec<&AudioClip> = clips.collect();
        if clips.is_empty() {
            return false;
        }
        // Клип, который правка обрывает здесь, дочитывают прежним, пока его читатель не перенял новое.
        self.cut_off(scene, piece.height, piece.start, faults);
        let mut needs_departure = false;
        for clip in clips {
            let open = self.clips.get(&clip.id);
            // Читателя, который клипу больше не годится, сменят при чтении: только там знают, с чего клип продолжить.
            let is_replaced = open.is_some_and(|open| !open.accepts(clip, scene.format));
            if is_replaced || faults.is_broken(clip.id) {
                continue;
            }
            match self.feed_clip(scene, clip, piece.start..end) {
                Ok(fed) => needs_departure |= fed == Fed::NeedsDeparture,
                Err(error) => faults.record(clip.id, error),
            }
        }
        needs_departure
    }

    fn feed_clip(
        &mut self,
        scene: Scene<'_>,
        clip: &AudioClip,
        places: std::ops::Range<i64>,
    ) -> Result<Fed> {
        // Чтение файла и эффекты до графа считаются здесь, а не там, где клип сводят: это тоже время клипа.
        let _story = scene.listener.work.enter_clip(clip.id);
        let (from, to) = scene.samples(clip.range);
        let first = places.start.max(from);
        let frames = (places.end.min(to) - first) as usize;
        let open = self.open_clip(scene, clip)?;
        open.feed(clip, first - from, frames * scene.channels())
    }
}

/// Есть ли графы на дорожке или на её клипах.
fn has_graphs(scene: Scene<'_>, height: usize) -> bool {
    let track = scene.track(height);
    let mut clips = scene.timeline.audio_clips.iter();
    track.is_some_and(|track| holds_graph(&track.effects, MediaTime::ZERO))
        || clips.any(|clip| clip.height == height && holds_graph(&clip.effects, clip.range.start))
}

/// Есть ли среди эффектов граф. Набор эффектов от момента не зависит, поэтому годится любой.
fn holds_graph(effects: &Effects<AudioEffect>, at: MediaTime) -> bool {
    let effects = effects.at(at);
    effects
        .iter()
        .any(|effect| matches!(effect, AudioEffect::Graph(_)))
}
