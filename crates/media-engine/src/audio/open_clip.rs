//! Клип, который сейчас звучит: чем он читается, где стоит чтение и каким его слышали.
use super::{
    Scene,
    effects::{EffectRun, Fed, Request},
    handover::{Entry, Heard},
    nested::Desk,
    on_card::Listener,
};
use crate::{
    cleaning::{Entrance, OpenVoice},
    decode::{
        audio::{AudioReader, AudioShape},
        stretch::StretchedSound,
    },
    error::{EngineError, Result},
    time::MediaTime,
    timeline::{
        AudioClip, AudioFormat, Material, MediaSegment, Pace, Pitch, PlaybackSpeed, StyleSource,
        is_among,
    },
};
use std::{ops::Range, path::PathBuf, sync::Arc};

/// Что именно читает открытый клип.
enum OpenMaterial {
    File(PathBuf),
    /// Файл, голос которого очищают от шума.
    Voice(OpenVoice),
    Montage(Desk),
    Silence,
}

impl OpenMaterial {
    /// `before` — чем этот клип читался до сих пор.
    fn new(clip: &AudioClip, listener: &Listener, before: Option<&Self>) -> Self {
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
            (Material::Montage(timeline), _) => {
                Self::Montage(Desk::new(timeline.clone(), listener.clone()))
            }
            (Material::Silence, _) => Self::Silence,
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
            (Self::Montage(_), Material::Montage(_)) | (Self::Silence, Material::Silence) => true,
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

    /// `None` — читать нечего.
    fn reader(&self, shape: AudioShape) -> Result<Option<AudioReader>> {
        Ok(Some(match self {
            Self::File(path) => AudioReader::open(path, shape)?,
            Self::Voice(open) => AudioReader::over(open.sound()?, shape),
            Self::Montage(desk) => {
                let sound = desk.sound(shape.format);
                AudioReader::over(sound, shape)
            }
            Self::Silence => return Ok(None),
        }))
    }
}

/// Чем читается ход клипа по материалу.
enum Voice {
    /// Одна скорость на весь клип, высота прежняя: темп меняет FFmpeg.
    Steady(AudioReader),
    /// Скорость меняется по ходу или ведёт за собой высоту.
    Stretched(StretchedSound),
    /// Материал молчит от начала до конца.
    Silent,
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

pub(super) struct OpenClip {
    material: OpenMaterial,
    listener: Listener,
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
    pub(super) heard: Option<Heard>,
    /// Отсчёт монтажа, на котором клип зазвучал посреди волны; пока он нарастает.
    arrived: Option<i64>,
    /// Файл переписали под прежним именем: читатель держит прежний.
    is_outdated: bool,
}

impl OpenClip {
    /// `before` — чем этот клип читался до сих пор.
    pub(super) fn open(
        clip: &AudioClip,
        format: AudioFormat,
        listener: &Listener,
        before: Option<&Self>,
    ) -> Result<Self> {
        let segment = &clip.segment;
        let kind = VoiceKind::of(segment, format);
        let material = OpenMaterial::new(clip, listener, before.map(|open| &open.material));
        let reader = material.reader(kind.shape.clone())?;
        let voice = match reader {
            None => Voice::Silent,
            Some(reader) if kind.stretched => Voice::Stretched(StretchedSound::new(reader)),
            Some(reader) => Voice::Steady(reader),
        };
        Ok(Self {
            material,
            listener: listener.clone(),
            kind,
            source_start: segment.source_start,
            pace: segment.pace.clone(),
            pitch: segment.pitch,
            voice,
            next_sample: i64::MIN,
            effects: EffectRun::default(),
            heard: None,
            arrived: None,
            is_outdated: false,
        })
    }

    /// Годится ли открытый читатель для клипа `clip`.
    pub(super) fn accepts(&self, clip: &AudioClip, format: AudioFormat) -> bool {
        !self.is_outdated
            && self.kind == VoiceKind::of(&clip.segment, format)
            && self.material.accepts(clip)
    }

