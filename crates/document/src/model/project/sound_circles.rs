//! Круги через звук: удар → звук → тот же удар, звук, который слышит сам себя.
//!
//! Связи ручек ведут учёт кругов сами ([`super::leads`]), но звук замыкает их и в обход ручек: барабан отвечает на удар ящика,
//! титр прыгает под барабан и падает на ящик. Здесь к связям ручек добавлено то, что держится на звуке инструментов и на
//! физике. Файл звучит одинаково, что бы на монтаже ни происходило, поэтому круга через него не бывает.
//!
//! Мир физики один на монтаж: любое его тело вправе задеть любое другое, поэтому ведомое тело ведёт все удары сразу.
use super::{Clip, Project, SequenceId, Track, TrackKind};
use crate::model::{
    ear::{Ear, EarSource},
    ids::ClipId,
    keyframe::{KeyframeParameter, StyleParameter},
    lead::{KnobAddress, Lead, LeadSource},
    motion::MotionKind,
    performance::Performance,
};
use std::collections::{BTreeMap, BTreeSet};

/// То, что от чего-то зависит.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Node {
    Knob(ClipId, KeyframeParameter),
    /// Тело, которое движется под звук само.
    Moved(ClipId),
    /// Все удары монтажа.
    Hits(SequenceId),
    /// Звук инструмента в этом клипе.
    Sound(ClipId),
}

/// Кто от чего зависит прямо.
#[derive(Debug, Default)]
struct Wires(BTreeMap<Node, BTreeSet<Node>>);

/// Связь, которую ещё только примеряют.
#[derive(Debug, Clone, Copy)]
enum Trial<'a> {
    Nothing,
    /// Ручку поведёт это.
    Lead(KnobAddress, &'a LeadSource),
}

impl Wires {
    fn put(&mut self, reader: Node, sources: impl IntoIterator<Item = Node>) {
        self.0.entry(reader).or_default().extend(sources);
    }

    /// Клипы круга. `None` — кругов нет.
    fn circle(&self) -> Option<Vec<ClipId>> {
        let mut passed = BTreeSet::new();
        self.0
            .keys()
            .find_map(|start| self.circle_from(*start, &mut passed))
    }

    /// Обходит всё, на чём держится `start`. Пройденное второй раз не обходят: круга там нет.
    fn circle_from(&self, start: Node, passed: &mut BTreeSet<Node>) -> Option<Vec<ClipId>> {
        // Путь от начала: узел и те его источники, куда ещё не заходили.
        let mut way: Vec<(Node, Vec<Node>)> = Vec::new();
        let sources = |node: &Node| -> Vec<Node> {
            self.0.get(node).into_iter().flatten().copied().collect()
        };
        if passed.insert(start) {
            way.push((start, sources(&start)));
        }
        while let Some((_, waiting)) = way.last_mut() {
            let Some(next) = waiting.pop() else {
                way.pop();
                continue;
            };
            if let Some(first) = way.iter().position(|(node, _)| *node == next) {
                let clips = way[first..].iter().filter_map(|(node, _)| node.clip());
                let clips: BTreeSet<ClipId> = clips.collect();
                return Some(clips.into_iter().collect());
            }
            if passed.insert(next) {
                way.push((next, sources(&next)));
            }
        }
        None
    }
}

impl Node {
    const fn clip(self) -> Option<ClipId> {
        match self {
            Self::Knob(clip, _) | Self::Moved(clip) | Self::Sound(clip) => Some(clip),
            Self::Hits(_) => None,
        }
    }
}

/// Двигает ли ручка само тело. Эффекты, цвета и прозрачность его только раскрашивают: вспыхнуть под звук собственного удара
/// ящик вправе.
const fn moves_a_body(parameter: KeyframeParameter) -> bool {
    !matches!(
        parameter,
        KeyframeParameter::Effect { .. }
            | KeyframeParameter::Paint(_)
            | KeyframeParameter::Instrument(_)
            | KeyframeParameter::Style(StyleParameter::Opacity | StyleParameter::Volume)
    )
}

impl Project {
    /// Клипы, чей звук зависит сам от себя. `None` — таких нет.
    pub(super) fn sound_circle(&self) -> Option<Vec<ClipId>> {
        // Пока инструментов нет, замкнуть круг нечему.
        if self.band.is_empty() {
            return None;
        }
        self.wires(Trial::Nothing).circle()
    }

    /// Не замкнёт ли связь `source` круга через звук. О кругах из одних ручек знают сами связи.
    pub(super) fn is_free_of_sound_circles(
        &self,
        reader: KnobAddress,
        source: &LeadSource,
    ) -> bool {
        self.band.is_empty() || self.wires(Trial::Lead(reader, source)).circle().is_none()
    }

    /// Чинит то, что поправкой документа не сделать, а прочитать из файла можно: клип, чей звук ждёт сам себя, перестаёт
    /// отвечать на удары или отпускает ручки инструмента.
    pub(super) fn break_sound_circles(&mut self) {
        while let Some(circle) = self.sound_circle() {
            let montages = self.sequences().flat_map(|(sequence, montage)| {
                let clips = montage.asking_clips();
                clips.map(move |clip| (sequence, clip.id()))
            });
            let sounding = montages.filter(|(_, clip)| circle.contains(clip));
            let sounding: Vec<_> = sounding.collect();
            let mut is_broken = false;
            for (sequence, clip) in sounding {
                let Some(performance) = self
                    .clip_in_mut(sequence, clip)
                    .and_then(Clip::performance_mut)
                else {
                    continue;
                };
                is_broken |= performance.let_go();
            }
            if !is_broken {
                return;
            }
        }
    }

