//! Слои звуковых эффектов: один слой меняет общий звук всех дорожек под ним.
//!
//! Фильтру нужен звук вперёд, поэтому слой держит свою стопку читателей и копит разницу
//! между прочитанным и отданным.
use super::{Faults, GAIN_STEP, Scene, Stack, passed_share};
use crate::{
    decode::audio::{append_effect, channel_layout},
    error::{EngineError, Result},
    ff::graph::{FilterGraph, Node, Pulled},
    time::MediaTime,
    timeline::{AudioEffect, AudioFormat, AudioLayer},
};
use ffmpeg_next::{
    format::{Sample, sample},
    frame,
};

/// Сколько отсчётов звука под слоем читать за раз.
const PORTION: usize = 512;
/// Секунды звука, которые фильтр вправе накопить, ничего не отдав. Больше — он сломан.
const PATIENCE_SECONDS: usize = 5;

/// Место слоя в стопке: высота дорожки и порядок на ней.
type Position = (usize, usize);

/// Докуда слышна стопка дорожек.
#[derive(Clone, Copy)]
pub(super) enum Ceiling {
    /// Весь монтаж.
    Open,
    /// Всё, что лежит под этим слоем.
    Under(Position),
}

impl Ceiling {
    pub(super) fn covers_clip(self, height: usize) -> bool {
        match self {
            Self::Open => true,
            Self::Under((layer_height, _)) => height < layer_height,
        }
    }

    fn covers_layer(self, position: Position) -> bool {
        match self {
            Self::Open => true,
            Self::Under(layer) => position < layer,
        }
    }
}

/// Кусок, на всём протяжении которого сверху лежит один и тот же слой.
pub(super) struct Stretch<'a> {
    pub(super) end: i64,
    pub(super) layer: Option<(Position, &'a AudioLayer)>,
}

pub(super) fn next_stretch<'a>(
    scene: Scene<'a>,
    ceiling: Ceiling,
    at: i64,
    end: i64,
    faults: &Faults,
) -> Stretch<'a> {
    let mut stretch = Stretch { end, layer: None };
    for (index, layer) in scene.timeline.audio_layers.iter().enumerate() {
        let position = (layer.height, index);
        if !ceiling.covers_layer(position) || faults.is_broken(layer.id) {
            continue;
        }
        let (from, to) = scene.samples(layer.range);
        for edge in [from, to] {
            if edge > at {
                stretch.end = stretch.end.min(edge);
            }
        }
        let is_topmost = stretch.layer.is_none_or(|(topmost, _)| position > topmost);
        if (from..to).contains(&at) && is_topmost {
            stretch.layer = Some((position, layer));
        }
    }
    stretch
}

/// Эффекты слоя одной цепочкой FFmpeg.
struct Chain {
    graph: FilterGraph,
    input: Node,
    output: Node,
    format: AudioFormat,
    /// Метка времени следующего поданного кадра.
    next_pts: i64,
}

