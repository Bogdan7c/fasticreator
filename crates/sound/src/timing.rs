//! Время графа: на сколько каждый узел опаздывает, как выровнять параллельные ветви и сколько звучит хвост.
//!
//! Номер отсчёта в проекте и место, на котором его считают, — разные вещи. Узел, стоящий после опоздавшего,
//! в отсчёте `raw` обрабатывает звук проекта `raw − shift`, поэтому автоматика и удары ложатся на тот самый
//! звук, на который их поставили. Ветви выравнивает не отдельный узел, а провод: следующий узел читает
//! звук прошлого на `delay` отсчётов раньше.
use crate::{
    graph::{CheckedGraph, NodeKey, Passage, Source, Step, Wire},
    node::{Extent, Lasting, Length, MemoryShape, Node, RingLength, greatest_signal},
    score::PlayedScore,
    settling::Settling,
    time::SampleRate,
};
use property::Id;
use thiserror::Error;

/// Наибольшие значения ручек узла за всё звучание или за нужную его часть.
pub type GraphPeaks<'a> = &'a dyn Fn(NodeKey, Id) -> f32;

/// Время одного узла в отсчётах.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepTiming {
    /// На сколько место счёта впереди звука проекта, который узел сейчас обрабатывает.
    pub shift: u32,
    /// На сколько его собственный ответ отстаёт от этого места.
    pub latency: u32,
    /// Задержка каждого входа по порядку: столько отсчётов назад лежит нужный звук источника.
    pub delays: Vec<u32>,
    /// На сколько отсчётов вперёд от нужного места вход ещё известен.
    pub ahead: u32,
}

/// Время всего графа на одной частоте.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timing {
    pub rate: SampleRate,
    pub steps: Vec<StepTiming>,
    /// На сколько выход отстаёт от входа. Компенсирует это тот, кто зовёт граф.
    pub latency: u32,
    /// Сколько звука до нужного места надо пропустить через граф, чтобы он звучал как после сплошного чтения.
    pub warm_up: Lasting,
    /// Сколько граф звучит после конца входа.
    pub tail: Lasting,
    /// Самый длинный блок, который можно считать за раз: длиннее обратная связь не позволит.
    pub longest_block: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum TimingError {
    #[error("node {node} does not work at {hertz} Hz")]
    Rate { node: NodeKey, hertz: u32 },
    #[error("node {node} does not work with {channels} channels")]
    Channels { node: NodeKey, channels: u16 },
    #[error("node {node} delays the sound for too long")]
    TooLong { node: NodeKey },
    #[error("the delay in the circle through node {node} is shorter than {needs} frames")]
    CircleTooShort { node: NodeKey, needs: u32 },
}

/// Дольше этого звук внутри графа не выравнивают: столько пришлось бы держать в видеопамяти на каждую ветвь.
/// Это предел памяти, а не настройка: настоящие узлы опаздывают на миллисекунды.
const LONGEST_DELAY: u32 = 1 << 21;

/// Что нужно знать, чтобы посчитать время графа.
#[derive(Clone, Copy)]
pub struct TimingRequest<'a> {
    pub rate: SampleRate,
    pub channels: u16,
    /// Короче этого блоки не дробят. Если обратная связь требует короче, граф не годится.
    pub shortest_block: u32,
    /// Доля громкости, ниже которой звука уже не слышно.
    pub quiet: f32,
    pub peaks: GraphPeaks<'a>,
}

/// Что накопилось на выходе узла.
#[derive(Clone)]
struct Reached {
    latency: u32,
    warm_up: Settling,
    tail: Settling,
}

const ENTRY: Reached = Reached {
    latency: 0,
    warm_up: Settling::NONE,
    tail: Settling::NONE,
};

