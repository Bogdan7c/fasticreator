//! Общий звук таймлайна. Один микшер работает и для динамиков, и для экспорта.
use crate::{
    cleaning::{Entrance, OpenVoice},
    decode::{
        audio::{AudioReader, AudioShape},
        stretch::StretchedSound,
    },
    error::{EngineError, Result},
    render::LayerIssue,
    time::{MediaRange, MediaTime},
    timeline::{
        AudioClip, AudioFormat, AudioTrack, Material, MediaSegment, Pace, Pitch, PlaybackSpeed,
        StyleSource, Timeline,
    },
};
use effects::{EffectRun, Request};
use handover::{Entry, Heard, Reach, Tail};
use layers::{Ceiling, OpenLayer};
use master::Master;
use nested::Desk;
use ramp::RAMP;
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::Arc,
};
use strip::Strip;

mod card_report;
mod effects;
#[cfg(test)]
pub(crate) mod golden;
mod handover;
mod layers;
mod levels;
mod limiter;
mod loudness;
mod master;
mod nested;
mod ramp;
mod soft_edge;
mod strip;
mod true_peak;

pub use card_report::{CardReport, PlayedRun};
pub use levels::{Loudness, Peaks, SoundLevels, TrackLevel};
pub(crate) use loudness::KWeighting;
pub use loudness::LoudnessMeter;
pub use soft_edge::SoftEdge;

/// Как часто пересчитывать громкость по ключевым кадрам, в отсчётах (около 1,3 мс).
const GAIN_STEP: usize = 64;
/// Насколько впереди клип остаётся открытым, если чтение ушло от него назад. Обратный ход читает
/// звук кусками по полсекунды: дальше этого клип в ближайшем куске не понадобится. Настройкой не
/// делаем: от числа зависит только, сколько раз откроют один и тот же файл.
const KEPT_AHEAD: MediaTime = MediaTime::from_ticks(crate::time::TICKS_PER_SECOND / 2);

/// Что именно читает открытый клип.
enum OpenMaterial {
    File(PathBuf),
    /// Файл, голос которого очищают от шума.
    Voice(OpenVoice),
    Montage(Desk),
}

impl OpenMaterial {
    /// `before` — чем этот клип читался до сих пор.
    fn new(clip: &AudioClip, before: Option<&Self>) -> Self {
        match (&clip.segment.material, &clip.cleaning) {
            (Material::File(path), None) => Self::File(path.clone()),
            (Material::File(path), Some(cleaning)) => {
                let is_heard = matches!(before, Some(Self::File(open)) if open == path);
                let entrance = if is_heard {
                    Entrance::OverOriginal
                } else {
                    Entrance::Settled
                };
                Self::Voice(OpenVoice::new(cleaning, entrance))
            }
            (Material::Montage(timeline), _) => Self::Montage(Desk::new(timeline.clone())),
        }
    }

    /// Годится ли читатель для материала этого клипа.
    fn accepts(&self, clip: &AudioClip) -> bool {
        match (self, &clip.segment.material) {
            (Self::File(open), Material::File(path)) => open == path && clip.cleaning.is_none(),
            // Выключенную очистку читатель доводит до нуля сам: открывать файл заново незачем.
            (Self::Voice(open), Material::File(path)) => match &clip.cleaning {
                Some(cleaning) => open.accepts(&cleaning.voice),
                None => open.source() == path.as_path(),
            },
            // Содержимое составного клипа обновляется на ходу, см. [`Self::refresh`].
            (Self::Montage(_), Material::Montage(_)) => true,
            _ => false,
        }
    }

    /// Отдаёт читателю свежие настройки и содержимое. Отвечает, надо ли читать место заново.
    fn refresh(&self, clip: &AudioClip) -> bool {
        match (self, &clip.segment.material) {
            (Self::Voice(open), _) => {
                open.follow(clip.cleaning.as_ref());
                false
            }
            (Self::Montage(desk), Material::Montage(timeline)) => desk.show(timeline),
            _ => false,
        }
    }

