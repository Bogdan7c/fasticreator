//! Паттерн: ноты, которые клип играет.
//!
//! Паттерн — свой объект, и клип на него лишь смотрит: с какого места и ходит ли по кругу. Поэтому подрезка и разрез клипа
//! меняют окно, а не ноты. Внутри лежат партии: какой инструмент что играет.
//!
//! Место ноты отсчитано от начала паттерна, и у каждого её края своя опора. Поставленное по сетке живёт в долях такта и едет
//! вслед за темпом, свободное — во времени и стоит на месте.
use crate::model::{
    difference::{Compare, DocumentObject, Property, compares},
    ids::{InstrumentId, NoteId, PatternId},
    inherit::{Inherit, Way, pick},
    register::{Entry, Register},
    wanted::{Picked, Wanted},
    weight::{SharedPart, Weight, whole},
};
use property::{Id, KnobValue};
use sound::{Anchor, Beat, ProjectTime};
use std::{collections::BTreeMap, sync::Arc};

/// Свойства ноты по именам: панорама, скольжение, штрих. Какие из них что-то значат, решает инструмент.
pub type Expression = BTreeMap<Id, KnobValue>;

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub from: Anchor,
    pub to: Anchor,
    /// Высота в полутонах, как в MIDI: 69 — ля первой октавы. Дробная часть — доля полутона.
    pub pitch: f32,
    /// Сила; единица — обычная.
    pub strength: f32,
    pub expression: Expression,
}

impl Note {
    /// Самая низкая и самая высокая нота: дальше человек не слышит, а инструменты не играют.
    pub const LOWEST: f32 = 0.0;
    pub const HIGHEST: f32 = 127.0;
    pub const STRONGEST: f32 = 4.0;

    /// Нота обычной силы без особых свойств.
    pub const fn new(from: Anchor, to: Anchor, pitch: f32) -> Self {
        Self {
            from,
            to,
            pitch,
            strength: 1.0,
            expression: Expression::new(),
        }
    }

    /// Можно ли такую ноту сыграть: она не раньше начала паттерна, кончается после того, как началась, и числа у неё
    /// настоящие. Опоры разного рода друг с другом не сравнить: какая позже, зависит от темпа.
    pub fn is_playable(&self) -> bool {
        let is_ordered = match (self.from, self.to) {
            (Anchor::Beat(from), Anchor::Beat(to)) => from < to,
            (Anchor::Time(from), Anchor::Time(to)) => from < to,
            _ => true,
        };
        let is_inside = |anchor| match anchor {
            Anchor::Beat(beat) => beat >= Beat::ZERO,
            Anchor::Time(at) => at >= ProjectTime::ZERO,
        };
        is_ordered
            && is_inside(self.from)
            && is_inside(self.to)
            && (Self::LOWEST..=Self::HIGHEST).contains(&self.pitch)
            && (0.0..=Self::STRONGEST).contains(&self.strength)
            && self.expression.values().all(KnobValue::is_finite)
    }
}

impl Weight for Note {
    fn heap(&self) -> usize {
        self.expression.heap()
    }
}

compares!(Note { from, to, pitch, strength, expression; });

/// Партия одного инструмента.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Part(Arc<BTreeMap<NoteId, Arc<Note>>>);

impl Part {
    pub fn get(&self, note: NoteId) -> Option<&Note> {
        self.0.get(&note).map(Arc::as_ref)
    }

