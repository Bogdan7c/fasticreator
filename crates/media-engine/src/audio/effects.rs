//! Звук, пропущенный через эффекты: фильтры FFmpeg и графы узлов. Один и тот же код у клипа, дорожки и слоя.
//!
//! Значения ручек меняются у работающих фильтров, поэтому ни анимация, ни движение ползунка
//! не обрывают звук. Заново цепочка собирается, только когда меняется сам набор эффектов.
//!
//! Фильтры FFmpeg считает процессор, граф — видеокарта. Между ними звук каждый раз копируется, поэтому узлы,
//! которым нужно идти без копий, складывают в один граф.
use super::on_card::{GraphRun, Listener, Urgency};
use crate::{
    decode::audio::channel_layout,
    error::{EngineError, Result},
    ff::graph::{FilterGraph, Node, Pulled},
    time::MediaTime,
    timeline::{AudioEffect, AudioFormat, Effects},
};
use ffmpeg_next::{
    format::{Sample, sample},
    frame,
};
use std::{
    mem::{Discriminant, discriminant, take},
    ops::Range,
};

mod feeding;
pub(super) use feeding::Fed;

/// Сколько отсчётов обрабатывать за раз. Ручки постоянны внутри такого куска, а 128 отсчётов —
/// меньше трёх миллисекунд: ступенек не слышно.
pub(super) const PORTION: usize = 128;
/// Секунды звука, которые фильтр вправе накопить, ничего не отдав. Больше — он сломан.
const PATIENCE_SECONDS: usize = 5;

/// Один фильтр эффекта.
struct Stage {
    filter: &'static str,
    /// Настройки, с которыми фильтр создаётся и которые не меняются.
    fixed: Vec<(&'static str, String)>,
    /// Настройки, которые FFmpeg разрешает менять на ходу.
    live: Vec<(&'static str, f64)>,
}

fn stage(filter: &'static str, live: &[(&'static str, f64)]) -> Stage {
    Stage {
        filter,
        fixed: Vec::new(),
        live: live.to_vec(),
    }
}

fn stages(effect: &AudioEffect, format: AudioFormat) -> Vec<Stage> {
    match effect {
        AudioEffect::Equalizer {
            low_db,
            mid_db,
            high_db,
        } => {
            let mut middle = stage("equalizer", &[("gain", *mid_db)]);
            middle.fixed = vec![
                ("frequency", "1000".into()),
                ("width_type", "o".into()), // ширина полосы в октавах
                ("width", "2".into()),
            ];
            vec![
                stage("bass", &[("gain", *low_db)]),
                middle,
                stage("treble", &[("gain", *high_db)]),
            ]
        }
        AudioEffect::Compressor {
            threshold_db,
            ratio,
        } => {
            // Порог FFmpeg принимает множителем, а не в децибелах.
            let threshold = 10f64.powf(threshold_db / 20.0).clamp(0.001, 1.0);
            let ratio = ratio.clamp(1.0, 20.0);
            vec![stage(
                "acompressor",
                &[("threshold", threshold), ("ratio", ratio)],
            )]
        }
        AudioEffect::NoiseReduction { strength } => {
            let reduction = (strength * 40.0).clamp(0.01, 97.0);
            // Фильтр копит окно и отдаёт звук на 1/40 секунды позже, не говоря об этом
            // в метках времени: лишнее начало отрезаем, иначе звук отстаёт от картинки.
            let delay = format.sample_rate / 80 * 2;
            let mut cut = stage("atrim", &[]);
            cut.fixed = vec![("start_sample", delay.to_string())];
            vec![stage("afftdn", &[("noise_reduction", reduction)]), cut]
        }
        AudioEffect::HighPass { frequency_hz } => {
            vec![stage("highpass", &[("frequency", *frequency_hz)])]
        }
        AudioEffect::LowPass { frequency_hz } => {
            vec![stage("lowpass", &[("frequency", *frequency_hz)])]
        }
        // Граф — отдельное звено: в цепочку фильтров он не попадает.
        AudioEffect::Graph(_) => Vec::new(),
    }
}

fn option_text(value: f64) -> String {
    format!("{value:.6}")
}

struct Chain {
    graph: FilterGraph,
    input: Node,
    output: Node,
    format: AudioFormat,
    /// Эффекты с теми значениями, которые сейчас стоят в фильтрах.
    effects: Vec<AudioEffect>,
    /// Узлы фильтров в порядке [`stages`] всех эффектов.
    nodes: Vec<Node>,
    /// Метка времени следующего поданного кадра.
    next_pts: i64,
}

