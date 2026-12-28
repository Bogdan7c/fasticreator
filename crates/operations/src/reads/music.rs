//! Инструменты, паттерны и ноты проекта, темп и лад, и чем инструменты вообще бывают.
use super::knobs::KnobDescription;
use crate::{
    report::object_name,
    wire::{
        Wire,
        amounts::{Plain, Semitones},
        ids::Key,
        knobs::KnobValues,
        music::{InstrumentSound, Meter, MusicKey, Note, PatternMoment, Tempo},
        time::Span,
    },
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use document::model::{
    difference::DocumentObject,
    ids::{ClipId, InstrumentId, NoteId, PatternId},
    instrument::Instrument,
    music::Music,
    pattern::Pattern,
    project::{Clip, PlayedNote, Project},
    sound_nodes::{Wakes, holds_notes, wakes},
};
use protocol::ObjectId;
use schemars::JsonSchema;
use serde::Serialize;
use sound::{Anchor, Node};

/// Темп, размер и лад.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct MusicView {
    /// Четвертей в минуту, с начала песни.
    pub tempo: Tempo,
    pub meter: Meter,
    pub key: MusicKey,
    /// Дальнейшие перемены темпа. Их ставит только файл проекта: `music.set_tempo` задаёт один темп на всю песню.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tempo_changes: Vec<TempoChange>,
    /// То же с размером.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub meter_changes: Vec<MeterChange>,
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct TempoChange {
    /// От начала песни.
    pub from: PatternMoment,
    pub tempo: Tempo,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct MeterChange {
    /// Номер такта, с нуля.
    pub bar: i64,
    pub meter: Meter,
}

impl MusicView {
    pub(super) fn of(music: &Music) -> Self {
        let tempos = music.tempos().iter().skip(1);
        let meters = music.meters().iter().skip(1);
        Self {
            tempo: Tempo::write(&music.bpm()),
            meter: Meter::write(&music.meter()),
            key: MusicKey::write(&music.key),
            tempo_changes: tempos
                .map(|mark| TempoChange {
                    from: PatternMoment::write(&Anchor::Beat(mark.from)),
                    tempo: Tempo::write(&mark.bpm),
                })
                .collect(),
            meter_changes: meters
                .map(|mark| MeterChange {
                    bar: mark.bar,
                    meter: Meter::write(&mark.meter),
                })
                .collect(),
        }
    }
}

fn clips(ids: Vec<ClipId>) -> Vec<ObjectId> {
    let ids = ids.into_iter().map(DocumentObject::Clip);
    ids.map(object_name).collect()
}

/// Инструмент проекта.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct InstrumentView {
    pub instrument: ObjectId,
    #[schemars(extend("x-content" = true))]
    pub name: String,
    pub sound: InstrumentSound,
    /// Есть ли такой у этой программы. Незнакомый хранит всё, что о нём известно, и молчит.
    pub is_known: bool,
    /// Постоянные значения ручек, у незнакомого инструмента — какими их записали.
    pub values: KnobValues,
    /// Ручки и свойства нот, которых этот инструмент не знает. Они хранятся в проекте, а в звуке их нет.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub not_understood: Vec<Key>,
    /// Собственная запись поставщика, в base64.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("contentEncoding" = "base64", "x-content" = true))]
    pub state: Option<String>,
    /// Имя выхода, в который инструмент играет. Не назван — на дорожку своего клипа.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-content" = true))]
    pub output: Option<String>,
    /// Клипы, которые им звучат, во всём проекте.
    pub clips: Vec<ObjectId>,
}

impl InstrumentView {
    pub(super) fn of(project: &Project, id: InstrumentId, instrument: &Instrument) -> Self {
        let state = instrument.state.as_deref();
        Self {
            instrument: object_name(DocumentObject::Instrument(id)),
            name: instrument.name.clone(),
            sound: InstrumentSound::write(&instrument.kind),
            is_known: instrument.node().is_some(),
            values: KnobValues::write(instrument.values()),
            not_understood: project
                .not_understood_by(id)
                .into_iter()
                .map(|id| Key::write(&id))
                .collect(),
            state: state.map(|state| STANDARD.encode(state)),
            output: instrument.output.clone(),
            clips: clips(project.clips_playing(id)),
        }
    }
}

/// Паттерн без самих нот: их отдаёт `pattern.notes` страницами.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct PatternView {
    pub pattern: ObjectId,
    #[schemars(extend("x-content" = true))]
    pub name: String,
    /// Длина круга.
    pub length: PatternMoment,
    pub parts: Vec<PartView>,
    /// Клипы, которые его играют или держат про запас, во всём проекте.
    pub clips: Vec<ObjectId>,
}