    /// По номерам, то есть по порядку появления, а не звучания.
    pub fn iter(&self) -> impl Iterator<Item = (NoteId, &Note)> {
        self.0.iter().map(|(id, note)| (*id, &**note))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn put(&mut self, id: NoteId, note: Note) {
        Arc::make_mut(&mut self.0).insert(id, Arc::new(note));
    }

    fn change(&mut self, id: NoteId, change: impl FnOnce(&mut Note)) -> bool {
        if !self.0.contains_key(&id) {
            return false;
        }
        let note = Arc::make_mut(&mut self.0).get_mut(&id);
        note.map(|note| change(Arc::make_mut(note))).is_some()
    }

    fn remove(&mut self, id: NoteId) -> bool {
        self.0.contains_key(&id) && Arc::make_mut(&mut self.0).remove(&id).is_some()
    }

    /// Те же ноты под новыми номерами.
    fn renumbered(&self, mut fresh: impl FnMut(NoteId) -> NoteId) -> Self {
        let notes = self.0.iter().map(|(id, note)| (fresh(*id), note.clone()));
        Self(Arc::new(notes.collect()))
    }

    fn inherited(&self, then: &Self, now: &Self) -> Self {
        if Arc::ptr_eq(&self.0, &then.0) {
            return now.clone();
        }
        if Arc::ptr_eq(&now.0, &then.0) {
            return self.clone();
        }
        let fresh = now.0.keys().filter(|id| !self.0.contains_key(id));
        let merged = self.0.keys().chain(fresh).filter_map(|id| {
            // О ноте спорят целиком, поэтому её менял только один.
            let note = pick(&self.0.get(id), &then.0.get(id), &now.0.get(id));
            Some((*id, note?.clone()))
        });
        Self(Arc::new(merged.collect()))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    pub name: String,
    /// Длина круга. Без повтора паттерн играет все свои ноты, где бы они ни стояли.
    pub length: Anchor,
    parts: BTreeMap<InstrumentId, Part>,
}

impl Pattern {
    /// Пустой паттерн, в котором у инструмента уже есть своя партия.
    pub fn new(name: String, length: Anchor, instrument: InstrumentId) -> Self {
        Self {
            name,
            length,
            parts: BTreeMap::from([(instrument, Part::default())]),
        }
    }

    /// Паттерн из файла. `None` — круга такой длины не бывает.
    pub fn restored(
        name: String,
        length: Anchor,
        parts: impl IntoIterator<Item = (InstrumentId, Vec<(NoteId, Note)>)>,
    ) -> Option<Self> {
        let parts = parts.into_iter().map(|(instrument, notes)| {
            let notes = notes.into_iter().map(|(id, note)| (id, Arc::new(note)));
            (instrument, Part(Arc::new(notes.collect())))
        });
        is_length(length).then(|| Self {
            name,
            length,
            parts: parts.collect(),
        })
    }

    /// Партии по порядку появления инструментов.
    pub fn parts(&self) -> impl Iterator<Item = (InstrumentId, &Part)> {
        self.parts.iter().map(|(id, part)| (*id, part))
    }

    pub fn part(&self, instrument: InstrumentId) -> Option<&Part> {
        self.parts.get(&instrument)
    }

    /// Все ноты всех партий.
    pub fn notes(&self) -> impl Iterator<Item = (InstrumentId, NoteId, &Note)> {
        let parts = self.parts();
        parts.flat_map(|(instrument, part)| {
            part.iter().map(move |(id, note)| (instrument, id, note))
        })
    }

    /// Нота и инструмент, который её играет.
    pub fn note(&self, note: NoteId) -> Option<(InstrumentId, &Note)> {
        let mut parts = self.parts();
        parts.find_map(|(instrument, part)| Some((instrument, part.get(note)?)))
    }

    /// Меняет круг. `false` — такой длины не бывает.
    pub(in crate::model) fn set_length(&mut self, length: Anchor) -> bool {
        let is_known = is_length(length);
        if is_known {
            self.length = length;
        }
        is_known
    }

    /// Кладёт ноту в партию инструмента. Партии не было — появляется.
    pub(in crate::model) fn put(&mut self, instrument: InstrumentId, id: NoteId, note: Note) {
        self.parts.entry(instrument).or_default().put(id, note);
    }

    pub(in crate::model) fn change(
        &mut self,
        note: NoteId,
        change: impl FnOnce(&mut Note),
    ) -> bool {
        let mut parts = self.parts.values_mut();
        let part = parts.find(|part| part.get(note).is_some());
        part.is_some_and(|part| part.change(note, change))
    }

    pub(in crate::model) fn remove(&mut self, note: NoteId) -> bool {
        self.parts.values_mut().any(|part| part.remove(note))
    }

    /// Независимая копия: свои ноты и другие инструменты.
    pub(in crate::model) fn copied(
        &self,
        mut instrument_of: impl FnMut(InstrumentId) -> InstrumentId,
        mut fresh: impl FnMut(NoteId) -> NoteId,
    ) -> Self {
        let parts = self.parts.iter();
        let parts = parts.map(|(id, part)| (instrument_of(*id), part.renumbered(&mut fresh)));
        Self {
            parts: parts.collect(),
            ..self.clone()
        }
    }
}

/// Короче круга не бывает: тысячи оборотов в секунду — это уже не музыка, а счёт без конца.
const SHORTEST_TIME: ProjectTime = ProjectTime::from_ticks(sound::TICKS_PER_SECOND / 100);
const SHORTEST_BEAT: Beat = Beat::new(0, 1, 64);

/// Самый короткий круг на тех же часах, что и `length`.
pub const fn shortest_length_like(length: Anchor) -> Anchor {
    match length {
        Anchor::Time(_) => Anchor::Time(SHORTEST_TIME),
        Anchor::Beat(_) => Anchor::Beat(SHORTEST_BEAT),
    }
}

/// Бывает ли круг такой длины.
pub fn is_length(length: Anchor) -> bool {
    match length {
        Anchor::Time(length) => length >= SHORTEST_TIME,
        Anchor::Beat(length) => length >= SHORTEST_BEAT,
    }
}

impl Compare for Pattern {
    const FIELDS: &'static [&'static str] = &["name", "length"];

    fn changed_since(&self, before: &Self) -> Vec<Property> {
        let Self {
            name,
            length,
            // Ноты — объекты со своими номерами, и о каждой скажут отдельно. Партия появляется вместе со своей первой нотой.
            parts: _,
        } = self;
        let fields = [
            (*name != before.name).then_some("name"),
            (*length != before.length).then_some("length"),
        ];
        fields.into_iter().flatten().map(Property::Field).collect()
    }

    fn take(&mut self, now: &Self, wanted: Wanted<'_>) {
        wanted.put("name", &mut self.name, &now.name);
        wanted.put("length", &mut self.length, &now.length);
    }
}

impl Pattern {
    /// Берёт у `now` выбранное: имя, длину круга и ноты, каждую целиком.
    pub(in crate::model) fn take_all(
        &mut self,
        now: &Self,
        pattern: PatternId,
        picked: Picked<'_>,
    ) {
        let has = |property| picked.takes(DocumentObject::Pattern(pattern), property);
        self.take(now, Wanted::of(&has));
        let known: Vec<InstrumentId> = self.parts.keys().chain(now.parts.keys()).copied().collect();
        for instrument in known {
            let nothing = Part::default();
            let theirs = now.parts.get(&instrument).unwrap_or(&nothing);
            let had = self.parts.get(&instrument).cloned();
            let mut part = had.clone().unwrap_or_default();
            // Нота переходит к другому инструменту вместе с собой: у прежнего её при этом не остаётся.
            picked.whole(Arc::make_mut(&mut part.0), &theirs.0, DocumentObject::Note);
            // Пустая партия живёт у того, у кого была: заводят её вместе с паттерном.
            if had.is_some() || !part.is_empty() {
                self.parts.insert(instrument, part);
            }
        }
    }
}

impl Inherit for Pattern {
    fn inherited(&self, then: &Self, now: &Self, _: Way) -> Self {
        let fresh = now.parts.keys().filter(|id| !self.parts.contains_key(id));
        let empty = Part::default();
        let parts = self.parts.keys().chain(fresh).filter_map(|id| {
            let sides = [self, then, now].map(|side| side.parts.get(id));
            let [is_here, was_there, is_there] = sides.map(|part| part.is_some());
            let [own, then, now] = sides.map(|part| part.unwrap_or(&empty));
            let part = own.inherited(then, now);
            // Партию завели двое сразу или один завёл, а другой убрал: пока в ней есть ноты, она нужна.
            let is_wanted = pick(&is_here, &was_there, &is_there) || !part.is_empty();
            is_wanted.then_some((*id, part))
        });
        Self {
            name: pick(&self.name, &then.name, &now.name),
            length: pick(&self.length, &then.length, &now.length),
            parts: parts.collect(),
        }
    }
}

impl Weight for Pattern {
    fn heap(&self) -> usize {
        let parts = self.parts.len() * size_of::<(InstrumentId, Part)>();
        self.name.heap() + parts
    }

    /// Ноты снимки делят: правка одной не удваивает остальные тысячи.
    fn note_shared(&self, found: &mut Vec<SharedPart>) {
        for part in self.parts.values() {
            let list = part.0.len() * size_of::<(NoteId, Arc<Note>)>();
            found.push(SharedPart::new(&*part.0, list));
            for note in part.0.values() {
                found.push(SharedPart::new(&**note, whole(&**note)));
            }
        }
    }
}

impl Entry for Pattern {
    type Id = PatternId;
}

/// Все паттерны проекта.
pub type Patterns = Register<Pattern>;

#[cfg(test)]
#[path = "pattern_tests.rs"]
mod tests;