    fn reader(&self, shape: AudioShape) -> Result<AudioReader> {
        match self {
            Self::File(path) => AudioReader::open(path, shape),
            Self::Voice(open) => Ok(AudioReader::over(open.sound()?, shape)),
            Self::Montage(desk) => {
                let sound = desk.sound(shape.format);
                Ok(AudioReader::over(sound, shape))
            }
        }
    }
}

/// Чем читается ход клипа по материалу.
enum Voice {
    /// Одна скорость на весь клип, высота прежняя: темп меняет FFmpeg.
    Steady(AudioReader),
    /// Скорость меняется по ходу или ведёт за собой высоту.
    Stretched(StretchedSound),
}

/// По чему видно, что открытый читатель годится: остальное он узнаёт при каждом чтении.
#[derive(Clone, PartialEq)]
struct VoiceKind {
    /// С какой скоростью читается сам материал.
    shape: AudioShape,
    stretched: bool,
}

impl VoiceKind {
    fn of(segment: &MediaSegment, format: AudioFormat) -> Self {
        let (speed, stretched) = match &segment.pace {
            Pace::Steady(speed) if segment.pitch == Pitch::Keep => (*speed, false),
            // Обычной скорости менять нечего, как высоту ни держи.
            Pace::Steady(speed) if speed.as_f64().abs() == 1.0 => (*speed, false),
            pace => {
                let numerator = if pace.is_backward() { -1 } else { 1 };
                let plain = PlaybackSpeed {
                    numerator,
                    denominator: 1,
                };
                (plain, true)
            }
        };
        Self {
            shape: AudioShape { format, speed },
            stretched,
        }
    }
}

struct OpenClip {
    material: OpenMaterial,
    kind: VoiceKind,
    /// Место и ход, для которых читатель стоит там, где стоит.
    source_start: MediaTime,
    pace: Pace,
    pitch: Pitch,
    voice: Voice,
    /// Отсчёт клипа, который читатель отдаст следующим.
    next_sample: i64,
    effects: EffectRun,
    /// Каким клип слышали в прошлый раз.
    heard: Option<Heard>,
    /// Отсчёт монтажа, на котором клип зазвучал посреди волны; пока он нарастает.
    arrived: Option<i64>,
}

impl OpenClip {
    /// Запоминает кусок до отсчёта монтажа `end` и отвечает прежней громкостью, если её сменили
    /// прямо во время звучания: от неё нужно перейти плавно. После прыжка переходить не от чего.
    fn replaced_style(
        &mut self,
        clip: &AudioClip,
        start: i64,
        end: i64,
    ) -> Option<Arc<dyn StyleSource>> {
        let now = Heard {
            clip: clip.clone(),
            until: end,
        };
        let before = self.heard.replace(now)?;
        let (old, new) = (before.clip.style, &clip.style);
        let is_same = std::ptr::addr_eq(Arc::as_ptr(&old), Arc::as_ptr(new));
        (before.until == start && !is_same).then_some(old)
    }

    /// Дозвучал ли клип до одного из этих отсчётов.
    fn is_heard_within(&self, places: std::ops::Range<i64>) -> bool {
        let heard = self.heard.as_ref();
        heard.is_some_and(|heard| places.contains(&heard.until))
    }

    /// Читает исходный звук клипа с отсчёта `at`; за концом файла — тишина.
    fn read_source(
        voice: &mut Voice,
        format: AudioFormat,
        next_sample: &mut i64,
        clip: &AudioClip,
        at: i64,
        target: &mut [f32],
    ) -> Result<()> {
        let jumped = *next_sample != at;
        match voice {
            Voice::Steady(reader) => {
                if jumped {
                    let position = MediaTime::from_samples(at, format.sample_rate);
                    let position = clip.segment.source_time(position);
                    reader.seek(position.max(MediaTime::ZERO))?;
                }
                reader.read(target)?;
            }
            Voice::Stretched(sound) => {
                if jumped {
                    sound.seek(&clip.segment, at)?;
                }
                sound.read(&clip.segment, target)?;
            }
        }
        *next_sample = at + (target.len() / usize::from(format.channels.max(1))) as i64;
        Ok(())
    }