impl Chain {
    fn new(format: AudioFormat, effects: &[AudioEffect]) -> Result<Self> {
        let mut graph = FilterGraph::new()?;
        let input = graph.add_audio_input(&packed_frame(format, &[]))?;
        let mut last = input;
        let mut append = |filter: &str, options: &[(&str, String)]| -> Result<()> {
            let node = graph.add(filter, options)?;
            graph.link(last, node, 0 /* input_pad */)?;
            last = node;
            Ok(())
        };
        for effect in effects {
            append_effect(effect, format, &mut append)?;
        }
        // Эффекты вправе сменить формат отсчётов; выход всегда один и тот же.
        append("aformat", &[("sample_fmts", "flt".into())])?;
        append("abuffersink", &[])?;
        let output = last;
        graph.configure()?;
        Ok(Self {
            graph,
            input,
            output,
            format,
            next_pts: 0,
        })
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

/// Слой, который сейчас звучит.
#[derive(Default)]
pub(super) struct OpenLayer {
    beneath: Stack,
    chain: Option<Chain>,
    effects: Vec<AudioEffect>,
    format: Option<AudioFormat>,
    /// Звук под слоем и он же после эффектов, оба начиная с отсчёта `next_sample`.
    untouched: Vec<f32>,
    processed: Vec<f32>,
    next_sample: i64,
}

impl OpenLayer {
    /// Записывает в `target` звук под слоем, изменённый его эффектами.
    pub(super) fn read(
        &mut self,
        scene: Scene<'_>,
        position: Position,
        layer: &AudioLayer,
        start: i64,
        target: &mut [f32],
        faults: &mut Faults,
    ) -> Result<()> {
        self.prepare(scene, layer, start)?;
        let channels = scene.channels();
        let patience = PATIENCE_SECONDS * scene.format.sample_rate as usize * channels;
        while self.processed.len() < target.len() {
            if self.untouched.len() > target.len() + patience {
                return Err(EngineError::InvalidRequest(
                    "звуковой эффект слоя не отдаёт звук".into(),
                ));
            }
            let ahead = (self.untouched.len() / channels) as i64;
            let mut portion = vec![0.0; PORTION * channels];
            self.beneath.render(
                scene,
                Ceiling::Under(position),
                start + ahead,
                &mut portion,
                faults,
            );
            self.accept(&portion)?;
        }
        self.blend(scene, layer, start, target);
        self.untouched.drain(..target.len());
        self.processed.drain(..target.len());
        self.next_sample = start + (target.len() / channels) as i64;
        Ok(())
    }

    /// Подстраивает цепочку под место чтения и нынешние эффекты слоя.
    fn prepare(&mut self, scene: Scene<'_>, layer: &AudioLayer, start: i64) -> Result<()> {
        let continues = self.format == Some(scene.format) && self.next_sample == start;
        if continues && self.effects == layer.effects {
            return Ok(());
        }
        self.chain = if layer.effects.is_empty() {
            None
        } else {
            Some(Chain::new(scene.format, &layer.effects)?)
        };
        self.effects.clone_from(&layer.effects);
        self.format = Some(scene.format);
        self.next_sample = start;
        self.processed.clear();
        let already_read = std::mem::take(&mut self.untouched);
        if continues && !already_read.is_empty() {
            // Сменились только эффекты: прочитанное вперёд проходит через новые,
            // и файлы под слоем не приходится перематывать на каждый шаг ползунка.
            self.accept(&already_read)?;
        }
        Ok(())
    }

    fn accept(&mut self, samples: &[f32]) -> Result<()> {
        self.untouched.extend_from_slice(samples);
        match &mut self.chain {
            Some(chain) => chain.process(samples, &mut self.processed),
            None => {
                self.processed.extend_from_slice(samples);
                Ok(())
            }
        }
    }

    /// Смешивает исходный звук с обработанным: по краям слоя его сила нарастает и убывает.
    fn blend(&self, scene: Scene<'_>, layer: &AudioLayer, start: i64, target: &mut [f32]) {
        let rate = scene.format.sample_rate;
        let step = GAIN_STEP * scene.channels();
        for (index, block) in target.chunks_mut(step).enumerate() {
            let at = MediaTime::from_samples(start + (index * GAIN_STEP) as i64, rate);
            let gain = layer.style.gain_at(at);
            let strength = strength_at(layer, at);
            let from = index * step;
            let before = &self.untouched[from..from + block.len()];
            let after = &self.processed[from..from + block.len()];
            for ((sum, before), after) in block.iter_mut().zip(before).zip(after) {
                *sum = before + (after * gain - before) * strength;
            }
        }
    }
}

fn strength_at(layer: &AudioLayer, at: MediaTime) -> f32 {
    let inside = at.saturating_sub(layer.range.start);
    let left = layer.range.end.saturating_sub(at);
    (passed_share(inside, layer.fade_in) * passed_share(left, layer.fade_out)) as f32
}