/// Партия одного инструмента.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct PartView {
    pub instrument: ObjectId,
    pub notes: usize,
}

impl PatternView {
    pub(super) fn of(project: &Project, id: PatternId, pattern: &Pattern) -> Self {
        let parts = pattern.parts().map(|(instrument, part)| PartView {
            instrument: object_name(DocumentObject::Instrument(instrument)),
            notes: part.len(),
        });
        Self {
            pattern: object_name(DocumentObject::Pattern(id)),
            name: pattern.name.clone(),
            length: PatternMoment::write(&pattern.length),
            parts: parts.collect(),
            clips: clips(project.clips_with_pattern(id)),
        }
    }
}

/// Нота паттерна.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct NoteView {
    pub note: ObjectId,
    pub pattern: ObjectId,
    /// Чья это партия.
    pub instrument: ObjectId,
    #[serde(flatten)]
    pub is: Note,
}

impl NoteView {
    pub(super) fn all(id: PatternId, pattern: &Pattern) -> impl Iterator<Item = Self> + '_ {
        let notes = pattern.notes();
        notes.map(move |(instrument, note, is)| Self {
            note: object_name(DocumentObject::Note(note)),
            pattern: object_name(DocumentObject::Pattern(id)),
            instrument: object_name(DocumentObject::Instrument(instrument)),
            is: Note::write(is),
        })
    }

    pub(super) fn find(project: &Project, note: NoteId) -> Option<Self> {
        let id = project.pattern_of_note(note)?;
        let pattern = project.patterns().get(id)?;
        let name = object_name(DocumentObject::Note(note));
        Self::all(id, pattern).find(|view| view.note == name)
    }
}

/// Нота клипа там, где она звучит на монтаже: уже с темпом, кругами, скоростью и краями клипа.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct PlayedNoteView {
    pub note: ObjectId,
    /// Который это круг паттерна, с нуля. Слева от его начала счёт идёт назад.
    pub round: i64,
    pub timeline: Span,
    pub pitch: Semitones,
    pub strength: Plain,
    /// Началась раньше клипа: здесь её продолжение.
    pub is_held_over: bool,
    /// Звучала бы и дальше, если бы клип не кончился.
    pub goes_on: bool,
}

impl PlayedNoteView {
    pub(super) fn all(project: &Project, clip: &Clip) -> Vec<Self> {
        let Some(placing) = project.placing(clip) else {
            return Vec::new();
        };
        let known = |played: PlayedNote| {
            let (_, note) = placing.pattern().note(played.note)?;
            Some(Self {
                note: object_name(DocumentObject::Note(played.note)),
                round: played.round,
                timeline: Span::write(&played.timeline),
                pitch: Semitones(note.pitch),
                strength: Plain(note.strength),
                is_held_over: played.is_held_over,
                goes_on: played.goes_on,
            })
        };
        placing.played().into_iter().filter_map(known).collect()
    }
}

/// Инструмент, который умеет программа.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct InstrumentDescription {
    pub name: Key,
    pub title: String,
    pub about: String,
    /// Играет ли он ноты. Ветер их не играет: он звучит, пока идёт клип.
    pub takes_notes: bool,
    /// Держится ли звук, пока ноту не отпустят. У колокола и барабана он отмерен от удара.
    pub holds_notes: bool,
    /// Есть ли у него своя высота для ударов. Нет — на удар он играет ноту.
    pub takes_hits: bool,
    /// Звучит всё время, пока идёт клип, без нот и ударов.
    pub plays_itself: bool,
    pub knobs: Vec<KnobDescription>,
    /// Свойства отдельной ноты, которые он понимает: их пишут в `expression`.
    pub expression: Vec<KnobDescription>,
}

impl InstrumentDescription {
    pub(crate) fn of(node: &Node) -> Self {
        let expression = node.notes().map(|port| &port.expression[..]);
        let described = |knobs: &[property::Knob]| -> Vec<_> {
            knobs.iter().map(KnobDescription::of).collect()
        };
        Self {
            name: Key::write(&node.id()),
            title: node.name().to_owned(),
            about: node.about().to_owned(),
            takes_notes: node.notes().is_some(),
            holds_notes: holds_notes(node),
            takes_hits: node.hits().is_some(),
            plays_itself: wakes(node) == Wakes::Itself,
            knobs: described(node.knobs()),
            expression: described(expression.unwrap_or_default()),
        }
    }
}
