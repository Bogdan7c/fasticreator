//! Нота: когда, как долго, на какой высоте и с какой силой.
//!
//! Партитура живёт в моментах проекта. Доли такта в моменты переводит тот, кто её собирает: [`Note::between`] берёт
//! карту темпа и опору каждого конца ноты, поэтому смена темпа посреди ноты меняет её длину верно.
use crate::{
    graph::NodeKey,
    tempo::{Anchor, TempoMap},
    time::ProjectTime,
};
use property::{Id, KnobValue};

/// Высота в полутонах, как в MIDI: 69 — ля первой октавы, 12 полутонов — октава, дробная часть — доля полутона.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Pitch(pub f32);

impl Pitch {
    /// Ля первой октавы.
    pub const CONCERT_A: Self = Self(69.0);
    /// Настройка всех инструментов мира. Другую выбирают сдвигом высоты: дробных полутонов для этого хватает.
    const CONCERT_HERTZ: f64 = 440.0;
    const IN_OCTAVE: f64 = 12.0;

    pub fn hertz(self) -> f64 {
        let above = f64::from(self.0) - f64::from(Self::CONCERT_A.0);
        Self::CONCERT_HERTZ * (above / Self::IN_OCTAVE).exp2()
    }

    /// `None` — такой частоты не бывает.
    pub fn from_hertz(hertz: f64) -> Option<Self> {
        let is_heard = hertz.is_finite() && hertz > 0.0;
        is_heard.then(|| {
            let above = (hertz / Self::CONCERT_HERTZ).log2() * Self::IN_OCTAVE;
            Self((above + f64::from(Self::CONCERT_A.0)) as f32)
        })
    }
}

/// Устойчивый номер звучания ноты. Один паттерн стоит в песне много раз и ходит по кругу, поэтому номера ноты мало:
/// нужно ещё и место, на котором она сыграна.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NoteId {
    /// Номер ноты в проекте.
    pub note: u64,
    /// Какое это её звучание: своё число у каждого клипа и каждого повтора. Как его составить, решает тот, кто
    /// собирает партитуру.
    pub place: u64,
}

impl NoteId {
    /// Нота, которая звучит в песне один раз.
    pub const fn once(note: u64) -> Self {
        Self { note, place: 0 }
    }
}

/// Нота одного инструмента.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: NoteId,
    pub at: ProjectTime,
    /// Момент, когда ноту отпустили. Инструмент звучит и после него: стихает.
    pub let_go: ProjectTime,
    pub pitch: Pitch,
    /// Сила; единица — обычная.
    pub strength: f32,
    /// Необязательные свойства этой ноты по именам: число в единицах, которые назвало описание узла (панорама,
    /// скольжение), выключатель или вариант из списка узла, названный именем (штрих). Свойство, которого узел не знает,
    /// и вариант, которого в списке нет, ничего не меняют и из партитуры не пропадают.
    pub expression: Vec<(Id, KnobValue)>,
}

impl Note {
    /// Нота обычной силы.
    pub const fn new(id: NoteId, at: ProjectTime, let_go: ProjectTime, pitch: Pitch) -> Self {
        Self {
            id,
            at,
            let_go,
            pitch,
            strength: 1.0,
            expression: Vec::new(),
        }
    }

    /// Нота, начало и конец которой стоят на своих опорах: на доле такта или на моменте проекта.
    pub fn between(id: NoteId, from: Anchor, to: Anchor, map: &TempoMap, pitch: Pitch) -> Self {
        Self::new(id, from.place(map), to.place(map), pitch)
    }

    #[must_use]
    pub const fn with_strength(mut self, strength: f32) -> Self {
        self.strength = strength;
        self
    }

    /// Та же нота с этим свойством. Прежнее значение свойства заменяется.
    #[must_use]
    pub fn with(mut self, property: Id, value: impl Into<KnobValue>) -> Self {
        self.expression.retain(|(known, _)| *known != property);
        self.expression.push((property, value.into()));
        self
    }

    pub(crate) fn expressed(&self, property: Id) -> Option<&KnobValue> {
        let known = self.expression.iter().find(|(id, _)| *id == property);
        known.map(|(_, value)| value)
    }
}

/// Ноты одного узла.
#[derive(Clone, Debug, PartialEq)]
pub struct Notes {
    pub node: NodeKey,
    pub list: Vec<Note>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tempo::{Beat, Meter, Tempo};

    #[test]
    fn semitones_and_hertz_agree() {
        assert_eq!(Pitch::CONCERT_A.hertz(), 440.0);
        assert!((Pitch(60.0).hertz() - 261.625_565_3).abs() < 1e-6);
        assert!((Pitch(57.5).hertz() - 226.446_1).abs() < 1e-3);
        for pitch in [0.0, 21.25, 69.0, 127.0] {
            let there = Pitch::from_hertz(Pitch(pitch).hertz()).unwrap();
            assert!((there.0 - pitch).abs() < 1e-4, "{pitch}");
        }
        assert_eq!(Pitch::from_hertz(0.0), None);
        assert_eq!(Pitch::from_hertz(f64::NAN), None);
    }

    /// Темп падает вдвое посреди ноты: первая её четверть длится полсекунды, вторая — секунду.
    #[test]
    fn a_note_in_beats_lives_through_a_change_of_tempo() {
        let tempo = |bpm| Tempo::from_bpm(bpm).unwrap();
        let steady = TempoMap::steady(tempo(120.0), Meter::COMMON);
        let slowing = steady.clone().with_tempo(Beat::new(8, 0, 1), tempo(60.0));
        let ends = [7, 9].map(|quarter| Anchor::Beat(Beat::new(quarter, 0, 1)));
        let seconds = |map: &TempoMap| {
            let [from, to] = ends;
            let note = Note::between(NoteId::once(1), from, to, map, Pitch::CONCERT_A);
            (note.let_go.ticks() - note.at.ticks()) as f64 / crate::TICKS_PER_SECOND as f64
        };
        assert_eq!((seconds(&steady), seconds(&slowing.unwrap())), (1.0, 1.5));
    }

    #[test]
    fn a_property_has_one_value() {
        let pan = Id::new("pan").unwrap();
        let note = Note::new(
            NoteId::once(1),
            ProjectTime::ZERO,
            ProjectTime::ZERO,
            Pitch(60.0),
        );
        let note = note.with(pan, 10.0).with(pan, -20.0);
        assert_eq!(note.expression, [(pan, KnobValue::Number(-20.0))]);
        assert_eq!(note.expressed(Id::new("slide").unwrap()), None);
    }
}
