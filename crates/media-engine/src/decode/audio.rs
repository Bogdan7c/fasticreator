//! Звук одного файла: точный старт, эффекты и скорость, на выходе f32 стерео.
//!
//! Цепочка FFmpeg начинается ровно с нужного отсчёта, поэтому куски, прочитанные подряд
//! и после прыжка, совпадают до отсчёта.
use super::audio_source::{BackwardSound, SoundSource, SoundStream};
use crate::{
    error::Result,
    ff::graph::{FilterGraph, Node, Pulled},
    time::MediaTime,
    timeline::{AudioEffect, AudioFormat, PlaybackSpeed},
};
use ffmpeg_next::{ChannelLayout, frame};
use std::path::Path;

/// Пределы одного узла `atempo`; за ними узлы ставятся цепочкой.
const TEMPO_STEP: std::ops::RangeInclusive<f64> = 0.5..=8.0;

/// Как обработать звук файла.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AudioShape {
    pub(crate) format: AudioFormat,
    pub(crate) speed: PlaybackSpeed,
    pub(crate) effects: Vec<AudioEffect>,
}

struct Chain {
    graph: FilterGraph,
    input: Node,
    output: Node,
}

pub(crate) struct AudioReader {
    shape: AudioShape,
    source: SoundSource,
    chain: Option<Chain>,
    /// Обработанные, но ещё не отданные отсчёты всех каналов вперемежку.
    ready: Vec<f32>,
    /// Сколько значений `ready` уже отдано.
    consumed: usize,
    finished: bool,
}

impl AudioReader {
    pub(crate) fn open(path: &Path, shape: AudioShape) -> Result<Self> {
        let source = if shape.speed.is_backward() {
            SoundSource::Backward(BackwardSound::open(path, shape.format)?)
        } else {
            SoundSource::Forward(SoundStream::open(path)?)
        };
        Ok(Self {
            shape,
            source,
            chain: None,
            ready: Vec::new(),
            consumed: 0,
            finished: false,
        })
    }

    pub(crate) fn shape(&self) -> &AudioShape {
        &self.shape
    }

    /// Ставит чтение на момент исходника `at`; обратный ход пойдёт от него к началу файла.
    pub(crate) fn seek(&mut self, at: MediaTime) -> Result<()> {
        self.source.start_at(at)?;
        self.chain = None;
        self.ready.clear();
        self.consumed = 0;
        self.finished = false;
        Ok(())
    }

    /// Заполняет `target` следующими отсчётами. За концом файла — тишина;
    /// возвращает, сколько значений взято из файла.
    pub(crate) fn read(&mut self, target: &mut [f32]) -> Result<usize> {
        while self.ready.len() - self.consumed < target.len() && !self.finished {
            self.produce()?;
        }
        let available = (self.ready.len() - self.consumed).min(target.len());
        let (from_file, silence) = target.split_at_mut(available);
        from_file.copy_from_slice(&self.ready[self.consumed..self.consumed + available]);
        silence.fill(0.0);
        self.consumed += available;
        // Отданное выбрасываем крупными кусками, чтобы не сдвигать память на каждый вызов.
        if self.consumed > self.ready.len() / 2 {
            self.ready.drain(..self.consumed);
            self.consumed = 0;
        }
        Ok(available)
    }

    /// Один шаг работы: забрать готовое из цепочки либо подать в неё ещё кадр.
    fn produce(&mut self) -> Result<()> {
        if let Some(chain) = &mut self.chain {
            match chain.graph.pull_audio(chain.output)? {
                Pulled::Frame(processed) => {
                    let count = processed.samples() * usize::from(self.shape.format.channels);
                    let bytes = &processed.data(0)[..count * size_of::<f32>()];
                    self.ready.extend(
                        bytes
                            .as_chunks()
                            .0
                            .iter()
                            .map(|sample| f32::from_ne_bytes(*sample)),
                    );
                    return Ok(());
                }
                Pulled::Finished => {
                    self.finished = true;
                    return Ok(());
                }
                Pulled::NeedsInput => {}
            }
        }
        match self.source.next()? {
            Some(decoded) => self.feed(decoded),
            None => {
                match &mut self.chain {
                    Some(chain) => chain.graph.finish_input(chain.input)?,
                    // В файле не нашлось ни одного кадра после точки старта.
                    None => self.finished = true,
                }
                Ok(())
            }
        }
    }

    fn feed(&mut self, decoded: frame::Audio) -> Result<()> {
        let chain = match &mut self.chain {
            Some(chain) => chain,
            None => self.chain.insert(build_chain(&decoded, &self.shape)?),
        };
        chain.graph.push(chain.input, &decoded)
    }
}

