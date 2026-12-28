//! Проба чужого узла до того, как его услышат: собирается ли он, те ли у него входы и что он делает с обычным
//! звуком. Идёт фоновой полосой и только там, где можно ждать.
use super::{
    convoy::{Convoy, Haste},
    failure::{FaultReason, GraphFailure, NodeFault},
    line::{Answer, CardLine, Cargo},
    places::sample_rate,
    settings::GraphSettings,
    workshop::{Card, PreparedGraph, compile_carrier, compile_passes},
};
use gpu::{Gpu, Lane};
use property::KnobKind;
use sound::{
    Block, Direction, Generation, Graph, Knob, Layout, Link, Node, NodeKey, Note, NoteId, Origin,
    Passage, Pitch, PlayedScore, Score, Strike, Timing, TimingError, TimingRequest,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Что показала проба.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NodeTrial {
    /// Самый громкий отсчёт на заводских ручках.
    pub loudest: f32,
    /// Сколько самое большее шёл один блок вместе с отправкой и ожиданием.
    pub slowest_block: Duration,
}

/// На чём пробуют: частоты и длины блоков, которые встретятся на самом деле. Первый блок короткий, чтобы на
/// стыке было видно память узла.
const RATES: [u32; 2] = [44_100, 48_000];
const BLOCKS: [u32; 4] = [64, 256, 1000, 1024];
const CHANNELS: u16 = 2;
const KEY: NodeKey = NodeKey(0);

/// Где стоят все ручки узла.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setting {
    Factory,
    Least,
    Most,
}

impl Setting {
    const ALL: [Self; 3] = [Self::Factory, Self::Least, Self::Most];

    const fn told(self) -> &'static str {
        match self {
            Self::Factory => "with factory settings",
            Self::Least => "with every knob at its least",
            Self::Most => "with every knob at its most",
        }
    }

    /// Число ручки в её единицах. У списка это номер варианта, у выключателя — ноль или один.
    fn value(self, knob: &Knob) -> f32 {
        let factory = sound::signal(knob, &knob.default()).unwrap_or(0.0);
        let [usual, least, most] = match knob.kind() {
            KnobKind::Number(number) => {
                let limits = number.limits();
                [number.default(), limits.least, limits.most]
            }
            KnobKind::Choice(choice) => {
                let last = choice.options().len().saturating_sub(1);
                [factory, 0.0, last as f32]
            }
            _ => [factory, 0.0, 1.0],
        };
        match self {
            Self::Factory => usual,
            Self::Least => least,
            Self::Most => most,
        }
    }
}

pub(super) fn try_node(
    gpu: &Gpu,
    node: &Node,
    settings: &GraphSettings,
) -> Result<NodeTrial, GraphFailure> {
    let fault = |reason| NodeFault {
        node: node.id(),
        reason,
    };
    let graph = alone(node);
    let checked = Arc::new(graph.check()?);
    let card = Card {
        gpu: gpu.clone(),
        passes: compile_passes(gpu, &checked, settings)?,
        carrier: compile_carrier(gpu)?,
    };
    let prepared = PreparedGraph::from_parts(graph, checked, Some(card), *settings);
    let mut trial = NodeTrial::default();
    let mut unfit = None;
    let mut is_heard = false;
    for hertz in RATES {
        for setting in Setting::ALL {
            match play(&prepared, hertz, setting) {
                Ok(Played { loudest, slowest }) => {
                    is_heard = true;
                    trial.slowest_block = trial.slowest_block.max(slowest);
                    if setting == Setting::Factory {
                        trial.loudest = trial.loudest.max(loudest);
                    }
                }
                Err(Stop::Unfit(error)) => unfit = Some(error),
                Err(Stop::Fault(reason)) => return Err(fault(reason).into()),
                Err(Stop::Failure(failure)) => return Err(failure),
            }
        }
    }
    let limit = settings.loudest();
    if trial.loudest > limit {
        let reason = FaultReason::TooLoud {
            peak: format!("{:.1}", trial.loudest),
            limit: format!("{limit:.1}"),
            when: Setting::Factory.told().into(),
        };
        return Err(fault(reason).into());
    }
    match unfit {
        // Узел вправе работать только на своих частотах, но хоть на одной обычной — обязан.
        Some(error) if !is_heard => Err(fault(FaultReason::Format(error)).into()),
        _ => Ok(trial),
    }
}

/// Граф из одного узла, у которого во все входы идёт звук снаружи.
fn alone(node: &Node) -> Graph {
    let links = node.inputs().iter().map(|port| Link {
        from: Origin::Entry,
        to: KEY,
        port: port.id,
        passage: Passage::Instant,
    });
    Graph {
        links: links.collect(),
        nodes: vec![(KEY, node.clone())],
        exit: KEY,
    }
}

