//! Инструмент проекта: чем играют ноты.
//!
//! Инструмент — свой объект, а не часть клипа: его постоянные ручки одни на все клипы, которые он озвучивает, и хвост ноты
//! переходит из клипа в клип. Назван он поставщиком и именем. Инструмент, которого в программе нет, хранит всё, что о нём
//! известно: вернётся поставщик — вернётся и звук.
use crate::model::{
    difference::{Compare, Property},
    ids::InstrumentId,
    inherit::{Inherit, Way, pick, pick_each},
    register::{Entry, Register},
    sound_nodes::{self, OUR_PROVIDER},
    wanted::Wanted,
    weight::Weight,
};
use effect_catalog::KnobValues;
use property::{Id, Knob, KnobValue};
use sound::Node;
use std::sync::Arc;

/// Чем инструмент считается: чей он и как у того называется.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstrumentKind {
    pub provider: String,
    pub name: String,
}

essence::essence! {
    struct InstrumentKind { provider, name }
}

impl InstrumentKind {
    /// Инструмент программы.
    pub fn ours(name: &str) -> Self {
        Self {
            provider: OUR_PROVIDER.to_owned(),
            name: name.to_owned(),
        }
    }

    /// Узел, который играет за этот инструмент. `None` — здесь такого нет.
    pub fn node(&self) -> Option<&'static Node> {
        (self.provider == OUR_PROVIDER)
            .then(|| sound_nodes::instrument(&self.name))
            .flatten()
    }
}

/// Инструмент, который заводят в проекте.
#[derive(Debug, Clone, PartialEq)]
pub struct Instrument {
    pub name: String,
    pub kind: InstrumentKind,
    /// Постоянные значения ручек. Здесь лежит и то, чего нынешняя версия инструмента не знает.
    values: KnobValues,
    /// Собственная запись поставщика: что в ней, знает только он.
    pub state: Option<Arc<[u8]>>,
    /// Имя выхода, в который инструмент играет. `None` — на дорожку своего клипа.
    pub output: Option<String>,
}

essence::essence! {
    struct Instrument { kind, values, state }
    apart {
        name: "подпись человека",
        output: "куда идёт звук",
    }
}

impl Instrument {
    /// Инструмент с заводскими ручками.
    pub fn new(kind: InstrumentKind) -> Self {
        let name = kind
            .node()
            .map_or(kind.name.as_str(), Node::name)
            .to_owned();
        Self::restored(name, kind, KnobValues::new())
    }

    /// Инструмент с такими ручками. Ручка без значения или со значением не своего вида получает заводское, чужое остаётся.
    pub fn restored(name: String, kind: InstrumentKind, mut values: KnobValues) -> Self {
        for knob in kind.node().map(Node::knobs).unwrap_or_default() {
            let known = values.get(&knob.id());
            let value = known.and_then(|value| knob.accepted(value));
            values.insert(knob.id(), value.unwrap_or_else(|| knob.default()));
        }
        Self {
            name,
            kind,
            values,
            state: None,
            output: None,
        }
    }

    pub fn node(&self) -> Option<&'static Node> {
        self.kind.node()
    }

    /// Ручки в порядке показа. У незнакомого инструмента их описаний нет.
    pub fn knobs(&self) -> &'static [Knob] {
        self.node().map(Node::knobs).unwrap_or_default()
    }

    pub fn knob(&self, id: Id) -> Option<&'static Knob> {
        self.node()?.knob(id)
    }

    /// Все хранимые значения, в том числе незнакомых ручек.
    pub const fn values(&self) -> &KnobValues {
        &self.values
    }

    /// Постоянное значение ручки. `None` — такой у инструмента нет.
    pub fn value(&self, id: Id) -> Option<&KnobValue> {
        self.knob(id)?;
        self.values.get(&id)
    }

    /// Ставит ручку. `false` — такой нет или значение ей не подходит.
    pub(crate) fn set(&mut self, id: Id, value: &KnobValue) -> bool {
        let accepted = self.knob(id).and_then(|knob| knob.accepted(value));
        let is_accepted = accepted.is_some();
        if let Some(value) = accepted {
            self.values.insert(id, value);
        }
        is_accepted
    }

    /// Становится другим инструментом. Ручки с теми же именами остаются там, где стояли: громкость и окраска переходят к
    /// новому звуку. Имя, которое дал человек, тоже остаётся.
    pub(crate) fn become_kind(&mut self, kind: InstrumentKind) {
        let had_usual_name = self.node().is_some_and(|node| node.name() == self.name);
        let known = kind.node().map(Node::knobs).unwrap_or_default();
        let is_known = |id: &Id| known.iter().any(|knob| knob.id() == *id);
        let kept = self.values.iter().filter(|(id, _)| is_known(id));
        let kept = kept.map(|(id, value)| (*id, value.clone())).collect();
        let name = if had_usual_name {
            Self::new(kind.clone()).name
        } else {
            self.name.clone()
        };
        *self = Self {
            output: self.output.take(),
            ..Self::restored(name, kind, kept)
        };
    }
}