/// Раскладка каналов общего звука: моно или стерео.
pub(crate) fn channel_layout(channels: u16) -> ChannelLayout {
    if channels == 1 {
        ChannelLayout::MONO
    } else {
        ChannelLayout::STEREO
    }
}

/// Имя раскладки каналов для FFmpeg.
pub(crate) fn channel_layout_name(channels: u16) -> &'static str {
    if channels == 1 { "mono" } else { "stereo" }
}

fn build_chain(sample: &frame::Audio, shape: &AudioShape) -> Result<Chain> {
    let mut graph = FilterGraph::new()?;
    let input = graph.add_audio_input(sample)?;
    let mut last = input;
    let mut append = |filter: &str, options: &[(&str, String)]| -> Result<()> {
        let node = graph.add(filter, options)?;
        graph.link(last, node, 0)?;
        last = node;
        Ok(())
    };
    append("atrim", &[("start_pts", "0".into())])?;
    append(
        "aresample",
        &[
            ("sample_rate", shape.format.sample_rate.to_string()),
            // Дырки в звуке и поздний старт заполняются тишиной, а не сдвигают всё остальное.
            ("async", "1".into()),
            ("first_pts", "0".into()),
        ],
    )?;
    append(
        "aformat",
        &[
            ("sample_fmts", "flt".into()),
            (
                "channel_layouts",
                channel_layout_name(shape.format.channels).into(),
            ),
        ],
    )?;
    for effect in &shape.effects {
        append_effect(effect, shape.format, &mut append)?;
    }
    for tempo in tempo_steps(shape.speed.as_f64().abs()) {
        append("atempo", &[("tempo", format!("{tempo:.6}"))])?;
    }
    // Эффекты вправе сменить формат отсчётов; выход всегда один и тот же.
    append("aformat", &[("sample_fmts", "flt".into())])?;
    append("abuffersink", &[])?;
    let output = last;
    graph.configure()?;
    Ok(Chain {
        graph,
        input,
        output,
    })
}

/// Ставит в цепочку узлы одного эффекта. Время звука эффект не сдвигает.
pub(crate) fn append_effect(
    effect: &AudioEffect,
    format: AudioFormat,
    append: &mut impl FnMut(&str, &[(&str, String)]) -> Result<()>,
) -> Result<()> {
    match effect {
        AudioEffect::Equalizer {
            low_db,
            mid_db,
            high_db,
        } => {
            append("bass", &[("gain", low_db.to_string())])?;
            append(
                "equalizer",
                &[
                    ("frequency", "1000".into()),
                    ("width_type", "o".into()), // ширина полосы в октавах
                    ("width", "2".into()),
                    ("gain", mid_db.to_string()),
                ],
            )?;
            append("treble", &[("gain", high_db.to_string())])
        }
        AudioEffect::Compressor {
            threshold_db,
            ratio,
        } => append(
            "acompressor",
            &[
                // Порог FFmpeg принимает множителем, а не в децибелах.
                (
                    "threshold",
                    format!("{:.6}", 10f64.powf(threshold_db / 20.0).clamp(0.001, 1.0)),
                ),
                ("ratio", ratio.clamp(1.0, 20.0).to_string()),
            ],
        ),
        AudioEffect::NoiseReduction { strength } => {
            append(
                "afftdn",
                &[(
                    "noise_reduction",
                    (strength * 40.0).clamp(0.01, 97.0).to_string(),
                )],
            )?;
            // Фильтр копит окно и отдаёт звук на 1/40 секунды позже, не говоря об этом
            // в метках времени: лишнее начало отрезаем, иначе звук отстаёт от картинки.
            let delay = format.sample_rate / 80 * 2;
            append("atrim", &[("start_sample", delay.to_string())])
        }
        AudioEffect::HighPass { frequency_hz } => {
            append("highpass", &[("frequency", frequency_hz.to_string())])
        }
        AudioEffect::LowPass { frequency_hz } => {
            append("lowpass", &[("frequency", frequency_hz.to_string())])
        }
    }
}

/// Разбивает скорость на шаги, посильные `atempo`. Обычная скорость шагов не требует.
fn tempo_steps(speed: f64) -> Vec<f64> {
    let mut steps = Vec::new();
    let mut rest = speed.clamp(0.01, 100.0);
    while !TEMPO_STEP.contains(&rest) {
        let step = if rest < 1.0 {
            *TEMPO_STEP.start()
        } else {
            *TEMPO_STEP.end()
        };
        steps.push(step);
        rest /= step;
    }
    if (rest - 1.0).abs() > 1e-6 {
        steps.push(rest);
    }
    steps
}