impl Timing {
    pub fn measure(graph: &CheckedGraph, request: &TimingRequest<'_>) -> Result<Self, TimingError> {
        let mut reached: Vec<Reached> = Vec::with_capacity(graph.steps().len());
        let mut arrivals = Vec::with_capacity(graph.steps().len());
        for step in graph.steps() {
            check_format(step, request)?;
            let (arrival, own) = reach(step, &reached, request)?;
            arrivals.push(arrival);
            reached.push(own);
        }
        let own = graph.steps().iter().map(|step| step.node.longest_block());
        let mut longest_block = own.min().unwrap_or(u32::MAX);
        let mut steps = Vec::with_capacity(graph.steps().len());
        for (place, (step, arrival)) in graph.steps().iter().zip(arrivals).enumerate() {
            let own = measured(step, arrival, &reached, request)?;
            for (wire, delay) in step.wires.iter().zip(&own.delays) {
                // Источник, который считается не раньше самого узла, успел записать только прошлые блоки.
                let is_late =
                    matches!(wire, Some(Wire { source: Source::Step(from), .. }) if *from >= place);
                if is_late {
                    longest_block = longest_block.min(delay.saturating_sub(own.ahead));
                }
            }
            if longest_block < request.shortest_block {
                return Err(TimingError::CircleTooShort {
                    node: step.key,
                    needs: request.shortest_block,
                });
            }
            steps.push(own);
        }
        let exit = &reached[graph.exit()];
        let settles = settles_in(graph, request.rate);
        Ok(Self {
            rate: request.rate,
            steps,
            latency: exit.latency,
            warm_up: exit.warm_up.lasting(request.quiet).plus(settles),
            tail: exit.tail.lasting(request.quiet).plus(settles),
            longest_block,
        })
    }

    /// Прогрев до отсчёта `place` по тем значениям ручек, которые стоят перед ним, а не по самым большим за весь проект.
    /// Долгое эхо, которое было минуту назад, сюда уже не доходит. Длиннее [`Self::warm_up`] ответ не бывает.
    pub fn warm_up_before(
        &self,
        graph: &CheckedGraph,
        score: &PlayedScore,
        quiet: f32,
        place: i64,
    ) -> Lasting {
        let needed = |within: Lasting| {
            let latency = i64::from(self.latency);
            let from = within.frames().map_or(0, |frames| {
                place - i64::try_from(frames).unwrap_or(i64::MAX).min(place) - latency
            });
            let places = from.min(place)..=place;
            let request = TimingRequest {
                rate: self.rate,
                channels: 1,
                shortest_block: 1,
                quiet,
                peaks: &|key, knob| score.peak_within(key, knob, &places),
            };
            warm_up_of(graph, &request).unwrap_or(self.warm_up)
        };
        // Чем длиннее прогрев, тем больше ручек в него попадает, и он вправе вырасти ещё. Годится первая длина, которой
        // хватает самой себе: ручки внутри неё ни разу не выше тех, по которым она посчитана.
        let mut known = needed(Lasting::NONE);
        for _ in 0..LENGTHENINGS {
            let longer = needed(known);
            if longer <= known {
                return known.min(self.warm_up);
            }
            known = longer;
        }
        self.warm_up
    }

    /// Сколько отсчётов выхода узла обязано лежать в памяти, чтобы их застали все читатели.
    pub fn ring_length(&self, graph: &CheckedGraph, source: Source, block: u32) -> u32 {
        let wires = graph.steps().iter().zip(&self.steps);
        let kept = wires.flat_map(|(step, timing)| {
            let ports = step.node.inputs().iter().zip(&step.wires);
            ports
                .zip(&timing.delays)
                .filter(|((_, wire), _)| wire.is_some_and(|wire| wire.source == source))
                .map(|((port, _), delay)| delay + port.history)
        });
        block + kept.max().unwrap_or(0)
    }
}

/// Столько раз прогрев вправе вырасти, пока ищут его длину. Дальше проще взять самый длинный.
const LENGTHENINGS: usize = 16;

fn warm_up_of(graph: &CheckedGraph, request: &TimingRequest<'_>) -> Option<Lasting> {
    let mut reached: Vec<Reached> = Vec::with_capacity(graph.steps().len());
    for step in graph.steps() {
        let (_, own) = reach(step, &reached, request).ok()?;
        reached.push(own);
    }
    let settles = settles_in(graph, request.rate);
    let own = &reached[graph.exit()].warm_up;
    Some(own.lasting(request.quiet).plus(settles))
}

fn check_format(step: &Step, request: &TimingRequest<'_>) -> Result<(), TimingError> {
    let hertz = request.rate.hertz();
    if !step.node.rates().contains(&hertz) {
        return Err(TimingError::Rate {
            node: step.key,
            hertz,
        });
    }
    if !step.node.channels().contains(&request.channels) {
        return Err(TimingError::Channels {
            node: step.key,
            channels: request.channels,
        });
    }
    Ok(())
}