/// Имя свойства, под которым инструмент меняется целиком: от него зависят и его ручки.
pub(in crate::model) const KIND: &str = "kind";

impl Compare for Instrument {
    const FIELDS: &'static [&'static str] = &["name", KIND, "state", "output"];

    fn changed_since(&self, before: &Self) -> Vec<Property> {
        // Перечислены все поля: забытое новое поле не соберётся.
        let Self {
            name,
            kind,
            values,
            state,
            output,
        } = self;
        let fields = [
            (*name != before.name).then_some("name"),
            (*kind != before.kind).then_some(KIND),
            (*state != before.state).then_some("state"),
            (*output != before.output).then_some("output"),
        ];
        let fields = fields.into_iter().flatten().map(Property::Field);
        // У другого инструмента и ручки другие: об этом уже сказано.
        let is_same_kind = *kind == before.kind;
        let gone = before.values.keys().filter(|id| !values.contains_key(id));
        let turned = values.keys().chain(gone);
        let turned = turned.filter(|id| is_same_kind && values.get(id) != before.values.get(id));
        fields.chain(turned.map(|id| Property::Knob(*id))).collect()
    }

    fn take(&mut self, now: &Self, wanted: Wanted<'_>) {
        let Self {
            name,
            kind,
            values,
            state,
            output,
        } = self;
        wanted.put("name", name, &now.name);
        wanted.put("state", state, &now.state);
        wanted.put("output", output, &now.output);
        if wanted.has_field(KIND) {
            // У другого инструмента и ручки свои.
            kind.clone_from(&now.kind);
            values.clone_from(&now.values);
        } else {
            wanted.put_values(values, &now.values);
        }
    }
}

impl Inherit for Instrument {
    fn inherited(&self, then: &Self, now: &Self, _: Way) -> Self {
        let values = if self.kind == now.kind && then.kind == now.kind {
            pick_each(&self.values, &then.values, &now.values)
        } else {
            // Инструмент сменил кто-то один, и ручки у нового свои.
            let source = if self.kind == then.kind { now } else { self };
            source.values.clone()
        };
        Self {
            name: pick(&self.name, &then.name, &now.name),
            kind: pick(&self.kind, &then.kind, &now.kind),
            values,
            state: pick(&self.state, &then.state, &now.state),
            output: pick(&self.output, &then.output, &now.output),
        }
    }
}

impl Weight for Instrument {
    fn heap(&self) -> usize {
        let words = [&self.name, &self.kind.provider, &self.kind.name];
        words.into_iter().map(Weight::heap).sum::<usize>()
            + self.values.heap()
            + self.output.heap()
            // Запись поставщика правками не множится, но и не бывает меньше.
            + self.state.as_deref().map_or(0, size_of_val)
    }
}

impl Entry for Instrument {
    type Id = InstrumentId;
}

/// Все инструменты проекта.
pub type Instruments = Register<Instrument>;

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> Id {
        Id::new(name).unwrap()
    }

    #[test]
    fn a_new_kind_keeps_the_knobs_both_have() {
        let mut bell = Instrument::new(InstrumentKind::ours("bell"));
        assert_eq!(bell.name, "Bell");
        assert!(bell.set(id("brightness"), &80.0.into()));
        assert!(!bell.set(id("attack"), &0.1.into()), "у колокола такой нет");
        bell.become_kind(InstrumentKind::ours("pad"));
        assert_eq!((bell.name.as_str(), bell.knobs().len()), ("Pad", 8));
        assert_eq!(bell.value(id("brightness")), Some(&80.0.into()));
        assert_eq!(bell.value(id("metal")), None);
        bell.name = "Dawn".to_owned();
        bell.become_kind(InstrumentKind::ours("bass"));
        assert_eq!(bell.name, "Dawn");
    }

    /// Плагина нет: ручки, запись и выход лежат, пока он не вернётся.
    #[test]
    fn an_unknown_instrument_keeps_everything_it_brought() {
        let kind = InstrumentKind {
            provider: "clap".to_owned(),
            name: "org.example.organ".to_owned(),
        };
        let values = KnobValues::from([(id("drawbar"), 7.0.into())]);
        let organ = Instrument::restored("Organ".to_owned(), kind, values.clone());
        assert_eq!((organ.values(), organ.knobs().len()), (&values, 0));
        assert_eq!(organ.value(id("drawbar")), None);
    }

    #[test]
    fn two_hands_turn_different_knobs() {
        let then = Instrument::new(InstrumentKind::ours("bell"));
        let turned = |knob, value: f32| {
            let mut own = then.clone();
            assert!(own.set(id(knob), &value.into()));
            own
        };
        let merged = turned("metal", 90.0).inherited(&then, &turned("drop", 30.0), Way::Edits);
        assert_eq!(merged.value(id("metal")), Some(&90.0.into()));
        assert_eq!(merged.value(id("drop")), Some(&30.0.into()));
        assert_eq!(
            turned("metal", 90.0).changed_since(&then),
            [Property::Knob(id("metal"))]
        );
    }
}
