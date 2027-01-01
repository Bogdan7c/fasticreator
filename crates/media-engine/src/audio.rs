//! Общий звук таймлайна. Один микшер работает и для динамиков, и для экспорта.
use crate::{
    error::{EngineError, Result},
    journal::CurrentWork,
    render::LayerIssue,
    time::{MediaRange, MediaTime},
    timeline::{AudioClip, AudioEffect, AudioFormat, AudioTrack, SeenContents, Timeline},
};
use effects::{EffectRun, Request};
use handover::{Entry, Reach, Tail};
use layers::{Ceiling, OpenLayer};
use master::Master;
use on_card::Listener;
use open_clip::OpenClip;
use ramp::RAMP;
use std::{
    collections::{BTreeSet, HashMap},
    ops::Range,
    time::Duration,
};
use strip::Strip;

mod card_report;
mod effects;
mod gathering;
#[cfg(test)]
pub(crate) mod golden;
mod handover;
mod layers;
mod levels;
mod limiter;
mod loudness;
mod master;
mod nested;
mod on_card;
mod open_clip;
mod ramp;
mod soft_edge;
mod strip;
mod true_peak;

pub use card_report::{CardReport, Hauled, PlayedRun};
pub use levels::{Loudness, Peaks, SoundLevels, TrackLevel};
pub(crate) use loudness::KWeighting;
pub use loudness::LoudnessMeter;
#[cfg(test)]
pub(crate) use master::lookahead;
pub(crate) use on_card::Tidiness;
pub use on_card::{
    FaultReason, FilePace, GraphFailure, GraphReport, GraphSettings, LatePolicy, LivePace,
    NodeFault, NodeShelf, NodeTrial, PassRole, PassRoute, PreparedGraph, SoundPlace, SoundWorkshop,
    Store, TrackGraph, Urgency,
};
pub use soft_edge::SoftEdge;
pub(crate) use true_peak::TruePeak;

/// Как часто пересчитывать громкость по ключевым кадрам, в отсчётах (около 1,3 мс).
const GAIN_STEP: usize = 64;
/// Насколько впереди клип остаётся открытым, если чтение ушло от него назад. Обратный ход читает
/// звук кусками по полсекунды: дальше этого клип в ближайшем куске не понадобится. Настройкой не
/// делаем: от числа зависит только, сколько раз откроют один и тот же файл.
const KEPT_AHEAD: MediaTime = MediaTime::from_ticks(crate::time::TICKS_PER_SECOND / 2);

/// Что нужно знать о монтаже, чтобы сложить любой его кусок.
#[derive(Clone, Copy)]
struct Scene<'a> {
    timeline: &'a Timeline,
    /// Формат получателя: у звуковой карты частота может быть своя.
    format: AudioFormat,
    /// За сколько отсчётов стихает клип, который убрали посреди звучания.
    edge: usize,
    listener: &'a Listener,
}

