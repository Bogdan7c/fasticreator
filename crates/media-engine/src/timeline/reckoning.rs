//! Расчёт, который идёт шаг за шагом, пока монтаж уже показывают: например, падение предметов.
//!
//! Отсюда узнают, на какое время какого расчёта опирается отрезок монтажа. Спрашивают об этом и те, кто ждёт кадр, и те, кто решает,
//! верить ли готовому ролику, поэтому ответ один на всех: содержимое составного клипа видно не целиком, а тем куском, который ему
//! оставили обрезка, скорость и переходы.
use super::{
    AudioEffect, AudioFormat, Effects, LayerMatte, Material, MediaSegment, Plate, Timeline,
    VisualClip, VisualContent, VisualTrack,
    shots::{Shot, Shots},
};
use crate::{
    stacks::Absent,
    time::{Frames, MediaRange, MediaTime},
};
use std::{collections::HashMap, fmt::Debug, sync::Arc};

/// Докуда дошёл расчёт. Отвечает сразу: спрашивающий как раз и решает, стоит ли ждать.
pub trait Reckoning: Debug + Send + Sync {
    fn is_done_until(&self, at: MediaTime) -> bool;

    /// Номер сбоя, из-за которого в это время верить расчёту нельзя. `None` — верить можно или ответа ещё ждут.
    fn broken_within(&self, _: MediaRange) -> Option<u64> {
        None
    }

    /// Сколько раз его начинали заново. Кадры, нарисованные по обе стороны от этого, вместе не складывают: падение в них могло быть разным.
    fn recounted(&self) -> u64 {
        0
    }

    /// Без чего он вышел не таким, каким будет: силуэт, о который стукаются, ещё вырезают. Появится недостающее — расчёт станет другим, поэтому ни в файл, ни в готовые кадры такой не кладут.
    fn absent(&self) -> &[Absent] {
        &[]
    }

    /// Сверяет до конца то, что он взял готовым, пока `go_on` отвечает «да». `false` — оно подвело, и монтаж собирают снова.
    fn is_source_whole(&self, _go_on: &dyn Fn() -> bool) -> bool {
        true
    }
}

/// Сколько слышен ответ на удар. Длительность ноты бывает задана в долях, и при другом темпе она длится иначе, поэтому одним числом здесь не
/// обойтись.
pub trait Ringing: Debug + Send + Sync {
    /// Самый ранний удар, ответ на который ещё слышен в момент `at`.
    fn earliest_heard_at(&self, at: MediaTime) -> MediaTime;
}

/// Звучит всегда одинаково долго.
#[derive(Clone, Copy, Debug)]
pub struct RingsFor(pub MediaTime);

impl Ringing for RingsFor {
    fn earliest_heard_at(&self, at: MediaTime) -> MediaTime {
        at.saturating_sub(self.0)
    }
}

/// Звук, который рождается ударами: стук самого предмета или ответ инструмента. Удара, которого не посчитали, в `audio_clips` нет, и по ним
/// пропажу не узнать.
#[derive(Clone, Debug)]
pub struct Echo {
    /// Высота, на которой он звучит: по ней находят дорожку и слои, через которые он проходит.
    pub height: usize,
    /// Кто считает удары.
    pub reckoning: Arc<dyn Reckoning>,
    /// Когда удары, на которые здесь отвечают, случаются.
    pub strikes: MediaRange,
    /// Сколько после удара слышен ответ.
    pub rings: Arc<dyn Ringing>,
    /// Дальше этих краёв ответа не слышно вовсе: клип инструмента уже погас.
    pub heard: MediaRange,
}

/// Расчёт, без которого отрезок монтажа вышел бы другим.
#[derive(Clone, Debug)]
pub struct Leaning {
    reckoning: Arc<dyn Reckoning>,
    /// Какие его куски нужны. Время — того монтажа, где расчёт идёт.
    pieces: Vec<MediaRange>,
    /// От начала первого куска до конца последнего.
    whole: MediaRange,
}

impl Leaning {
    pub fn pieces(&self) -> &[MediaRange] {
        &self.pieces
    }

    /// Номер сбоя, который испортил нужное. Кусков бывают тысячи, а целый расчёт отвечает с одного вопроса.
    pub fn broken(&self) -> Option<u64> {
        self.reckoning.broken_within(self.whole)?;
        let mut pieces = self.pieces.iter();
        pieces.find_map(|piece| self.reckoning.broken_within(*piece))
    }

    /// См. [`Reckoning::recounted`].
    pub fn recounted(&self) -> u64 {
        self.reckoning.recounted()
    }

    /// См. [`Reckoning::absent`].
    pub fn absent(&self) -> &[Absent] {
        self.reckoning.absent()
    }

    /// См. [`Reckoning::is_source_whole`].
    pub fn is_source_whole(&self, go_on: &dyn Fn() -> bool) -> bool {
        self.reckoning.is_source_whole(go_on)
    }

