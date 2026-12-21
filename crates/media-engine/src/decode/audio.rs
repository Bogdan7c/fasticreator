//! Звук одного файла: точный старт, эффекты и скорость, на выходе f32 стерео.
//!
//! Цепочка FFmpeg начинается ровно с нужного отсчёта, поэтому куски, прочитанные подряд
//! и после прыжка, совпадают до отсчёта.
use crate::{
    error::{EngineError, Result, StreamKind},
    ff::graph::{FilterGraph, Node, Pulled},
    time::MediaTime,
    timeline::{AudioEffect, AudioFormat, PlaybackSpeed},
};
use ffmpeg_next::{Error, Packet, Rational, codec, ffi, format, frame, media};
use std::path::{Path, PathBuf};

/// Декодеру с перекрытием блоков (AAC, Opus) нужен разгон до точки старта.
const DECODER_PREROLL: MediaTime = MediaTime::from_ticks(crate::time::TICKS_PER_SECOND / 5);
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
    path: PathBuf,
    shape: AudioShape,
    input: format::context::Input,
    decoder: codec::decoder::Audio,
    stream_index: usize,
    time_base: Rational,
    origin_pts: i64,
    /// Момент исходника, с которого начинается выход цепочки.
    chain_start: MediaTime,
    chain: Option<Chain>,
    /// Обработанные, но ещё не отданные отсчёты всех каналов вперемежку.
    ready: Vec<f32>,
    /// Сколько значений `ready` уже отдано.
    consumed: usize,
    finished: bool,
}

// SAFETY: контексты FFmpeg не привязаны к потоку создания, а доступ идёт только через `&mut`.
unsafe impl Send for AudioReader {}

impl AudioReader {
    pub(crate) fn open(path: &Path, shape: AudioShape) -> Result<Self> {
        crate::ff::ensure_initialized()?;
        let input = format::input(path).map_err(|error| EngineError::open(path, error))?;
        let stream =
            input
                .streams()
                .best(media::Type::Audio)
                .ok_or_else(|| EngineError::NoStream {
                    path: path.to_owned(),
                    kind: StreamKind::Audio,
                })?;
        let stream_index = stream.index();
        let time_base = stream.time_base();
        let mut decoder = codec::context::Context::from_parameters(stream.parameters())
            .map_err(|error| EngineError::open(path, error))?
            .decoder();
        decoder.set_packet_time_base(time_base);
        let decoder = decoder
            .audio()
            .map_err(|error| EngineError::open(path, error))?;
        let origin_pts = super::stream_origin(&input, time_base);
        Ok(Self {
            path: path.to_owned(),
            shape,
            input,
            decoder,
            stream_index,
            time_base,
            origin_pts,
            chain_start: MediaTime::ZERO,
            chain: None,
            ready: Vec::new(),
            consumed: 0,
            finished: false,
        })
    }

    pub(crate) fn shape(&self) -> &AudioShape {
        &self.shape
    }

    /// Ставит чтение на момент исходника `at`.
    pub(crate) fn seek(&mut self, at: MediaTime) -> Result<()> {
        let from = at.saturating_sub(DECODER_PREROLL).max(MediaTime::ZERO);
        let pts = self
            .origin_pts
            .saturating_add(from.to_stream_units(self.time_base));
        // SAFETY: контекст открыт, номер потока получен из него же.
        let status = unsafe {
            ffi::avformat_seek_file(
                self.input.as_mut_ptr(),
                self.stream_index as i32,
                i64::MIN,
                pts,
                pts,
                ffi::AVSEEK_FLAG_BACKWARD,
            )
        };
        if status < 0 {
            return Err(EngineError::decode(&self.path, Error::from(status)));
        }
        self.decoder.flush();
        self.chain = None;
        self.chain_start = at;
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
        match self.decode_next()? {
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

    fn feed(&mut self, mut decoded: frame::Audio) -> Result<()> {
        let sample_rate = decoded.rate();
        let at = MediaTime::from_stream_units(
            decoded
                .timestamp()
                .unwrap_or(self.origin_pts)
                .saturating_sub(self.origin_pts),
            self.time_base,
        );
        // Ноль цепочки — точка старта; разгон получает отрицательное время и отрезается.
        decoded.set_pts(Some(
            at.saturating_sub(self.chain_start).to_samples(sample_rate),
        ));
        let chain = match &mut self.chain {
            Some(chain) => chain,
            None => self.chain.insert(build_chain(&decoded, &self.shape)?),
        };
        chain.graph.push(chain.input, &decoded)
    }

    fn decode_next(&mut self) -> Result<Option<frame::Audio>> {
        let mut decoded = frame::Audio::empty();
        loop {
            match self.decoder.receive_frame(&mut decoded) {
                Ok(()) => return Ok(Some(decoded)),
                Err(Error::Eof) => return Ok(None),
                Err(Error::Other { errno }) if errno == ffi::EAGAIN => {}
                Err(error) => return Err(EngineError::decode(&self.path, error)),
            }
            let mut packet = Packet::empty();
            let sent = match packet.read(&mut self.input) {
                Ok(()) if packet.stream() != self.stream_index => continue,
                Ok(()) => self.decoder.send_packet(&packet),
                Err(Error::Eof) => self.decoder.send_eof(),
                Err(error) => return Err(EngineError::decode(&self.path, error)),
            };
            match sent {
                // Один битый пакет не должен обрывать весь клип.
                Ok(()) | Err(Error::InvalidData | Error::Eof) => {}
                Err(error) => return Err(EngineError::decode(&self.path, error)),
            }
        }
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
        append_effect(effect, &mut append)?;
    }
    for tempo in tempo_steps(shape.speed.as_f64()) {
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

fn append_effect(
    effect: &AudioEffect,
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
        AudioEffect::NoiseReduction { strength } => append(
            "afftdn",
            &[(
                "noise_reduction",
                (strength * 40.0).clamp(0.01, 97.0).to_string(),
            )],
        ),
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
