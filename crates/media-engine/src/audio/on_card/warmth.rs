//! Время графа и глубина прогрева: сколько звука перед местом пуска граф должен пройти, чтобы звучать как после сплошной
//! игры.
use super::{
    failure::GraphFailure,
    line::{CardLine, PassRoute},
    listener::Urgency,
    places::sample_rate,
    settings::{GraphSettings, SHORTEST_BLOCK, frames_of},
    slots::Memory,
    workshop::TrackGraph,
};
use crate::timeline::AudioFormat;
use sound::{Event, Lasting, Onset, PlayedScore, Timing, TimingRequest};
use std::ops::Range;

/// Время графа для этой партитуры.
pub(super) fn measure(
    show: &TrackGraph,
    score: &PlayedScore,
    format: AudioFormat,
) -> Result<Timing, GraphFailure> {
    let request = TimingRequest {
        rate: score.rate(),
        channels: format.channels.max(1),
        shortest_block: SHORTEST_BLOCK,
        quiet: show.graph().settings().quiet(),
        peaks: &|key, knob| score.peak(key, knob),
    };
    Ok(Timing::measure(show.graph().checked(), &request)?)
}

pub(super) fn played(show: &TrackGraph, format: AudioFormat) -> PlayedScore {
    PlayedScore::new(
        show.graph().checked(),
        show.score(),
        sample_rate(format.sample_rate),
        show.graph().settings().quiet(),
    )
}

impl TrackGraph {
    /// Задержка, прогрев и хвост графа в этом формате. На дорожке задержка уже вычтена: граф читает вход вперёд и отдаёт
    /// каждый отсчёт на своём месте. Знать её нужно тому, кто читать вперёд не может, — живому входу, а хвост — тому, кто
    /// решает, где кончается звук.
    pub fn timing(&self, format: AudioFormat) -> Result<Timing, GraphFailure> {
        measure(self, &played(self, format), format)
    }

    /// Удары и ноты, которые начинаются на отсчётах `within` проекта: та же партитура, по которой считают узлы.
    pub fn events(&self, format: AudioFormat, within: Range<i64>) -> Vec<Event> {
        played(self, format).events(within)
    }

    /// Какой проход какие места буферов читает и пишет, если играть граф в этом формате: фактический путь звука
    /// от входа до выхода. Пусто, если граф считает процессор. Память под граф занимается на время вопроса.
    pub fn route(&self, format: AudioFormat) -> Result<Vec<PassRoute>, GraphFailure> {
        let Some(card) = self.graph().card() else {
            return Ok(Vec::new());
        };
        let timing = measure(self, &played(self, format), format)?;
        let channels = format.channels.max(1);
        let line = CardLine::new(self.graph(), card, timing, channels)?;
        Ok(line.route(card))
    }
}

/// Сколько звука нужно графу, чтобы его состояние стало тем же, что после сплошной игры.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Depth {
    /// Столько отсчётов проходят на самом деле. Вживую больше предела из настроек не прогревают.
    pub(super) frames: i64,
    /// Столько нужно, чтобы от прошлого не осталось ничего слышного. `None` — хвост не кончается.
    needed: Option<i64>,
}

impl Depth {
    /// `needed` — сколько просит граф.
    pub(super) fn new(
        needed: Lasting,
        settings: &GraphSettings,
        urgency: Urgency,
        rate: u32,
    ) -> Self {
        let limit = match urgency {
            Urgency::Live => i64::from(frames_of(settings.longest_catch_up, rate)),
            // Файлу важен каждый отсчёт: прогрев без конца — это прогрев с самого начала проекта.
            Urgency::File => i64::MAX,
        };
        let needed = needed
            .frames()
            .and_then(|frames| i64::try_from(frames).ok());
        Self {
            frames: needed.map_or(limit, |frames| frames.min(limit)),
            needed,
        }
    }

    /// С какого отсчёта верен звук того, кто начал с тишины на отсчёте `from`.
    pub(super) fn exact_after(self, from: i64) -> i64 {
        self.needed
            .map_or(i64::MAX, |frames| from.saturating_add(frames))
    }
}

/// Откуда начать, с какой памятью и с какого отсчёта такой звук станет точным.
#[derive(Clone)]
pub(super) struct Origin {
    pub(super) from: i64,
    pub(super) exact_from: i64,
    pub(super) onset: Onset,
    /// Что граф помнит на отсчёте `from`.
    pub(super) memory: Memory,
}

impl Origin {
    /// Начало, звук после которого не отличить от сплошной игры с отсчёта `exact_from`.
    pub(super) fn exact(from: i64, exact_from: i64, memory: Memory) -> Self {
        Self {
            from,
            exact_from,
            onset: Onset::default(),
            memory,
        }
    }
}