    /// Звук клипа после его эффектов.
    fn read(&mut self, clip: &AudioClip, start: i64, length: usize) -> Result<Vec<f32>> {
        let format = self.kind.shape.format;
        let request = Request {
            format,
            effects: &clip.effects,
            origin: clip.range.start,
            start,
            length,
        };
        let (voice, next_sample) = (&mut self.voice, &mut self.next_sample);
        let heard = self.effects.read(&request, |at, portion| {
            Self::read_source(voice, format, next_sample, clip, at, portion)
        })?;
        Ok(heard.processed)
    }
}

/// Что нужно знать о монтаже, чтобы сложить любой его кусок.
#[derive(Clone, Copy)]
struct Scene<'a> {
    timeline: &'a Timeline,
    /// Формат получателя: у звуковой карты частота может быть своя.
    format: AudioFormat,
    /// За сколько отсчётов стихает клип, который убрали посреди звучания.
    edge: usize,
}

impl Scene<'_> {
    fn channels(self) -> usize {
        usize::from(self.format.channels.max(1))
    }

    fn has_clips(self, height: usize) -> bool {
        let mut clips = self.timeline.audio_clips.iter();
        clips.any(|clip| clip.height == height)
    }

    /// Начало и конец интервала в отсчётах получателя.
    fn samples(self, range: MediaRange) -> (i64, i64) {
        (
            range.start.to_samples(self.format.sample_rate),
            range.end.to_samples(self.format.sample_rate),
        )
    }
}

/// Сбои звука. Общие для всех уровней: пропавший файл называют один раз, даже если
/// его читают и напрямую, и через слой.
#[derive(Default)]
struct Faults {
    /// Клипы и слои, о сбое которых уже сообщили: повторять то же на каждый блок незачем.
    broken: HashMap<u64, EngineError>,
    fresh: Vec<LayerIssue>,
}

impl Faults {
    fn record(&mut self, clip: u64, error: EngineError) {
        self.broken.insert(clip, error.clone());
        self.fresh.push(LayerIssue { clip, error });
    }

    /// Сбой внутри составного клипа: он назван, но остальное содержимое продолжает звучать.
    fn mention(&mut self, clip: u64, error: EngineError) {
        self.fresh.push(LayerIssue { clip, error });
    }

    fn is_broken(&self, clip: u64) -> bool {
        self.broken.contains_key(&clip)
    }
}

#[derive(Default)]
pub struct AudioMixer {
    sound: Stack,
    master: Master,
    faults: Faults,
    soft_edge: SoftEdge,
}

impl AudioMixer {
    pub fn new() -> Self {
        Self::default()
    }

    /// За сколько стихает клип, который убрали или сдвинули, пока он звучит. Пока монтаж не
    /// правят, на звук не влияет.
    pub fn set_soft_edge(&mut self, edge: SoftEdge) {
        self.soft_edge = edge;
    }

    /// Записывает в `target` общий звук, начиная с отсчёта `start` от начала проекта.
    /// `format` задаёт получатель: у звуковой карты частота может быть своя.
    /// Клип со сбоем молчит, остальные продолжают звучать.
    pub fn mix(
        &mut self,
        timeline: &Timeline,
        format: AudioFormat,
        start: i64,
        target: &mut [f32],
    ) -> Vec<LayerIssue> {
        let scene = Scene {
            timeline,
            format,
            edge: self.soft_edge.frames(format.sample_rate),
        };
        let (sound, faults) = (&mut self.sound, &mut self.faults);
        self.master
            .read(timeline.master, format, start, target, |at, portion| {
                sound.render(scene, Ceiling::Open, at, portion, faults);
            });
        std::mem::take(&mut self.faults.fresh)
    }