/// Когда ко входам узла приходит звук и что накопится на его выходе.
fn reach(
    step: &Step,
    reached: &[Reached],
    request: &TimingRequest<'_>,
) -> Result<(u32, Reached), TimingError> {
    let instant = step.wires.iter().flatten();
    let instant = instant.filter(|wire| wire.passage == Passage::Instant);
    let sources = instant.map(|wire| match wire.source {
        Source::Entry => ENTRY,
        Source::Step(place) => reached[place].clone(),
    });
    let arrived = sources.fold(ENTRY, |latest, own| Reached {
        latency: latest.latency.max(own.latency),
        warm_up: latest.warm_up.beside(own.warm_up),
        tail: latest.tail.beside(own.tail),
    });
    let peaks = |knob| (request.peaks)(step.key, knob);
    let lasting = |extent: &Extent| extent.lasting(request.rate, &peaks, request.quiet);
    let settling = |extent: &Extent| extent.settling(request.rate, &peaks, request.quiet);
    let own = lasting(step.node.latency()).plus(lasting(step.node.lookahead()));
    let latency = Lasting::Frames(u64::from(arrived.latency)).plus(own);
    Ok((
        arrived.latency,
        Reached {
            latency: bounded(latency, step.key)?,
            warm_up: arrived.warm_up.then(settling(step.node.warm_up())),
            tail: arrived.tail.then(settling(step.node.tail())),
        },
    ))
}

fn bounded(length: Lasting, node: NodeKey) -> Result<u32, TimingError> {
    let frames = length
        .frames()
        .and_then(|frames| u32::try_from(frames).ok());
    let frames = frames.filter(|frames| *frames <= LONGEST_DELAY);
    frames.ok_or(TimingError::TooLong { node })
}

fn measured(
    step: &Step,
    arrival: u32,
    reached: &[Reached],
    request: &TimingRequest<'_>,
) -> Result<StepTiming, TimingError> {
    let peaks = |knob| (request.peaks)(step.key, knob);
    let frames = |extent: &Extent| {
        bounded(
            extent.lasting(request.rate, &peaks, request.quiet),
            step.key,
        )
    };
    let ahead = frames(step.node.lookahead())?;
    let shift = arrival + ahead;
    let delays = step.wires.iter().map(|wire| {
        let Some(wire) = wire else {
            return Ok(0);
        };
        let source = match wire.source {
            Source::Entry => 0,
            Source::Step(place) => reached[place].latency,
        };
        let by = match wire.passage {
            Passage::Instant => 0,
            Passage::Delayed { by, .. } => {
                bounded(Lasting::Frames(by.frames(request.rate)), step.key)?
            }
        };
        // Опоздавший внутри круга источник съедает часть своей задержки.
        (shift + by)
            .checked_sub(source)
            .ok_or(TimingError::CircleTooShort {
                node: step.key,
                needs: request.shortest_block,
            })
    });
    Ok(StepTiming {
        shift,
        latency: frames(step.node.latency())?,
        delays: delays.collect::<Result<_, _>>()?,
        ahead,
    })
}

/// За сколько затихают все круги графа.
fn settles_in(graph: &CheckedGraph, rate: SampleRate) -> Lasting {
    let settling = graph.wires().map(|(_, wire)| match wire.passage {
        Passage::Instant => Lasting::NONE,
        Passage::Delayed { settles_in, .. } => Lasting::Frames(settles_in.frames(rate)),
    });
    settling.fold(Lasting::NONE, Lasting::plus)
}

/// Сколько отсчётов держит кольцо памяти узла вместе с блоком, который в него сейчас пишут.
pub fn ring_frames(length: RingLength, node: &Node, rate: SampleRate, block: u32) -> u32 {
    let length = match length {
        RingLength::Fixed(length) => length,
        RingLength::Knob(knob) => {
            let most = node.knob(knob).map_or(0.0, greatest_signal);
            Length::Seconds(f64::from(most))
        }
    };
    let frames = u32::try_from(length.frames(rate)).unwrap_or(LONGEST_DELAY);
    frames.saturating_add(block)
}

/// Сколько отсчётов или чисел на канал занимает память узла.
pub fn memory_length(shape: &MemoryShape, node: &Node, rate: SampleRate, block: u32) -> u32 {
    match shape {
        MemoryShape::Ring(length) => ring_frames(*length, node, rate, block),
        MemoryShape::Cells(cells) => *cells,
    }
}