    /// Дошёл ли расчёт до всего нужного. Сорвавшийся дальше не пойдёт, и ждать от него нечего.
    pub fn is_done(&self) -> bool {
        self.is_done_until(self.whole.end)
    }

    /// Дошёл ли он до этого времени или до конца нужного. По этому видно, что долгий расчёт идёт, а не завис.
    pub fn is_done_until(&self, at: MediaTime) -> bool {
        self.reckoning.is_done_until(at.min(self.whole.end))
    }
}

/// Найденные расчёты. Тысяча тел одного мира — это один расчёт, и спрашивать его надо один раз.
#[derive(Default)]
struct Found {
    all: Vec<Leaning>,
    places: HashMap<*const (), usize>,
    /// Куски ближе этого друг к другу — один кусок: рисуют кадрами, и у соседних клипов между ними всегда щель.
    gap: MediaTime,
}

impl Found {
    fn with_gaps_of(gap: MediaTime) -> Self {
        Self {
            gap,
            ..Self::default()
        }
    }

    fn add(&mut self, reckoning: &Arc<dyn Reckoning>, within: MediaRange) {
        let place = self.places.entry(Arc::as_ptr(reckoning).cast());
        let place = *place.or_insert_with(|| {
            self.all.push(Leaning {
                reckoning: reckoning.clone(),
                pieces: Vec::new(),
                whole: within,
            });
            self.all.len() - 1
        });
        let known = &mut self.all[place];
        known.whole = known.whole.joined_with(within);
        // Соседи по дорожке чаще всего стоят подряд, а в одном кадре у всех и отрезок один.
        match known.pieces.last_mut() {
            Some(last)
                if last.end.saturating_add(self.gap) >= within.start
                    && within.end.saturating_add(self.gap) >= last.start =>
            {
                *last = last.joined_with(within);
            }
            _ => known.pieces.push(within),
        }
    }
}

impl Timeline {
    /// Хватит ли посчитанного, чтобы нарисовать эти кадры. О прошлом не спрашивают: кадру всё равно, что было до него, и ответ стоит
    /// одинаково в любом месте монтажа.
    pub fn is_known_for(&self, frames: &Frames) -> bool {
        self.picture_leans_on(frames).iter().all(Leaning::is_done)
    }

    /// На какие расчёты опирается картинка этих кадров.
    pub fn picture_leans_on(&self, frames: &Frames) -> Vec<Leaning> {
        self.picture_from(0, frames)
    }

    /// То же для дорожек не ниже `lowest`: те, что под ними, взяты готовыми, и расчёт им уже не нужен.
    pub(crate) fn picture_from(&self, lowest: usize, frames: &Frames) -> Vec<Leaning> {
        let frame = self.frame_rate.frame_start(1);
        let mut found = Found::with_gaps_of(frame);
        let shot = |number| Shot {
            at: frames.moment(number),
            frame,
        };
        if let Some(shots) = Shots::of(frames.numbers(), &shot) {
            for track in self.visual_tracks.iter().skip(lowest) {
                track.add_pictures(&shots, &mut found);
            }
        }
        found.all
    }

    /// На какие расчёты опирается звук отрезка `span`. Предмет ударился раньше, а звон ещё слышен, поэтому и время здесь бывает раньше.
    pub fn sound_leans_on(&self, span: MediaRange) -> Vec<Leaning> {
        let mut found = Found::default();
        self.add_sounds(span, &mut found);
        found.all
    }

    fn add_pictures(&self, shots: &Shots<'_>, found: &mut Found) {
        for track in &self.visual_tracks {
            track.add_pictures(shots, found);
        }
    }

    fn add_sounds(&self, span: MediaRange, found: &mut Found) {
        for echo in &self.echoes {
            let Some(rings) = self.rings_through(echo.height) else {
                continue;
            };
            let within = MediaRange::new(span.start.saturating_sub(rings), span.end);
            if !echo.heard.intersects(within) {
                continue;
            }
            // Раньше первого удара искать нечего, а эхо бывает и бесконечным.
            let since = within.start.max(echo.strikes.start);
            let since = echo.rings.earliest_heard_at(since);
            let heard = MediaRange::new(since, span.end);
            if let Some(within) = echo.strikes.common_with(heard) {
                found.add(&echo.reckoning, within);
            }
        }
        for clip in &self.audio_clips {
            let Material::Montage(inner) = &clip.segment.material else {
                continue;
            };
            let Some(rings) = self.rings_through(clip.height) else {
                continue;
            };
            let rings = rings.saturating_add(clip.tail);
            let heard = MediaRange::new(span.start.saturating_sub(rings), span.end);
            let Some(heard) = clip.range.common_with(heard) else {
                continue;
            };
            let within = clip.segment.moments_of(clip.range.start, heard);
            if let Some(within) = within.common_with(inner.whole()) {
                inner.add_sounds(within, found);
            }
        }
    }