    fn wires(&self, trial: Trial<'_>) -> Wires {
        let mut wires = Wires::default();
        for (sequence, montage) in self.sequences() {
            for clip in montage.asking_clips() {
                self.wire_clip(sequence, clip, &trial, &mut wires);
            }
        }
        match trial {
            Trial::Nothing => {}
            Trial::Lead(KnobAddress { clip, knob }, source) => {
                let sequence = self.open_sequence();
                let sources = self.sources_of(sequence, source);
                wires.put(Node::Knob(clip, knob), sources);
                if let Some(clip) = self.clip(clip) {
                    self.wire_led(sequence, clip, [knob], &mut wires);
                }
            }
        }
        wires
    }

    fn wire_clip(&self, sequence: SequenceId, clip: &Clip, trial: &Trial<'_>, wires: &mut Wires) {
        // Прежняя связь ручки уйдёт, поэтому в счёт не идёт.
        let is_replaced = |knob: KeyframeParameter| match trial {
            Trial::Lead(address, _) => {
                *address
                    == KnobAddress {
                        clip: clip.id(),
                        knob,
                    }
            }
            _ => false,
        };
        let leads = clip.leads().filter(|(knob, _)| !is_replaced(*knob));
        let mut led = Vec::new();
        for (knob, lead) in leads.filter(|(_, lead)| lead.is_on) {
            wires.put(
                Node::Knob(clip.id(), knob),
                self.sources_of_lead(sequence, lead),
            );
            led.push(knob);
        }
        self.wire_led(sequence, clip, led, wires);
        if clip.physics().is_some() {
            let motions = clip.motions().as_slice().iter();
            let motions = motions.filter(|motion| motion.is_on());
            for ear in motions.filter_map(|motion| MotionKind::ear(motion.kind())) {
                let body = Node::Moved(clip.id());
                wires.put(body, self.heard_by(sequence, ear));
                wires.put(Node::Hits(sequence), [body]);
            }
        }
        let is_struck = clip.performance().and_then(Performance::hits).is_some();
        if is_struck {
            wires.put(Node::Sound(clip.id()), [Node::Hits(sequence)]);
        }
    }

    /// Что держится на ведомых ручках клипа: звук его инструмента и удары, если он тело.
    fn wire_led(
        &self,
        sequence: SequenceId,
        clip: &Clip,
        led: impl IntoIterator<Item = KeyframeParameter>,
        wires: &mut Wires,
    ) {
        for knob in led {
            let own = Node::Knob(clip.id(), knob);
            if matches!(knob, KeyframeParameter::Instrument(_)) {
                wires.put(Node::Sound(clip.id()), [own]);
            }
            if clip.physics().is_some() && moves_a_body(knob) {
                wires.put(Node::Hits(sequence), [own]);
            }
        }
    }

    fn sources_of_lead(&self, sequence: SequenceId, lead: &Lead) -> Vec<Node> {
        self.sources_of(sequence, &lead.source)
    }

    fn sources_of(&self, sequence: SequenceId, source: &LeadSource) -> Vec<Node> {
        let knob = |piece: &KnobAddress| Node::Knob(piece.clip, piece.knob);
        match source {
            LeadSource::Knob { pieces, .. } => pieces.iter().map(knob).collect(),
            LeadSource::Formula(formula) => {
                let links = formula.links().iter();
                links.flat_map(|link| &link.pieces).map(knob).collect()
            }
            LeadSource::Sound(ear) => self.heard_by(sequence, ear),
        }
    }

    /// Инструменты, которые слышит ухо, вместе с теми, что звучат внутри составных клипов.
    fn heard_by(&self, sequence: SequenceId, ear: &Ear) -> Vec<Node> {
        let (mut heard, mut inside) = (Vec::new(), vec![sequence]);
        match ear.from {
            EarSource::Everything => self.instruments_in(sequence, None, &mut inside, &mut heard),
            EarSource::Track(track) => {
                let home = self.sequences().find(|(_, montage)| {
                    let mut tracks = montage.tracks().iter();
                    tracks.any(|known| known.id() == track)
                });
                // Пропавшую дорожку ухо заменяет всем, что звучит рядом.
                let (home, track) = home.map_or((sequence, None), |(home, _)| (home, Some(track)));
                self.instruments_in(home, track, &mut inside, &mut heard);
            }
        }
        heard.into_iter().map(Node::Sound).collect()
    }

    fn instruments_in(
        &self,
        sequence: SequenceId,
        only: Option<super::TrackId>,
        inside: &mut Vec<SequenceId>,
        found: &mut Vec<ClipId>,
    ) {
        let montage = self.montage(sequence).into_iter();
        let tracks = montage.flat_map(|montage| montage.tracks());
        let tracks = tracks.filter(|track| {
            track.kind() == TrackKind::Audio && only.is_none_or(|only| only == track.id())
        });
        for clip in tracks.flat_map(Track::clips) {
            if clip.performance().is_some() {
                found.push(clip.id());
            }
            let inner = clip.compound().map(SequenceId::Compound);
            if let Some(inner) = inner.filter(|inner| !inside.contains(inner)) {
                inside.push(inner);
                self.instruments_in(inner, None, inside, found);
            }
        }
    }
}