    /// Эти файлы теперь другие. Открытый из них закроют, когда клип понадобится: до тех пор по прежнему видно, как уйти без щелчка.
    pub(super) fn forget_files(&mut self, replaced: &[PathBuf]) {
        let file = match &self.material {
            OpenMaterial::File(path) => path.as_path(),
            OpenMaterial::Voice(open) => open.source(),
            OpenMaterial::Montage(_) | OpenMaterial::Silence => return,
        };
        self.is_outdated |= is_among(replaced, file);
    }

    /// Каким клип слышали, если дальше его обрывают: новый монтаж его не продолжает или файл под ним уже другой.
    pub(super) fn broken_off(
        &self,
        scene: Scene<'_>,
        height: usize,
        at: i64,
    ) -> Option<&AudioClip> {
        let heard = self.heard.as_ref()?;
        let is_broken = if self.is_outdated {
            heard.is_sounding(scene, height, at)
        } else {
            heard.breaks_off(scene, height, at)
        };
        is_broken.then_some(&heard.clip)
    }

    /// Ещё несколько отсчётов читают прежний файл, чтобы он стих без щелчка. Ответ — переписан ли он: когда дочитают, об этом надо напомнить ([`Self::leaves`]).
    pub(super) const fn reads_on(&mut self) -> bool {
        std::mem::replace(&mut self.is_outdated, false)
    }

    /// Прежний звук дочитан, и клип начнёт заново.
    pub(super) fn leaves(&mut self, is_outdated: bool) {
        self.heard = None;
        self.is_outdated = is_outdated;
    }

    /// Перенимает правки клипа. Ему могли сменить место в исходнике или ход: номер отсчёта тот
    /// же, а звук другой.
    pub(super) fn follow(&mut self, clip: &AudioClip) {
        let segment = &clip.segment;
        let moved = self.source_start != segment.source_start
            || self.pace != segment.pace
            || self.pitch != segment.pitch;
        if self.material.refresh(clip) || moved {
            self.source_start = segment.source_start;
            self.pace = segment.pace.clone();
            self.pitch = segment.pitch;
            self.next_sample = i64::MIN;
            self.effects.forget();
        }
    }

    /// Забывает, каким клип слышали и что прочитано вперёд. Место в файле он найдёт заново.
    pub(super) fn start_over(&mut self) {
        self.heard = None;
        self.arrived = None;
        self.next_sample = i64::MIN;
        self.effects.forget();
        if let OpenMaterial::Montage(desk) = &self.material {
            desk.start_over();
        }
    }

    /// Клип вступает на отсчёте монтажа `at`. Отвечает, откуда он нарастает, если его застали
    /// посреди волны.
    pub(super) fn enter(&mut self, entry: Entry, at: i64) -> Option<i64> {
        match entry {
            Entry::Continues => {}
            Entry::Plain => self.arrived = None,
            Entry::MidWave => self.arrived = Some(at),
        }
        self.arrived
    }

    /// Сбои, о которых ещё не говорили и из-за которых клип не замолчал: внутри составного клипа и у графов.
    pub(super) fn take_inner_errors(&mut self) -> Vec<EngineError> {
        let mut errors = self.effects.take_complaints();
        if let OpenMaterial::Montage(desk) = &self.material {
            errors.extend(desk.take_errors());
        }
        errors
    }