impl Scene<'_> {
    fn channels(self) -> usize {
        usize::from(self.format.channels.max(1))
    }

    fn track(&self, height: usize) -> Option<&AudioTrack> {
        let mut tracks = self.timeline.audio_tracks.iter();
        tracks.find(|track| track.height == height)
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
    listener: Listener,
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

    /// Ждёт ли звука человек. Пока не сказали другого, звук идёт в файл: графы считаются крупными блоками, а
    /// опоздание видеокарты — ошибка, а не запасной путь. Менять это надо до начала звучания.
    pub fn set_urgency(&mut self, urgency: Urgency) {
        self.listener.urgency = urgency;
    }

    /// Мерить дорожки только в этих отсчётах. Без границы в их пики попадает и прочитанное вперёд: плееру это не мешает, оно прозвучит
    /// следующим куском, а тот, кто спросил об отрезке, услышал бы чужое.
    pub fn measure_within(&mut self, places: Range<i64>) {
        self.listener.metered = places;
    }

    /// Проигрыватель пускается, пока ещё в тишине: первый кусок он ждёт дольше обычного. `speed` — сколько секунд
    /// монтажа прозвучит за секунду. Прыжок сведения посреди игры пуском не считается: звук в это время идёт, и ждать
    /// его некогда.
    pub(crate) fn begin_playing(&mut self, speed: f64) {
        self.listener.allowance.start(speed);
    }

    /// Сюда получатель кладёт номер работы, ради которой сводит: под ним журнал увидит клипы, чтение файлов и ожидания
    /// видеокарты.
    pub(crate) fn work(&self) -> CurrentWork {
        self.listener.work.clone()
    }

    /// Следующий кусок начинает звучание заново: пуск, прыжок, другая скорость. От прежнего
    /// звучания в нём не будет ничего, а открытые файлы остаются открытыми.
    ///
    /// Прыжок на другой отсчёт [`Self::mix`] замечает и сам. Говорить о новом запуске надо потому,
    /// что начаться он вправе ровно там, где встал прошлый, а монтаж за это время поправили.
    pub fn start_over(&mut self) {
        self.sound.start_over();
        self.master.start_over();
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
        self.sum(timeline, format, start, target);
        let frames = target.len() / usize::from(format.channels.max(1));
        let sounded = MediaTime::from_samples(frames as i64, format.sample_rate);
        self.listener
            .allowance
            .earn(Duration::from_secs_f64(sounded.as_secs_f64()));
        std::mem::take(&mut self.faults.fresh)
    }

    /// Сводит `places` вхолостую, чтобы лимитер и эффекты вошли в ход до следующего куска. Этого звука никто не
    /// услышит, поэтому в индикаторы он не попадает, а время, потраченное на графы, им не окупается.
    pub(crate) fn warm_up(
        &mut self,
        timeline: &Timeline,
        format: AudioFormat,
        places: Range<i64>,
    ) -> Vec<LayerIssue> {
        let frames = usize::try_from(places.end - places.start).unwrap_or(0);
        if frames > 0 {
            let mut unheard = vec![0.0; frames * usize::from(format.channels.max(1))];
            self.sum(timeline, format, places.start, &mut unheard);
            self.take_levels();
        }
        std::mem::take(&mut self.faults.fresh)
    }

    fn sum(&mut self, timeline: &Timeline, format: AudioFormat, start: i64, target: &mut [f32]) {
        let scene = Scene {
            timeline,
            format,
            edge: self.soft_edge.frames(format.sample_rate),
            listener: &self.listener,
        };
        let (sound, faults) = (&mut self.sound, &mut self.faults);
        self.master
            .read(timeline.master, format, start, target, |at, portion| {
                sound.render(scene, Ceiling::Open, at, portion, faults);
            });
        self.listener.convoy.depart();
    }

    /// Звук замолчал. Отдаёт память и замеры последних блоков, которые видеокарта считала для графов: пока звук идёт, это
    /// делает следующая отправка, а теперь её не будет. Видеокарту не ждёт.
    pub(crate) fn tidy_up(&self) -> Tidiness {
        self.listener.convoy.tidy_up()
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
    /// Какими файлы были у прошлого монтажа.
    contents: SeenContents,
}

impl Stack {
    /// Забывает прежнее звучание: чем клипы звучали, что ещё стихает и что прочитано вперёд.
    /// Всё это верно, только пока читают подряд. Файлы остаются открытыми.
    fn start_over(&mut self) {
        self.reach = Reach::default();
        self.tails.clear();
        self.track_effects.values_mut().for_each(EffectRun::forget);
        self.clips.values_mut().for_each(OpenClip::start_over);
        self.strips.values_mut().for_each(Strip::start_over);
        self.layers.values_mut().for_each(OpenLayer::start_over);
    }

    /// Записывает в `target` звук всего, что лежит под потолком `ceiling`.
    fn render(
        &mut self,
        scene: Scene<'_>,
        ceiling: Ceiling,
        start: i64,
        target: &mut [f32],
        faults: &mut Faults,
    ) {
        if self.reach.is_left_for(start) {
            self.start_over();
        }
        let replaced = self.contents.replaced(&scene.timeline.contents);
        if !replaced.is_empty() {
            let open = self.clips.values_mut();
            open.for_each(|open| open.forget_files(&replaced));
        }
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
        // Граф с генератором звучит и там, где клипов нет.
        let tracks = scene.timeline.audio_tracks.iter();
        let generating = tracks.filter(|track| sounds_by_itself(track));
        let heights: BTreeSet<usize> = clips
            .chain(leaving)
            .chain(self.tails.iter().map(|tail| tail.height))
            .chain(generating.map(|track| track.height))
            .filter(|height| *height >= floor && ceiling.covers_clip(*height))
            .collect();
        self.strips
            .retain(|height, _| heights.contains(height) || *height < floor);
        let frames = target.len() / scene.channels();
        self.gather(scene, &heights, (start, frames), faults);
        for height in heights {
            let track = scene.track(height);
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
            let metered = &scene.listener.metered;
            strip.add(track, scene.format, (start, metered), &mut sound, target);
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
            listener: scene.listener,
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
                for complaint in run.take_complaints() {
                    faults.mention(track.id, complaint);
                }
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
            let open = self.clips.get_mut(&clip.id);
            for error in open.map(OpenClip::take_inner_errors).unwrap_or_default() {
                faults.mention(clip.id, error);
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
        let open = self.clips.values();
        let broken = open.filter_map(|open| open.broken_off(scene, height, at));
        let broken: Vec<AudioClip> = broken.cloned().collect();
        let channels = scene.channels();
        for clip in broken {
            let left = scene.samples(clip.range).1 - at;
            let frames = scene.edge.min(usize::try_from(left).unwrap_or(0));
            let mut sound = vec![0.0; frames * channels];
            let open = self.clips.get_mut(&clip.id);
            let is_outdated = open.is_some_and(OpenClip::reads_on);
            // Клип дочитывается таким, каким был: со своей громкостью и эффектами.
            match self.add_clip(scene, &clip, at, Entry::Continues, &mut sound) {
                Ok(()) => {
                    let tail = Tail::new(height, at, sound, channels, scene.edge);
                    self.tails.push(tail);
                }
                // Прежнего файла больше нет, и жаловаться на него не на что.
                Err(_) if is_outdated => {}
                Err(error) => faults.record(clip.id, error),
            }
            if let Some(open) = self.clips.get_mut(&clip.id) {
                open.leaves(is_outdated);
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
        let _story = scene.listener.work.enter_clip(clip.id);
        let format = scene.format;
        let clip_sample = at - scene.samples(clip.range).0;
        let open = self.open_clip(scene, clip)?;
        let arrived = open.enter(entry, at);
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
    fn open_clip(&mut self, scene: Scene<'_>, clip: &AudioClip) -> Result<&mut OpenClip> {
        let format = scene.format;
        let before = self.clips.get(&clip.id);
        if !before.is_some_and(|open| open.accepts(clip, format)) {
            let opened = OpenClip::open(clip, format, scene.listener, before)?;
            self.clips.insert(clip.id, opened);
        }
        let Some(open) = self.clips.get_mut(&clip.id) else {
            return Err(EngineError::InvalidRequest("клип не открыт".into()));
        };
        open.follow(clip);
        Ok(open)
    }
}

/// Есть ли на дорожке граф, которому клипы не нужны.
fn sounds_by_itself(track: &AudioTrack) -> bool {
    let effects = track.effects.at(MediaTime::ZERO);
    let mut graphs = effects.iter().filter_map(|effect| match effect {
        AudioEffect::Graph(show) => Some(show.graph()),
        _ => None,
    });
    graphs.any(PreparedGraph::sounds_by_itself)
}

/// Множитель нарастания и затухания клипа; синус даёт ровную на слух громкость.
fn fade(clip: &AudioClip, inside: MediaTime) -> f32 {
    let smooth = |share: f64| (share * std::f64::consts::FRAC_PI_2).sin();
    let left = clip.range.duration().saturating_sub(inside);
    let fade_out = if clip.tail > MediaTime::ZERO {
        // Материал уже спал сам, до эффектов.
        MediaTime::ZERO
    } else {
        clip.fade_out
    };
    (smooth(passed_share(inside, clip.fade_in)) * smooth(passed_share(left, fade_out))) as f32
}

/// Какая доля нарастания длиной `length` уже пройдена.
fn passed_share(passed: MediaTime, length: MediaTime) -> f64 {
    if length <= MediaTime::ZERO {
        return 1.0;
    }
    (passed.as_secs_f64() / length.as_secs_f64()).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tail_tests;
#[cfg(test)]
mod tests;
