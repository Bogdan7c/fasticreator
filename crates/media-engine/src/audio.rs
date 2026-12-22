//! Общий звук таймлайна. Один микшер работает и для динамиков, и для экспорта.
use crate::{
    decode::{
        audio::{AudioReader, AudioShape},
        stretch::StretchedSound,
    },
    error::{EngineError, Result},
    render::LayerIssue,
    time::{MediaRange, MediaTime},
    timeline::{
        AudioClip, AudioFormat, Material, MediaSegment, Pace, Pitch, PlaybackSpeed, Timeline,
    },
};
use effects::{EffectRun, Request};
use layers::{Ceiling, OpenLayer};
use master::Master;
use nested::Desk;
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
};
use strip::Strip;

mod effects;
mod layers;
mod levels;
mod limiter;
mod master;
mod nested;
mod ramp;
mod strip;

pub use levels::{Peaks, SoundLevels, TrackLevel};

/// Как часто пересчитывать громкость по ключевым кадрам, в отсчётах (около 1,3 мс).
const GAIN_STEP: usize = 64;

/// Что именно читает открытый клип.
enum OpenMaterial {
    File(PathBuf),
    Montage(Desk),
}

impl OpenMaterial {
    fn new(material: &Material) -> Self {
        match material {
            Material::File(path) => Self::File(path.clone()),
            Material::Montage(timeline) => Self::Montage(Desk::new(timeline.clone())),
        }
    }

    /// Годится ли читатель для этого материала.
    fn accepts(&self, material: &Material) -> bool {
        match (self, material) {
            (Self::File(open), Material::File(path)) => open == path,
            // Содержимое составного клипа обновляется на ходу, см. [`Self::refresh`].
            (Self::Montage(_), Material::Montage(_)) => true,
            _ => false,
        }
    }

    /// Отдаёт составному клипу свежее содержимое. Отвечает, надо ли читать место заново.
    fn refresh(&self, material: &Material) -> bool {
        match (self, material) {
            (Self::Montage(desk), Material::Montage(timeline)) => desk.show(timeline),
            _ => false,
        }
    }

    fn reader(&self, shape: AudioShape) -> Result<AudioReader> {
        match self {
            Self::File(path) => AudioReader::open(path, shape),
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
}

impl OpenClip {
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
}

impl Scene<'_> {
    fn channels(self) -> usize {
        usize::from(self.format.channels.max(1))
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
}

impl AudioMixer {
    pub fn new() -> Self {
        Self::default()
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
        let scene = Scene { timeline, format };
        let (sound, faults) = (&mut self.sound, &mut self.faults);
        self.master
            .read(timeline.master, format, start, target, |at, portion| {
                sound.render(scene, Ceiling::Open, at, portion, faults);
            });
        std::mem::take(&mut self.faults.fresh)
    }

    /// Громкость всего, что сведено с прошлого вопроса.
    pub fn take_levels(&mut self) -> SoundLevels {
        let (output, reduction_db) = self.master.take_levels();
        let mut levels = SoundLevels {
            output,
            reduction_db,
            tracks: Vec::new(),
        };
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
        }
        // Закрываем файлы, которые этому снимку монтажа больше не нужны рядом.
        let still_ahead = |range: MediaRange| scene.samples(range).1 > start;
        self.clips.retain(|id, _| {
            let mut clips = scene.timeline.audio_clips.iter();
            clips.any(|clip| clip.id == *id && still_ahead(clip.range))
        });
        self.layers.retain(|id, _| {
            let mut layers = scene.timeline.audio_layers.iter();
            layers.any(|layer| layer.id == *id && still_ahead(layer.range))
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
        let clips = scene.timeline.audio_clips.iter();
        let heights: BTreeSet<usize> = clips
            .map(|clip| clip.height)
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
                continue;
            }
            let mut sound = vec![0.0; target.len()];
            if !self.add_clips(scene, height, start, &mut sound, faults) {
                continue;
            }
            self.strips.entry(height).or_default().add(
                track,
                scene.channels(),
                start,
                &mut sound,
                target,
            );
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
        let mut any = false;
        let channels = scene.channels();
        let end = start + (target.len() / channels) as i64;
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
            if let Err(error) = self.add_clip(scene.format, clip, first - from, block) {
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
        any
    }

    fn add_clip(
        &mut self,
        format: AudioFormat,
        clip: &AudioClip,
        clip_sample: i64,
        block: &mut [f32],
    ) -> Result<()> {
        let open = self.open_clip(format, clip)?;
        let samples = open.read(clip, clip_sample, block.len())?;
        let channels = usize::from(format.channels.max(1));
        for (step, (target, source)) in block
            .chunks_mut(GAIN_STEP * channels)
            .zip(samples.chunks(GAIN_STEP * channels))
            .enumerate()
        {
            let inside = MediaTime::from_samples(
                clip_sample + (step * GAIN_STEP) as i64,
                format.sample_rate,
            );
            let gain =
                clip.style.gain_at(clip.range.start.saturating_add(inside)) * fade(clip, inside);
            for (sum, sample) in target.iter_mut().zip(source) {
                *sum += sample * gain;
            }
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
            .is_some_and(|open| open.kind == kind && open.material.accepts(&segment.material));
        if !reusable {
            let material = OpenMaterial::new(&segment.material);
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
        if open.material.refresh(&segment.material) || moved {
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