    /// Запоминает кусок до отсчёта монтажа `end` и отвечает прежней громкостью, если её сменили
    /// прямо во время звучания: от неё нужно перейти плавно. После прыжка переходить не от чего.
    pub(super) fn replaced_style(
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
    pub(super) fn is_heard_within(&self, places: Range<i64>) -> bool {
        let heard = self.heard.as_ref();
        heard.is_some_and(|heard| places.contains(&heard.until))
    }

    /// Читает исходный звук клипа с отсчёта `at`; за концом файла и в хвосте клипа — тишина.
    fn read_source(
        voice: &mut Voice,
        format: AudioFormat,
        next_sample: &mut i64,
        clip: &AudioClip,
        at: i64,
        target: &mut [f32],
    ) -> Result<()> {
        let channels = usize::from(format.channels.max(1));
        let (target, silence) = target
            .split_at_mut(frames_before_tail(clip, format, at, target.len() / channels) * channels);
        silence.fill(0.0);
        if target.is_empty() {
            return Ok(());
        }
        let jumped = *next_sample != at;
        match voice {
            Voice::Silent => target.fill(0.0),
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
        *next_sample = at + (target.len() / channels) as i64;
        fade_material_out(clip, format, at, target);
        Ok(())
    }

    /// Звук клипа после его эффектов.
    pub(super) fn read(&mut self, clip: &AudioClip, start: i64, length: usize) -> Result<Vec<f32>> {
        let format = self.kind.shape.format;
        let request = request(clip, (format, &self.listener), start, length);
        let (voice, next_sample) = (&mut self.voice, &mut self.next_sample);
        let heard = self.effects.read(&request, |at, portion| {
            Self::read_source(voice, format, next_sample, clip, at, portion)
        })?;
        Ok(heard.processed)
    }

    /// Подаёт графам клипа вход на кусок, который потом отдаст [`Self::read`].
    pub(super) fn feed(&mut self, clip: &AudioClip, start: i64, length: usize) -> Result<Fed> {
        let format = self.kind.shape.format;
        let request = request(clip, (format, &self.listener), start, length);
        let (voice, next_sample) = (&mut self.voice, &mut self.next_sample);
        // Под клипом только его материал: ограничивать чтение, как у дорожки, незачем.
        self.effects.feed(&request, i64::MAX, |at, portion| {
            Self::read_source(voice, format, next_sample, clip, at, portion)
        })
    }
}

/// Сколько из `frames` отсчётов с отсчёта `at` от начала клипа материал ещё не молчит.
fn frames_before_tail(clip: &AudioClip, format: AudioFormat, at: i64, frames: usize) -> usize {
    // У клипа без хвоста эффекты заглядывают и за его конец: там лежит продолжение файла, как и раньше.
    if clip.tail <= MediaTime::ZERO {
        return frames;
    }
    let sample = |at: MediaTime| at.to_samples(format.sample_rate);
    let silent_from = sample(clip.range.end.saturating_sub(clip.tail)) - sample(clip.range.start);
    usize::try_from(silent_from - at).unwrap_or(0).min(frames)
}

/// У клипа с хвостом спадает сам материал: эффекты слышат его ровный конец, а не обрыв, и дальше звучат сами.
fn fade_material_out(clip: &AudioClip, format: AudioFormat, at: i64, target: &mut [f32]) {
    let length = clip.fade_out.to_samples(format.sample_rate);
    if clip.tail <= MediaTime::ZERO || length <= 0 {
        return;
    }
    let channels = usize::from(format.channels.max(1));
    let sample = |at: MediaTime| at.to_samples(format.sample_rate);
    let end = sample(clip.range.end.saturating_sub(clip.tail)) - sample(clip.range.start);
    for (frame, values) in target.chunks_mut(channels).enumerate() {
        let left = end - at - frame as i64;
        if left < length {
            let share = left.max(0) as f32 / length as f32;
            values.iter_mut().for_each(|value| *value *= share);
        }
    }
}

/// Кусок клипа в `length` значений с отсчёта `start` от его начала.
fn request<'a>(
    clip: &'a AudioClip,
    (format, listener): (AudioFormat, &'a Listener),
    start: i64,
    length: usize,
) -> Request<'a> {
    Request {
        format,
        listener,
        effects: &clip.effects,
        origin: clip.range.start,
        start,
        length,
    }
}