    /// Громкость всего, что сведено с прошлого вопроса.
    pub fn take_levels(&mut self) -> SoundLevels {
        let mut levels = self.master.take_levels();
        self.sound.collect_levels(&mut levels);
        levels
    }

    /// Забывает прошлые сбои: вызывается, когда монтаж изменился.
    pub fn retry_broken(&mut self) {
        self.faults.broken.clear();
    }
}

/// Звук стопки дорожек до некоторой высоты. У каждого слоя эффектов своя такая стопка:
/// он читает звук под собой с опережением и потому не может делить читателей с остальными.
#[derive(Default)]
struct Stack {
    clips: HashMap<u64, OpenClip>,
    layers: HashMap<u64, OpenLayer>,
    /// Полосы дорожек по высоте.
    strips: HashMap<usize, Strip>,
    /// Эффекты дорожек: номер дорожки и её звук, который через них идёт.
    track_effects: HashMap<u64, EffectRun>,
    /// Звук клипов, убранных посреди звучания.
    tails: Vec<Tail>,
    reach: Reach,
}

impl Stack {
    /// Записывает в `target` звук всего, что лежит под потолком `ceiling`.
    fn render(
        &mut self,
        scene: Scene<'_>,
        ceiling: Ceiling,
        start: i64,
        target: &mut [f32],
        faults: &mut Faults,
    ) {
        target.fill(0.0);
        let channels = scene.channels();
        let end = start + (target.len() / channels) as i64;
        let mut at = start;
        while at < end {
            let stretch = layers::next_stretch(scene, ceiling, at, end, faults);
            let offset = (at - start) as usize * channels;
            let length = (stretch.end - at) as usize * channels;
            let block = &mut target[offset..offset + length];
            let mut floor = 0;
            if let Some((position, layer)) = stretch.layer {
                let open = self.layers.entry(layer.id).or_default();
                if let Err(error) = open.read(scene, position, layer, at, block, faults) {
                    // Сломанный слой пропускается: тот же кусок собирается заново без него.
                    faults.record(layer.id, error);
                    block.fill(0.0);
                    continue;
                }
                floor = layer.height;
            }
            self.add_tracks(scene, floor, ceiling, at, block, faults);
            at = stretch.end;
            self.reach.finish_piece(at, floor, &self.strips);
        }
        // Закрываем файлы, которые этому снимку монтажа больше не нужны рядом. При ходе вперёд это
        // уже пройденные клипы, при ходе назад — те, что начинаются далеко впереди.
        let kept_until = end + KEPT_AHEAD.to_samples(scene.format.sample_rate);
        let is_near = |range: MediaRange| {
            let (from, to) = scene.samples(range);
            to > start && from < kept_until
        };
        self.clips.retain(|id, open| {
            // Эффекты дорожки прочитали клип вперёд: до его обрыва очередь ещё не дошла.
            let is_ahead = open.is_heard_within(end..kept_until);
            let mut clips = scene.timeline.audio_clips.iter();
            is_ahead || clips.any(|clip| clip.id == *id && is_near(clip.range))
        });
        self.tails.retain(|tail| tail.end(channels) > end);
        self.track_effects.retain(|id, _| {
            let mut tracks = scene.timeline.audio_tracks.iter();
            tracks.any(|track| track.id == *id && !track.effects.at(MediaTime::ZERO).is_empty())
        });
        self.layers.retain(|id, _| {
            let mut layers = scene.timeline.audio_layers.iter();
            layers.any(|layer| layer.id == *id && is_near(layer.range))
        });
    }

    /// Забирает показания дорожек, в том числе звучащих под слоями эффектов.
    fn collect_levels(&mut self, levels: &mut SoundLevels) {
        for (track, peaks) in self.strips.values_mut().filter_map(Strip::take_peaks) {
            levels.raise_track(track, peaks);
        }
        for layer in self.layers.values_mut() {
            layer.beneath().collect_levels(levels);
        }
    }

