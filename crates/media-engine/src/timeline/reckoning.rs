//! Расчёт, который идёт шаг за шагом, пока монтаж уже показывают: например, падение предметов.
//!
//! Отсюда узнают, на какое время какого расчёта опирается отрезок монтажа. Спрашивают об этом и те, кто ждёт кадр, и те, кто решает,
//! верить ли готовому ролику, поэтому ответ один на всех: содержимое составного клипа видно не целиком, а тем куском, который ему
//! оставили обрезка, скорость и переходы.
use super::{
    AfterEnd, AudioEffect, AudioFormat, Effects, LayerMatte, Material, MediaSegment, Plate,
    Timeline, VisualClip, VisualContent, VisualTrack,
};
use crate::time::{MediaRange, MediaTime};
use std::{collections::HashMap, fmt::Debug, sync::Arc};

/// Докуда дошёл расчёт. Отвечает сразу: спрашивающий как раз и решает, стоит ли ждать.
pub trait Reckoning: Debug + Send + Sync {
    fn is_done_until(&self, at: MediaTime) -> bool;

    /// Номер сбоя, из-за которого в это время верить расчёту нельзя. `None` — верить можно или ответа ещё ждут.
    fn broken_within(&self, _: MediaRange) -> Option<u64> {
        None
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

    fn is_done(&self) -> bool {
        self.reckoning.is_done_until(self.whole.end)
    }
}

/// Найденные расчёты. Тысяча тел одного мира — это один расчёт, и спрашивать его надо один раз.
#[derive(Default)]
struct Found {
    all: Vec<Leaning>,
    places: HashMap<*const (), usize>,
}

impl Found {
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
            Some(last) if last.end >= within.start && within.end >= last.start => {
                *last = last.joined_with(within);
            }
            _ => known.pieces.push(within),
        }
    }
}

impl Timeline {
    /// Известно ли всё, что рисуется до момента `at`.
    pub fn is_known_until(&self, at: MediaTime) -> bool {
        let shown = MediaRange::new(MediaTime::ZERO, at);
        self.picture_leans_on(shown).iter().all(Leaning::is_done)
    }

    /// На какие расчёты опирается картинка отрезка `span`.
    pub fn picture_leans_on(&self, span: MediaRange) -> Vec<Leaning> {
        self.picture_from(0, span)
    }

    /// То же для дорожек не ниже `lowest`: те, что под ними, взяты готовыми, и расчёт им уже не нужен.
    pub(crate) fn picture_from(&self, lowest: usize, span: MediaRange) -> Vec<Leaning> {
        let mut found = Found::default();
        if span.start >= span.end {
            return found.all;
        }
        let span = self.drawn_within(span);
        let frame = self.frame_rate.frame_start(1);
        for track in self.visual_tracks.iter().skip(lowest) {
            track.add_pictures(span, frame, &mut found);
        }
        found.all
    }

    /// Отрезок без хвоста после последнего кадра. Кадр рисуют по одному моменту, и сбой между этим моментом и концом отрезка ему не помеха.
    fn drawn_within(&self, span: MediaRange) -> MediaRange {
        let rate = self.frame_rate;
        let last = span.end.saturating_sub(MediaTime::from_ticks(1));
        // Экспорт отсчитывает кадры от начала отрезка, а окно — от начала монтажа. Верят тому, чей последний кадр позже.
        let inside = rate.frame_index(last.saturating_sub(span.start));
        let by_film = span.start.saturating_add(rate.frame_start(inside));
        let by_montage = rate.frame_start(rate.frame_index(last));
        at_least_a_moment(span.start, by_film.max(by_montage))
    }

    /// На какие расчёты опирается звук отрезка `span`. Предмет ударился раньше, а звон ещё слышен, поэтому и время здесь бывает раньше.
    pub fn sound_leans_on(&self, span: MediaRange) -> Vec<Leaning> {
        let mut found = Found::default();
        self.add_sounds(span, &mut found);
        found.all
    }

    /// `frame` — сколько времени этого монтажа проходит за один показанный кадр.
    fn add_pictures(&self, span: MediaRange, frame: MediaTime, found: &mut Found) {
        for track in &self.visual_tracks {
            track.add_pictures(span, frame, found);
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

    /// Какое время этого монтажа видно снаружи, пока клип `outer` показывает его в отрезке `seen`. `None` — монтаж там уже кончился.
    pub(super) fn shown_through(
        &self,
        (outer, segment): (&VisualClip, &MediaSegment),
        seen: MediaRange,
    ) -> Option<MediaRange> {
        let sides = [
            (MediaRange::new(MediaTime::ZERO, outer.range.start), false),
            (outer.range, true),
            (MediaRange::new(outer.range.end, MediaTime::MAX), false),
        ];
        let shown = sides.into_iter().filter_map(|(side, is_within)| {
            let own = segment.moments_of(outer.range.start, side.common_with(seen)?);
            if is_within && self.after_end == AfterEnd::Empty {
                return own.common_with(self.whole());
            }
            // Дальше края стоит крайний кадр.
            let last = own.end.saturating_sub(MediaTime::from_ticks(1));
            let [first, last] = [own.start, last].map(|at| self.shown_moment(at, is_within));
            Some(at_least_a_moment(first, last))
        });
        shown.reduce(MediaRange::joined_with)
    }
}

impl VisualTrack {
    fn add_pictures(&self, span: MediaRange, frame: MediaTime, found: &mut Found) {
        for (clip, seen) in self.leaning_within(span) {
            clip.add_pictures(seen, frame, found);
        }
    }
}

impl VisualClip {
    /// `seen` — когда клип видно.
    fn add_pictures(&self, seen: MediaRange, frame: MediaTime, found: &mut Found) {
        // Затвор открыт и до кадра, и после него.
        let open = self.shutter.map_or(0.0, |own| own.share.max(0.0) / 2.0);
        let open = MediaTime::from_ticks((frame.ticks() as f64 * open).round() as i64);
        let mut needed = MediaRange::new(
            seen.start.saturating_sub(open).max(MediaTime::ZERO),
            seen.end.saturating_add(open),
        );
        if let VisualContent::Dust(dust) = &self.content {
            // Облако помнит всё с первой частицы: обо что они бились и откуда вылетели.
            needed.start = needed.start.min(self.range.start);
            for track in dust.neighbours().all() {
                track.add_pictures(needed, frame, found);
            }
        }
        if let Some(own) = &self.reckoning {
            found.add(own, needed);
        }
        let masks = self.matte.iter();
        for track in masks.flat_map(|matte: &Arc<LayerMatte>| &matte.tracks) {
            track.add_pictures(needed, frame, found);
        }
        let (VisualContent::Media(segment) | VisualContent::Plate(Plate { segment, .. })) =
            &self.content
        else {
            return;
        };
        if let Material::Montage(inner) = &segment.material
            && let Some(within) = inner.shown_through((self, segment), needed)
        {
            let offset = seen.start.saturating_sub(self.range.start);
            let usual = inner.frame_rate.frame_start(1);
            inner.add_pictures(within, segment.frame_inside(offset, frame, usual), found);
        }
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