enum Stop {
    /// Узел не работает в этом формате, и это не его вина.
    Unfit(TimingError),
    Fault(FaultReason),
    Failure(GraphFailure),
}

impl From<gpu::GpuError> for Stop {
    fn from(error: gpu::GpuError) -> Self {
        Self::Failure(error.into())
    }
}

struct Played {
    loudest: f32,
    slowest: Duration,
}

fn play(graph: &PreparedGraph, hertz: u32, setting: Setting) -> Result<Played, Stop> {
    let Some(card) = graph.card() else {
        return Err(Stop::Failure(GraphFailure::NeedsCard(KEY)));
    };
    let (settings, checked) = (graph.settings(), graph.checked());
    let rate = sample_rate(hertz);
    let node = &checked.steps()[0].node;
    let mut score = Score::default()
        .with_strikes(KEY, strikes())
        .plus_notes(KEY, notes());
    for knob in node.knobs() {
        score = score.with_knob(KEY, knob.id(), setting.value(knob));
    }
    let score = PlayedScore::new(checked, &score, rate, settings.quiet());
    let request = TimingRequest {
        rate,
        channels: CHANNELS,
        shortest_block: super::settings::SHORTEST_BLOCK,
        quiet: settings.quiet(),
        peaks: &|key, knob| score.peak(key, knob),
    };
    let timing = Timing::measure(checked, &request).map_err(Stop::Unfit)?;
    let mut line = CardLine::new(graph, card, timing, CHANNELS)?;
    let convoy = Convoy::on_lane(Lane::Background);
    let mut played = Played {
        loudest: 0.0,
        slowest: Duration::ZERO,
    };
    let mut told = Vec::new();
    let mut first_frame = 0;
    for frames in BLOCKS {
        let block = Block {
            first_frame,
            frames: frames.min(line.longest_block()),
            rate,
            layout: Layout::interleaved(CHANNELS),
            direction: Direction::Forward,
            generation: Generation::default(),
            onset: sound::Onset::default(),
        };
        first_frame = block.end();
        let entry = test_sound(&block);
        let (began, patience) = (Instant::now(), settings.file.patience);
        let cargo = Cargo {
            block: &block,
            score: &score,
            entry: &entry,
            patience,
            haste: Haste::Sounding,
            snapshot: None,
        };
        let slot = line.submit(card, &convoy, cargo)?;
        let answer = slot.map(|slot| line.take(card, &convoy, slot, patience, &mut told));
        if answer.transpose()? != Some(Answer::Taken) {
            return Err(Stop::Fault(FaultReason::TooSlow(setting.told().into())));
        }
        played.slowest = played.slowest.max(began.elapsed());
        if !told.iter().all(|sample| sample.is_finite()) {
            let when = format!("at {hertz} Hz {}", setting.told());
            return Err(Stop::Fault(FaultReason::NotANumber(when)));
        }
        played.loudest = told
            .iter()
            .fold(played.loudest, |top, one| top.max(one.abs()));
    }
    Ok(played)
}

/// Удары в начале, на стыке первых блоков и посреди третьего. Входа ударов у узла может и не быть.
fn strikes() -> Vec<Strike> {
    let rate = sample_rate(RATES[1]);
    let places = [0, i64::from(BLOCKS[0]), 700];
    let strikes = (0..).zip(places).map(|(id, frame)| Strike {
        id,
        at: rate.start_of(frame),
        strength: 1.0,
    });
    strikes.collect()
}

/// Те же места для нот: низкая, средняя и высокая, одна поверх другой. Последнюю отпускают уже за концом пробы.
fn notes() -> Vec<Note> {
    let rate = sample_rate(RATES[1]);
    let notes = [
        (0, 300, 36.0),
        (i64::from(BLOCKS[0]), 1000, 60.0),
        (700, 5000, 96.0),
    ];
    let notes = (0..).zip(notes).map(|(number, (from, to, pitch))| {
        let [from, to] = [from, to].map(|frame| rate.start_of(frame));
        Note::new(NoteId::once(number), from, to, Pitch(pitch))
    });
    notes.collect()
}

/// Щелчок, тишина и шум вполголоса: на импульсе видны хвосты, на тишине — деление на ноль, на шуме — запас.
fn test_sound(block: &Block) -> Vec<f32> {
    let channels = block.layout.channels();
    let mut noise = 0x2545_f491u32;
    let sound = block.places().flat_map(|frame| {
        let sample = match frame {
            0 => 0.5,
            1..=319 => 0.0,
            _ => {
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                (noise >> 8) as f32 / 16_777_216.0 * 0.5 - 0.25
            }
        };
        std::iter::repeat_n(sample, channels)
    });
    sound.collect()
}
