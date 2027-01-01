//! Правка посреди звучания: клип убрали, сдвинули или поставили прямо под головку.
//!
//! Без перехода волна обрывалась бы на полуслове со щелчком. Поэтому прежний звук стихает с того
//! места, на котором его застали, а новый за то же время нарастает. Доли их всегда дают единицу:
//! клип, разрезанный под головкой, звучит без шва.
use super::{Scene, strip::Strip};
use crate::{
    time::{MediaTime, TICKS_PER_SECOND},
    timeline::{AudioClip, Material},
};
use std::collections::HashMap;

/// Клип таким, каким его слышали до сих пор.
pub(super) struct Heard {
    pub(super) clip: AudioClip,
    /// Отсчёт монтажа, до которого он дозвучал.
    pub(super) until: i64,
}

impl Heard {
    /// Обрывает ли монтаж `scene` этот клип посреди волны на отсчёте `at`. Клип, который кончился
    /// сам или дозвучал до другого места, никто не обрывал.
    pub(super) fn breaks_off(&self, scene: Scene<'_>, height: usize, at: i64) -> bool {
        let mut clips = scene.timeline.audio_clips.iter();
        self.is_sounding(scene, height, at)
            && !clips.any(|clip| clip.id == self.clip.id && self.continues_as(clip, scene, at))
    }

    /// Звучит ли клип на этом отсчёте посреди волны.
    pub(super) fn is_sounding(&self, scene: Scene<'_>, height: usize, at: i64) -> bool {
        let goes_on = self.until == at && scene.samples(self.clip.range).1 > at;
        goes_on && self.clip.height == height
    }

    /// Продолжает ли `next` тот же звук с того же места. Смена дорожки звука не рвёт.
    fn continues_as(&self, next: &AudioClip, scene: Scene<'_>, at: i64) -> bool {
        let (from, to) = scene.samples(next.range);
        let is_there = (from..to).contains(&at) && !next.segment.pace.is_frozen();
        let same_course = self.clip.segment.pace == next.segment.pace
            && self.clip.segment.pitch == next.segment.pitch;
        let moment = |clip: &AudioClip| {
            let inside = at - scene.samples(clip.range).0;
            let inside = MediaTime::from_samples(inside, scene.format.sample_rate);
            clip.segment.source_time(inside).ticks()
        };
        // Край клипа ложится на отсчёты с округлением: разница в один — то же самое место.
        let sample = TICKS_PER_SECOND / i64::from(scene.format.sample_rate.max(1)) + 1;
        let same_place = (moment(&self.clip) - moment(next)).abs() <= sample;
        // Ручку скорости крутят, чтобы сразу услышать новую: там переход только мешал бы.
        is_there && same_material(&self.clip, next) && (same_place || !same_course)
    }
}

fn same_material(one: &AudioClip, other: &AudioClip) -> bool {
    match (&one.segment.material, &other.segment.material) {
        (Material::File(one), Material::File(other)) => one == other,
        // Содержимое составного клипа обновляется на ходу, это всё ещё он.
        (Material::Montage(_), Material::Montage(_)) => true,
        // Звук такого клипа — его граф, и он продолжается сам.
        (Material::Silence, Material::Silence) => true,
        _ => false,
    }
}

/// Как клип вступает в этот кусок.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    /// Он и звучал до этого места.
    Continues,
    /// Со своего начала или после прыжка: до него слышать было нечего.
    Plain,
    /// Его поставили под головку посреди волны.
    MidWave,
}

/// Звук убранного клипа, который ещё стихает.
pub(super) struct Tail {
    pub(super) height: usize,
    /// Отсчёт монтажа, с которого он звучит.
    start: i64,
    sound: Vec<f32>,
}

impl Tail {
    /// `sound` — продолжение клипа с отсчёта `start`; `edge` — за сколько отсчётов он стихает.
    pub(super) fn new(
        height: usize,
        start: i64,
        mut sound: Vec<f32>,
        channels: usize,
        edge: usize,
    ) -> Self {
        for (index, frame) in sound.chunks_mut(channels).enumerate() {
            let left = 1.0 - share(index as i64, edge);
            frame.iter_mut().for_each(|sample| *sample *= left);
        }
        Self {
            height,
            start,
            sound,
        }
    }

    pub(super) fn end(&self, channels: usize) -> i64 {
        self.start + (self.sound.len() / channels) as i64
    }

    /// Прибавляет ту часть хвоста, что попала в кусок с отсчёта `start`.
    pub(super) fn add(&self, start: i64, channels: usize, target: &mut [f32]) {
        let skip = |frames: i64| usize::try_from(frames).unwrap_or(0) * channels;
        let target = target.iter_mut().skip(skip(self.start - start));
        let sound = self.sound.iter().skip(skip(start - self.start));
        for (sum, sample) in target.zip(sound) {
            *sum += sample;
        }
    }
}

/// Какая доля нового звука уже слышна на отсчёте `passed` от начала перехода.
pub(super) fn share(passed: i64, edge: usize) -> f32 {
    ((passed + 1) as f32 / edge.max(1) as f32).clamp(0.0, 1.0)
}

/// Докуда стопка прочитана. По этому видно, что клип появился прямо под головкой, а не чтение
/// пришло к нему прыжком.
#[derive(Default)]
pub(super) struct Reach {
    /// Конец последнего куска и высота, ниже которой его собирал слой со своей стопкой.
    piece: Option<(i64, usize)>,
    /// Докуда прочитаны дорожки: эффектам нужен звук вперёд, поэтому у каждой своё место.
    tracks: HashMap<usize, Track>,
}

enum Track {
    ReadUntil(i64),
    /// Дорожка молчала, и её не читали: нарастать ей поможет её же полоса.
    Skipped,
}

impl Reach {
    /// Прыгнули ли с прочитанного места: следующий кусок начнётся на отсчёте `at`.
    pub(super) fn is_left_for(&self, at: i64) -> bool {
        self.piece.is_some_and(|(until, _)| until != at)
    }

    /// Читали ли дорожку подряд до отсчёта `at`.
    pub(super) fn leads_to(&self, height: usize, at: i64) -> bool {
        match self.tracks.get(&height) {
            Some(Track::ReadUntil(until)) => *until == at,
            Some(Track::Skipped) => false,
            // Дорожки в монтаже ещё не было: до этого места на ней стояла тишина.
            None => self
                .piece
                .is_some_and(|(until, floor)| until == at && height >= floor),
        }
    }

    pub(super) fn read_track(&mut self, height: usize, until: i64) {
        self.tracks.insert(height, Track::ReadUntil(until));
    }

    pub(super) fn skip_track(&mut self, height: usize) {
        self.tracks.insert(height, Track::Skipped);
    }

    /// Кусок собран: дорожки, которых в нём не было, забыты.
    pub(super) fn finish_piece(
        &mut self,
        until: i64,
        floor: usize,
        strips: &HashMap<usize, Strip>,
    ) {
        self.piece = Some((until, floor));
        self.tracks
            .retain(|height, _| *height < floor || strips.contains_key(height));
    }
}