    /// Сколько звук с этой высоты ещё слышен после эффектов своей дорожки и слоёв над ней. `None` — дорожка молчит.
    fn rings_through(&self, height: usize) -> Option<MediaTime> {
        if !self.is_heard_at(height) {
            return None;
        }
        let mut tracks = self.audio_tracks.iter();
        let track = tracks.find(|track| track.height == height);
        let layers = self.audio_layers.iter();
        let layers = layers.filter(|layer| layer.height > height);
        let effects = track.map(|track| &track.effects).into_iter();
        let effects = effects.chain(layers.map(|layer| &layer.effects));
        let tails = effects.map(|effects| rings_after(effects, self.audio));
        Some(tails.fold(MediaTime::ZERO, MediaTime::saturating_add))
    }

    fn whole(&self) -> MediaRange {
        MediaRange::new(MediaTime::ZERO, self.duration)
    }
}

impl VisualTrack {
    fn add_pictures(&self, shots: &Shots<'_>, found: &mut Found) {
        for (clip, seen) in self.leaning_within(shots.span()) {
            if let Some(shots) = shots.within(seen) {
                clip.add_pictures(&shots, found);
            }
        }
    }
}

impl VisualClip {
    /// `shots` — миги, в которые клип видно.
    fn add_pictures(&self, shots: &Shots<'_>, found: &mut Found) {
        let ends = shots.ends();
        let [first, last] = ends.map(|shot| self.exposed(shot));
        let mut needed = first.joined_with(last);
        if let VisualContent::Dust(dust) = &self.content {
            // Облако помнит всё с первой частицы: обо что они бились и откуда вылетели. Считают его по шагам, и между кадрами тоже.
            needed.start = needed.start.min(self.range.start);
            let [_, Shot { frame, .. }] = ends;
            let every = |tick| Shot {
                at: MediaTime::from_ticks(tick),
                frame,
            };
            let all = needed.start.ticks()..needed.end.ticks();
            if let Some(all) = Shots::of(all, &every) {
                for track in dust.neighbours().all() {
                    track.add_pictures(&all, found);
                }
            }
        }
        if let Some(own) = &self.reckoning {
            found.add(own, needed);
        }
        let masks = self.matte.iter();
        for track in masks.flat_map(|matte: &Arc<LayerMatte>| &matte.tracks) {
            track.add_pictures(shots, found);
        }
        let (VisualContent::Media(segment) | VisualContent::Plate(Plate { segment, .. })) =
            &self.content
        else {
            return;
        };
        if let Material::Montage(inner) = &segment.material {
            shots.each_inside(self, (segment, inner), &mut |shots| {
                inner.add_pictures(shots, found);
            });
        }
    }

    /// Нарисовали ли клип не там, потому что его расчёт сорвался. Спрашивают после рисования: позу ждут, и сорваться расчёт мог как раз тогда.
    pub(crate) fn is_torn(&self, shot: Shot) -> bool {
        let own = self.reckoning.as_ref();
        own.is_some_and(|own| own.broken_within(self.exposed(shot)).is_some())
    }
}

impl MediaSegment {
    /// Моменты материала, которые клип с началом `start` показывает в отрезке `seen`. Скорость клипа меняется, но идёт он всегда в одну
    /// сторону, а стоп-кадр занимает один момент.
    fn moments_of(&self, start: MediaTime, seen: MediaRange) -> MediaRange {
        let last = seen.end.saturating_sub(MediaTime::from_ticks(1));
        let ends = [seen.start, last].map(|at| self.source_time(at.saturating_sub(start)));
        at_least_a_moment(ends[0].min(ends[1]), ends[0].max(ends[1]))
    }
}

/// Сколько эффекты звучат после конца входа. Эхо, которое не кончается само, слышно до конца монтажа.
fn rings_after(effects: &Effects<AudioEffect>, format: AudioFormat) -> MediaTime {
    let tail_of = |effect: &AudioEffect| match effect {
        // Граф, которому не подошёл формат, не играет вовсе.
        AudioEffect::Graph(graph) => graph.timing(format).map_or(MediaTime::ZERO, |timing| {
            let frames = timing.tail.frames();
            let frames = frames.and_then(|frames| i64::try_from(frames).ok());
            frames.map_or(MediaTime::MAX, |frames| {
                MediaTime::from_samples(frames, format.sample_rate)
            })
        }),
        _ => MediaTime::ZERO,
    };
    let effects = effects.at(MediaTime::ZERO);
    let tails = effects.iter().map(tail_of);
    tails.fold(MediaTime::ZERO, MediaTime::saturating_add)
}

/// Отрезок, в который попадают оба момента.
const fn at_least_a_moment(first: MediaTime, last: MediaTime) -> MediaRange {
    MediaRange::new(first, last.saturating_add(MediaTime::from_ticks(1)))
}

#[cfg(test)]
#[path = "reckoning_tests.rs"]
mod tests;