impl Chain {
    fn new(format: AudioFormat, effects: &[AudioEffect]) -> Result<Self> {
        let mut graph = FilterGraph::new()?;
        let input = graph.add_audio_input(&packed_frame(format, &[]))?;
        let mut last = input;
        let mut append = |filter: &str, options: &[(&str, String)]| -> Result<Node> {
            let node = graph.add(filter, options)?;
            graph.link(last, node, 0 /* input_pad */)?;
            last = node;
            Ok(node)
        };
        let mut nodes = Vec::new();
        for stage in effects.iter().flat_map(|effect| stages(effect, format)) {
            let mut options = stage.fixed;
            let live = stage.live.iter();
            options.extend(live.map(|(key, value)| (*key, option_text(*value))));
            nodes.push(append(stage.filter, &options)?);
        }
        // Эффекты вправе сменить формат отсчётов; выход всегда один и тот же.
        append("aformat", &[("sample_fmts", "flt".into())])?;
        let output = append("abuffersink", &[])?;
        graph.configure()?;
        Ok(Self {
            graph,
            input,
            output,
            format,
            effects: effects.to_vec(),
            nodes,
            next_pts: 0,
        })
    }

    /// Ставит ручки фильтров по новым значениям того же набора эффектов.
    fn tune(&mut self, effects: &[AudioEffect]) -> Result<()> {
        if self.effects == effects {
            return Ok(());
        }
        let all = |list: &[AudioEffect]| -> Vec<Stage> {
            let format = self.format;
            list.iter().flat_map(|item| stages(item, format)).collect()
        };
        let (before, after) = (all(&self.effects), all(effects));
        for ((node, before), after) in self.nodes.iter().zip(before).zip(after) {
            for ((key, old), (_, new)) in before.live.iter().zip(&after.live) {
                if old != new {
                    self.graph.change_option(*node, key, &option_text(*new))?;
                }
            }
        }
        self.effects = effects.to_vec();
        Ok(())
    }

    /// Подаёт звук и дописывает в `ready` всё, что цепочка успела обработать.
    fn process(&mut self, samples: &[f32], ready: &mut Vec<f32>) -> Result<()> {
        let mut portion = packed_frame(self.format, samples);
        portion.set_pts(Some(self.next_pts));
        self.next_pts += portion.samples() as i64;
        self.graph.push(self.input, &portion)?;
        while let Pulled::Frame(processed) = self.graph.pull_audio(self.output)? {
            let count = processed.samples() * usize::from(self.format.channels);
            let bytes = &processed.data(0)[..count * size_of::<f32>()];
            let values = bytes.as_chunks().0.iter();
            ready.extend(values.map(|value| f32::from_ne_bytes(*value)));
        }
        Ok(())
    }
}

/// Кадр FFmpeg с отсчётами всех каналов вперемежку.
fn packed_frame(format: AudioFormat, samples: &[f32]) -> frame::Audio {
    let sample_format = Sample::F32(sample::Type::Packed);
    let layout = channel_layout(format.channels);
    if samples.is_empty() {
        // Без отсчётов кадр нужен только как описание формата: память под него не выделяется.
        let mut description = frame::Audio::empty();
        description.set_format(sample_format);
        description.set_channel_layout(layout);
        description.set_rate(format.sample_rate);
        return description;
    }
    let count = samples.len() / usize::from(format.channels.max(1));
    let mut portion = frame::Audio::new(sample_format, count, layout);
    portion.set_rate(format.sample_rate);
    let (targets, _) = portion.data_mut(0).as_chunks_mut();
    for (target, value) in targets.iter_mut().zip(samples) {
        *target = value.to_ne_bytes();
    }
    portion
}

/// Какой кусок звука нужен и чем его обработать.
pub(super) struct Request<'a> {
    pub(super) format: AudioFormat,
    /// Кто ждёт звук: от этого у графов зависит, что делать с опозданием.
    pub(super) listener: &'a Listener,
    pub(super) effects: &'a Effects<AudioEffect>,
    /// Момент проекта, от которого считаются отсчёты.
    pub(super) origin: MediaTime,
    /// Первый нужный отсчёт.
    pub(super) start: i64,
    /// Сколько значений нужно: отсчёты всех каналов вперемежку.
    pub(super) length: usize,
}

impl Request<'_> {
    fn channels(&self) -> usize {
        usize::from(self.format.channels.max(1))
    }

    /// Момент проекта, в который звучит отсчёт.
    fn moment(&self, sample: i64) -> MediaTime {
        let inside = MediaTime::from_samples(sample, self.format.sample_rate);
        self.origin.saturating_add(inside)
    }
}

/// Один и тот же кусок звука до эффектов и после них.
pub(super) struct Heard {
    pub(super) untouched: Vec<f32>,
    pub(super) processed: Vec<f32>,
}

/// Звено цепочки: стоящие подряд фильтры или один граф.
enum Link {
    Filters {
        /// Какие из эффектов набора это звено исполняет.
        effects: Range<usize>,
        chain: Chain,
    },
    Graph {
        effect: usize,
        run: Box<GraphRun>,
    },
}