    /// Прибавляет дорожки от высоты `floor` до потолка.
    fn add_tracks(
        &mut self,
        scene: Scene<'_>,
        floor: usize,
        ceiling: Ceiling,
        start: i64,
        target: &mut [f32],
        faults: &mut Faults,
    ) {
        let clips = scene.timeline.audio_clips.iter().map(|clip| clip.height);
        // Дорожка исчезает вместе с последним клипом, а звук его ещё стихает.
        let heard = self.clips.values().filter_map(|open| open.heard.as_ref());
        let heard = heard.filter(|heard| heard.until >= start);
        let leaving = heard.map(|heard| heard.clip.height);
        let heights: BTreeSet<usize> = clips
            .chain(leaving)
            .chain(self.tails.iter().map(|tail| tail.height))
            .filter(|height| *height >= floor && ceiling.covers_clip(*height))
            .collect();
        self.strips
            .retain(|height, _| heights.contains(height) || *height < floor);
        let frames = target.len() / scene.channels();
        for height in heights {
            let mut tracks = scene.timeline.audio_tracks.iter();
            let track = tracks.find(|track| track.height == height);
            let strip = self.strips.entry(height).or_default();
            if strip.skips(track, start, frames) {
                self.reach.skip_track(height);
                continue;
            }
            let mut sound = vec![0.0; target.len()];
            if !self.read_track(scene, (height, track), start, &mut sound, faults) {
                continue;
            }
            let strip = self.strips.entry(height).or_default();
            if track.is_none() && !scene.has_clips(height) {
                strip.keep_gains(scene.format, start, &mut sound);
            }
            strip.add(track, scene.format, start, &mut sound, target);
        }
    }

    /// Читает звук одной дорожки вместе с её эффектами. Отвечает, было ли там что-нибудь.
    fn read_track(
        &mut self,
        scene: Scene<'_>,
        (height, track): (usize, Option<&AudioTrack>),
        start: i64,
        sound: &mut [f32],
        faults: &mut Faults,
    ) -> bool {
        let at = MediaTime::from_samples(start, scene.format.sample_rate);
        let affected =
            track.filter(|track| !track.effects.at(at).is_empty() && !faults.is_broken(track.id));
        let Some(track) = affected else {
            return self.add_clips(scene, height, start, sound, faults);
        };
        let request = Request {
            format: scene.format,
            effects: &track.effects,
            origin: MediaTime::ZERO,
            start,
            length: sound.len(),
        };
        // На время чтения эффекты забираем: внутри читаются клипы этой же стопки.
        let mut run = self.track_effects.remove(&track.id).unwrap_or_default();
        let heard = run.read(&request, |at, portion| {
            self.add_clips(scene, height, at, portion, faults);
            Ok(())
        });
        match heard {
            Ok(heard) => {
                self.track_effects.insert(track.id, run);
                sound.copy_from_slice(&heard.processed);
                // Пустое место дорожки тоже читается: у эффектов бывает хвост.
                true
            }
            Err(error) => {
                // Сломанные эффекты пропускаются: тот же кусок звучит без них.
                faults.record(track.id, error);
                self.add_clips(scene, height, start, sound, faults)
            }
        }
    }

