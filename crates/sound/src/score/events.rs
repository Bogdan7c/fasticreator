//! События партитуры на своих отсчётах: какой удар и какая нота когда начинаются.
//!
//! Берут их из тех же голосов, что получает узел, поэтому здесь ровно то, что прозвучит: нот с невозможной высотой и повторов уже нет, а
//! место каждой посчитано тем же переводом времени.
use super::{NoteId, Pitch, PlayedScore, hits::HitPart, notes::NotePart};
use crate::graph::NodeKey;
use std::ops::Range;

/// Удар или нота.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub node: NodeKey,
    /// Отсчёт проекта, на котором она начинается.
    pub frame: i64,
    /// Отсчёт, с которого её уже не слышно. `None` — сама она не кончается.
    pub until: Option<i64>,
    pub strength: f32,
    pub kind: EventKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EventKind {
    Strike {
        id: u64,
    },
    Note {
        id: NoteId,
        pitch: Pitch,
        /// Отсчёт, на котором ноту отпустили.
        let_go: i64,
    },
}

impl PlayedScore {
    /// События, которые начинаются на отсчётах `within`, по порядку. Те, что начались раньше и ещё звучат, сюда не входят.
    pub fn events(&self, within: Range<i64>) -> Vec<Event> {
        let mut events = Vec::new();
        for (node, hits, notes) in self.voices() {
            events.extend(hits.into_iter().flat_map(|own| own.events(node, &within)));
            events.extend(notes.into_iter().flat_map(|own| own.events(node, &within)));
        }
        events.sort_by_key(|event| event.frame);
        events
    }
}

impl HitPart {
    fn events(&self, node: NodeKey, within: &Range<i64>) -> impl Iterator<Item = Event> {
        self.began(within).map(move |voice| Event {
            node,
            frame: voice.frame,
            until: end_of(voice.until),
            strength: voice.strength,
            kind: EventKind::Strike { id: voice.own },
        })
    }
}

impl NotePart {
    fn events(&self, node: NodeKey, within: &Range<i64>) -> impl Iterator<Item = Event> {
        self.began(within).map(move |voice| Event {
            node,
            frame: voice.frame,
            until: end_of(voice.until),
            strength: voice.strength,
            kind: EventKind::Note {
                id: voice.own.id(),
                pitch: voice.own.pitch(),
                let_go: voice.own.let_go(),
            },
        })
    }
}

/// Самый дальний отсчёт значит «без конца».
fn end_of(until: i64) -> Option<i64> {
    (until != i64::MAX).then_some(until)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        graph::Graph,
        library::built_in,
        score::{Note, Score, Strike},
        time::{ProjectTime, SampleRate, TICKS_PER_SECOND},
    };

    const RATE: SampleRate = SampleRate::new(48_000).unwrap();
    const KEY: NodeKey = NodeKey(0);

    /// Граф из одного инструмента, который умеет то, о чём спрашивают.
    fn alone(is_it: impl Fn(&crate::Node) -> bool) -> crate::CheckedGraph {
        let is_source = |node: &&crate::Node| node.inputs().is_empty() && is_it(node);
        let node = built_in().iter().find(is_source).unwrap();
        let graph = Graph {
            nodes: vec![(KEY, node.clone())],
            links: vec![],
            exit: KEY,
        };
        graph.check().unwrap()
    }

    /// Момент между двумя отсчётами: событие начинается на том, который в этот миг звучит.
    fn moment(seconds: f64) -> ProjectTime {
        ProjectTime::from_ticks((seconds * TICKS_PER_SECOND as f64).round() as i64)
    }

    #[test]
    fn every_strike_stands_on_its_own_frame() {
        let graph = alone(|node| node.hits().is_some());
        let strike = |id, seconds| Strike {
            id,
            at: moment(seconds),
            strength: 0.5,
        };
        let score = Score::default()
            .with_strikes(KEY, vec![strike(7, 1.0), strike(3, 0.25), strike(7, 2.0)]);
        let played = PlayedScore::new(&graph, &score, RATE, 1e-4);
        let events = played.events(0..i64::MAX);
        let told: Vec<_> = events.iter().map(|own| (own.frame, own.kind)).collect();
        assert_eq!(
            told,
            [
                (12_000, EventKind::Strike { id: 3 }),
                (48_000, EventKind::Strike { id: 7 })
            ],
            "повторный номер — тот же удар"
        );
        assert_eq!(played.events(12_001..48_000), []);
        assert_eq!(played.events(12_000..12_001).len(), 1);
    }

    /// Ударов в один миг больше, чем голосов у узла: лишние вытеснены тут же, их не слышно, и о них не рассказывают.
    #[test]
    fn a_strike_nobody_hears_is_not_told() {
        let graph = alone(|node| node.hits().is_some());
        let most = graph.steps()[0].node.hits().unwrap().most as usize;
        let strikes = (0..most as u64 + 3).map(|id| Strike {
            id,
            at: moment(1.0),
            strength: 0.5,
        });
        let score = Score::default().with_strikes(KEY, strikes.collect());
        let played = PlayedScore::new(&graph, &score, RATE, 1e-4);
        assert_eq!(played.events(0..i64::MAX).len(), most);
    }

    #[test]
    fn a_note_says_when_it_is_let_go() {
        let graph = alone(|node| node.notes().is_some());
        let id = NoteId { note: 5, place: 9 };
        let note = Note::new(id, moment(0.5), moment(1.5), Pitch(60.0)).with_strength(0.25);
        let score = Score::default().plus_notes(KEY, vec![note]);
        let played = PlayedScore::new(&graph, &score, RATE, 1e-4);
        let events = played.events(0..48_000);
        assert_eq!(events.len(), 1);
        let kind = EventKind::Note {
            id,
            pitch: Pitch(60.0),
            let_go: 72_000,
        };
        assert_eq!(
            (events[0].frame, events[0].strength, events[0].kind),
            (24_000, 0.25, kind)
        );
        assert!(events[0].until.is_none_or(|until| until >= 72_000));
    }
}