impl Link {
    /// Пропускает кусок через звено со свежими значениями ручек.
    fn process(
        &mut self,
        effects: &[AudioEffect],
        sound: &[f32],
        ready: &mut Vec<f32>,
    ) -> Result<()> {
        match self {
            Self::Filters {
                effects: own,
                chain,
            } => {
                chain.tune(&effects[own.clone()])?;
                chain.process(sound, ready)
            }
            Self::Graph { effect, run } => {
                if let Some(AudioEffect::Graph(show)) = effects.get(*effect) {
                    run.show(show, ready)?;
                }
                Ok(run.process(sound, ready)?)
            }
        }
    }
}

/// Сколько отсчётов прогрева пропускать за раз.
const WARM_UP_FRAMES: i64 = 4096;

/// Идущий через эффекты звук. Фильтрам нужен звук вперёд: разница между прочитанным
/// и отданным копится здесь.
#[derive(Default)]
pub(super) struct EffectRun {
    links: Vec<Link>,
    /// Графы прошлого звучания: память видеокарты у них уже занята.
    idle: Vec<GraphRun>,
    kinds: Vec<Discriminant<AudioEffect>>,
    format: Option<(AudioFormat, Urgency)>,
    /// Звук до эффектов и после них, оба начиная с отсчёта `next_sample`.
    untouched: Vec<f32>,
    processed: Vec<f32>,
    next_sample: i64,
    /// Место, ради которого звенья собраны: всё до него — прогрев.
    heard_from: i64,
}

impl EffectRun {
    /// Забывает прочитанное: источник звука теперь другой.
    pub(super) fn forget(&mut self) {
        self.release_links();
        *self = Self {
            idle: take(&mut self.idle),
            ..Self::default()
        };
    }

    /// Разбирает цепочку. Графы остаются про запас: занимать видеопамять на каждый прыжок незачем.
    fn release_links(&mut self) {
        let graphs = self.links.drain(..).filter_map(|link| match link {
            Link::Graph { run, .. } => Some(*run),
            Link::Filters { .. } => None,
        });
        self.idle.extend(graphs);
    }

    /// Отдаёт следующий кусок. `pull` заполняет буфер исходным звуком с названного отсчёта.
    pub(super) fn read(
        &mut self,
        request: &Request<'_>,
        mut pull: impl FnMut(i64, &mut [f32]) -> Result<()>,
    ) -> Result<Heard> {
        let channels = request.channels();
        self.prepare(request)?;
        while self.next_sample < request.start {
            let frames = (request.start - self.next_sample).min(WARM_UP_FRAMES);
            let length = frames as usize * channels;
            self.fill(request, length, &mut pull)?;
            self.untouched.drain(..length);
            self.processed.drain(..length);
            self.next_sample += frames;
        }
        self.fill(request, request.length, &mut pull)?;
        self.next_sample = request.start + (request.length / channels) as i64;
        Ok(Heard {
            untouched: self.untouched.drain(..request.length).collect(),
            processed: self.processed.drain(..request.length).collect(),
        })
    }

    /// Читает исходный звук, пока готовых значений не наберётся `length`.
    fn fill(
        &mut self,
        request: &Request<'_>,
        length: usize,
        pull: &mut impl FnMut(i64, &mut [f32]) -> Result<()>,
    ) -> Result<()> {
        let channels = request.channels();
        while self.processed.len() < length {
            if self.is_stuck(request, length) {
                return Err(EngineError::InvalidRequest(
                    "звуковой эффект не отдаёт звук".into(),
                ));
            }
            // Без эффектов звук не дробится: ручкам меняться не у чего.
            let portion = if self.links.is_empty() {
                length - self.processed.len()
            } else {
                PORTION * channels
            };
            let mut portion = vec![0.0; portion];
            pull(self.read_sample(channels), &mut portion)?;
            self.accept(request, &portion)?;
        }
        Ok(())
    }

    /// Прочитано столько, что исправная цепочка `length` значений уже отдала бы.
    fn is_stuck(&self, request: &Request<'_>, length: usize) -> bool {
        let patience = PATIENCE_SECONDS * request.format.sample_rate as usize;
        let ahead = self.links.iter().map(|link| match link {
            Link::Filters { .. } => 0,
            Link::Graph { run, .. } => run.reads_ahead(),
        });
        let patience = (patience + ahead.sum::<usize>()) * request.channels();
        self.untouched.len() > length + patience
    }

    /// Отсчёт, до которого звук уже прочитан.
    fn read_sample(&self, channels: usize) -> i64 {
        self.next_sample + (self.untouched.len() / channels) as i64
    }