    /// Прибавляет клипы одной дорожки. Отвечает, было ли там что-нибудь.
    fn add_clips(
        &mut self,
        scene: Scene<'_>,
        height: usize,
        start: i64,
        target: &mut [f32],
        faults: &mut Faults,
    ) -> bool {
        let channels = scene.channels();
        let end = start + (target.len() / channels) as i64;
        self.cut_off(scene, height, start, faults);
        let mut any = false;
        for tail in self.tails.iter().filter(|tail| tail.height == height) {
            any = true;
            tail.add(start, channels, target);
        }
        let is_led_to = self.reach.leads_to(height, start);
        for clip in &scene.timeline.audio_clips {
            let (from, to) = scene.samples(clip.range);
            // У стоп-кадра звука нет: время в нём стоит.
            let silent = clip.segment.pace.is_frozen() || faults.is_broken(clip.id);
            if silent || clip.height != height || to <= start || from >= end {
                continue;
            }
            any = true;
            // Часть блока, которую занимает клип.
            let first = start.max(from);
            let offset = (first - start) as usize * channels;
            let length = (end.min(to) - first) as usize * channels;
            let block = &mut target[offset..offset + length];
            let open = self.clips.get(&clip.id);
            let entry = if open.is_some_and(|open| open.is_heard_within(first..first + 1)) {
                Entry::Continues
            } else if is_led_to && from < start {
                // Дорожку читали подряд, а этого клипа на ней не было.
                Entry::MidWave
            } else {
                Entry::Plain
            };
            if let Err(error) = self.add_clip(scene, clip, first, entry, block) {
                faults.record(clip.id, error);
            }
            if let Some(OpenMaterial::Montage(desk)) =
                self.clips.get(&clip.id).map(|open| &open.material)
            {
                for error in desk.take_errors() {
                    faults.mention(clip.id, error);
                }
            }
        }
        self.reach.read_track(height, end);
        any
    }

    /// Уводит в тишину клипы дорожки, которых новый монтаж на отсчёте `at` уже не продолжает.
    fn cut_off(&mut self, scene: Scene<'_>, height: usize, at: i64, faults: &mut Faults) {
        if scene.edge == 0 {
            return;
        }
        let heard = self.clips.values().filter_map(|open| open.heard.as_ref());
        let broken = heard.filter(|heard| heard.breaks_off(scene, height, at));
        let broken: Vec<AudioClip> = broken.map(|heard| heard.clip.clone()).collect();
        let channels = scene.channels();
        for clip in broken {
            let left = scene.samples(clip.range).1 - at;
            let frames = scene.edge.min(usize::try_from(left).unwrap_or(0));
            let mut sound = vec![0.0; frames * channels];
            // Клип дочитывается таким, каким был: со своей громкостью и эффектами.
            match self.add_clip(scene, &clip, at, Entry::Continues, &mut sound) {
                Ok(()) => {
                    let tail = Tail::new(height, at, sound, channels, scene.edge);
                    self.tails.push(tail);
                }
                Err(error) => faults.record(clip.id, error),
            }
            if let Some(open) = self.clips.get_mut(&clip.id) {
                open.heard = None;
            }
        }
    }