    /// Подстраивает цепочку под место чтения и набор эффектов. Если графам нужен прогрев, `next_sample` встаёт
    /// раньше места чтения.
    fn prepare(&mut self, request: &Request<'_>) -> Result<()> {
        let format = (request.format, request.listener.urgency);
        let is_same_format = self.format == Some(format);
        // Прогрев к этому месту мог уже начаться.
        let is_ready = is_same_format && self.next_sample.max(self.heard_from) == request.start;
        let continues = is_same_format && self.next_sample == request.start;
        let effects = request.effects.at(request.moment(request.start));
        let kinds: Vec<_> = effects.iter().map(discriminant).collect();
        if is_ready && self.kinds == kinds {
            return Ok(());
        }
        self.release_links();
        self.links = self.links_for(request, &effects)?;
        self.idle.clear();
        self.kinds = kinds;
        self.format = Some(format);
        self.next_sample = request.start;
        self.heard_from = request.start;
        self.processed.clear();
        let already_read = take(&mut self.untouched);
        let warm_up = self.warm_up();
        // Память графов новая и пустая. Где она на что-то влияет, место перечитывают с прогревом, как после прыжка:
        // иначе эхо, которое ещё звучит, оборвалось бы на полуслове.
        let continues = continues && warm_up == 0;
        if !continues {
            // До нуля звука нет: ни у монтажа, ни у клипа.
            let from = request.start.saturating_sub(warm_up).max(0);
            self.next_sample = from.min(request.start);
        }
        let origin = request.origin.to_samples(request.format.sample_rate);
        for link in &mut self.links {
            if let Link::Graph { run, .. } = link {
                run.begin(origin + self.next_sample, origin + request.start);
            }
        }
        if continues && !already_read.is_empty() {
            // Сменились только эффекты: прочитанное вперёд проходит через новые,
            // и файлы не приходится перематывать.
            self.accept(request, &already_read)?;
        }
        Ok(())
    }

    /// Собирает звенья: стоящие подряд фильтры — одной цепочкой, каждый граф — отдельно.
    fn links_for(&mut self, request: &Request<'_>, effects: &[AudioEffect]) -> Result<Vec<Link>> {
        let mut links = Vec::new();
        let mut from = 0;
        for (index, effect) in effects.iter().enumerate() {
            let AudioEffect::Graph(show) = effect else {
                continue;
            };
            links.extend(filters(request.format, effects, from..index)?);
            from = index + 1;
            let known = self.idle.iter().position(|run| run.plays(show));
            let run = match known.map(|at| self.idle.swap_remove(at)) {
                Some(run) => Box::new(run.reused(show, request.format, request.listener)?),
                None => Box::new(GraphRun::new(show, request.format, request.listener)?),
            };
            links.push(Link::Graph { effect: index, run });
        }
        links.extend(filters(request.format, effects, from..effects.len())?);
        Ok(links)
    }

    /// Сколько отсчётов надо прочитать до места пуска, чтобы все графы вошли в ход.
    fn warm_up(&self) -> i64 {
        let runs = self.links.iter().map(|link| match link {
            Link::Filters { .. } => 0,
            Link::Graph { run, .. } => run.warm_up(),
        });
        runs.fold(0, i64::saturating_add)
    }

    /// Причины, по которым новые версии графов не завелись. Прежние продолжают звучать.
    pub(super) fn take_complaints(&mut self) -> Vec<EngineError> {
        let runs = self.links.iter_mut().filter_map(|link| match link {
            Link::Filters { .. } => None,
            Link::Graph { run, .. } => run.take_complaint(),
        });
        runs.map(EngineError::from).collect()
    }

    fn accept(&mut self, request: &Request<'_>, samples: &[f32]) -> Result<()> {
        if self.links.is_empty() {
            self.processed.extend_from_slice(samples);
        } else {
            let first = self.read_sample(request.channels());
            let effects = request.effects.at(request.moment(first));
            let last = self.links.len() - 1;
            let mut passed = Vec::new();
            for (index, link) in self.links.iter_mut().enumerate() {
                let sound = if index == 0 { samples } else { &passed };
                if sound.is_empty() {
                    // Звено выше ещё копит звук вперёд: нижним работать не над чем.
                    break;
                }
                if index == last {
                    link.process(&effects, sound, &mut self.processed)?;
                } else {
                    let mut ready = Vec::new();
                    link.process(&effects, sound, &mut ready)?;
                    passed = ready;
                }
            }
        }
        self.untouched.extend_from_slice(samples);
        Ok(())
    }
}

/// Звено из фильтров; пустому куску набора звено не нужно.
fn filters(
    format: AudioFormat,
    effects: &[AudioEffect],
    own: Range<usize>,
) -> Result<Option<Link>> {
    if own.is_empty() {
        return Ok(None);
    }
    let chain = Chain::new(format, &effects[own.clone()])?;
    Ok(Some(Link::Filters {
        effects: own,
        chain,
    }))
}