    /// Прибавляет к `block` звук клипа с отсчёта монтажа `at`.
    fn add_clip(
        &mut self,
        scene: Scene<'_>,
        clip: &AudioClip,
        at: i64,
        entry: Entry,
        block: &mut [f32],
    ) -> Result<()> {
        let format = scene.format;
        let clip_sample = at - scene.samples(clip.range).0;
        let open = self.open_clip(format, clip)?;
        match entry {
            Entry::Continues => {}
            Entry::Plain => open.arrived = None,
            Entry::MidWave => open.arrived = Some(at),
        }
        let arrived = open.arrived;
        let samples = open.read(clip, clip_sample, block.len())?;
        let channels = scene.channels();
        let frames = block.len() / channels;
        let replaced = open.replaced_style(clip, at, at + frames as i64);
        // Доля звука клипа, который ещё нарастает после появления посреди волны.
        let presence = |frame: usize| {
            arrived.map_or(1.0, |arrived| {
                handover::share(at + frame as i64 - arrived, scene.edge)
            })
        };
        let ramp = RAMP.min(frames);
        // Громкость клипа на отсчёте `frame` блока; пока вид клипа сменяется — и прежняя тоже.
        let gains_at = |frame: usize| {
            let sample = clip_sample + frame as i64;
            let inside = MediaTime::from_samples(sample, format.sample_rate);
            let at = clip.range.start.saturating_add(inside);
            let fade = fade(clip, inside);
            let gain = clip.style.gain_at(at) * fade;
            let previous = replaced.as_ref().filter(|_| frame <= ramp);
            let previous = previous.map_or(gain, |style| style.gain_at(at) * fade);
            (gain, previous)
        };
        let (mut gain, mut previous) = gains_at(0);
        for (step, (target, source)) in block
            .chunks_mut(GAIN_STEP * channels)
            .zip(samples.chunks(GAIN_STEP * channels))
            .enumerate()
        {
            let first = step * GAIN_STEP;
            let length = target.len() / channels;
            // Между замерами громкость идёт прямой: ступеньки на коротком спаде слышны щелчками.
            let (next_gain, next_previous) = gains_at(first + length);
            let frames = target.chunks_mut(channels).zip(source.chunks(channels));
            for (index, (target, source)) in frames.enumerate() {
                let within = index as f32 / length as f32;
                let new = gain + (next_gain - gain) * within;
                let old = previous + (next_previous - previous) * within;
                let share = ((first + index + 1) as f32 / ramp as f32).min(1.0);
                let gain = (old + (new - old) * share) * presence(first + index);
                for (sum, sample) in target.iter_mut().zip(source) {
                    *sum += sample * gain;
                }
            }
            (gain, previous) = (next_gain, next_previous);
        }
        Ok(())
    }

    /// Открытый файл клипа. Место чтения выбирает сам [`OpenClip`].
    fn open_clip(&mut self, format: AudioFormat, clip: &AudioClip) -> Result<&mut OpenClip> {
        let segment = &clip.segment;
        let kind = VoiceKind::of(segment, format);
        let reusable = self
            .clips
            .get(&clip.id)
            .is_some_and(|open| open.kind == kind && open.material.accepts(clip));
        if !reusable {
            let before = self.clips.get(&clip.id).map(|open| &open.material);
            let material = OpenMaterial::new(clip, before);
            let reader = material.reader(kind.shape.clone())?;
            let voice = if kind.stretched {
                Voice::Stretched(StretchedSound::new(reader))
            } else {
                Voice::Steady(reader)
            };
            self.clips.insert(
                clip.id,
                OpenClip {
                    material,
                    kind,
                    source_start: segment.source_start,
                    pace: segment.pace.clone(),
                    pitch: segment.pitch,
                    voice,
                    next_sample: i64::MIN,
                    effects: EffectRun::default(),
                    heard: None,
                    arrived: None,
                },
            );
        }
        let Some(open) = self.clips.get_mut(&clip.id) else {
            return Err(EngineError::InvalidRequest("клип не открыт".into()));
        };
        // Клипу могли сменить место в исходнике или ход: номер отсчёта тот же, а звук другой.
        let moved = open.source_start != segment.source_start
            || open.pace != segment.pace
            || open.pitch != segment.pitch;
        if open.material.refresh(clip) || moved {
            open.source_start = segment.source_start;
            open.pace = segment.pace.clone();
            open.pitch = segment.pitch;
            open.next_sample = i64::MIN;
            open.effects.forget();
        }
        Ok(open)
    }
}

/// Множитель нарастания и затухания клипа; синус даёт ровную на слух громкость.
fn fade(clip: &AudioClip, inside: MediaTime) -> f32 {
    let smooth = |share: f64| (share * std::f64::consts::FRAC_PI_2).sin();
    let left = clip.range.duration().saturating_sub(inside);
    (smooth(passed_share(inside, clip.fade_in)) * smooth(passed_share(left, clip.fade_out))) as f32
}

/// Какая доля нарастания длиной `length` уже пройдена.
fn passed_share(passed: MediaTime, length: MediaTime) -> f64 {
    if length <= MediaTime::ZERO {
        return 1.0;
    }
    (passed.as_secs_f64() / length.as_secs_f64()).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests;
