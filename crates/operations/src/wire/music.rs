//! Инструменты, паттерны, ноты, темп и лад.
use super::{
    Around, Wire,
    amounts::{BeatsPerMinute, Plain, Semitones},
    clips::ClipPlace,
    field,
    ids::{ClipRef, InstrumentRef, Key, NoteRef, PatternRef},
    is_default, mirror,
    time::{Span, text_of, ticks_of},
    tracks::KnobTracks,
};
use crate::{fault::Fault, reasons, wire::knobs::KnobValues};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use document::model::{
    ids::NoteId,
    instrument::{Instrument as ModelInstrument, InstrumentKind},
    keyframe::KnobKeyframes,
    music::{Bpm, Key as ModelKey, Scale as ModelScale},
    pattern::Note as ModelNote,
    performance::{
        Hits as ModelHits, Performance as ModelPerformance, Plays as ModelPlays, Repeats as Model,
    },
    project::{
        InstrumentPlace, MediaPlace, NewPlay, NewTrackPlace, NoteChange as ModelChange,
        NoteEdit as ModelEdit,
    },
    sound_nodes::OUR_PROVIDER,
};
use protocol::RefusalCode;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use sound::{Anchor, BEAT_PLACES, Beat, Meter as ModelMeter, ProjectTime};
use std::borrow::Cow;

/// Место или длина в паттерне. Доли такта пишут в четвертях — «3/2q», время — в секундах — «0.5s». Поставленное в долях едет
/// вслед за темпом, поставленное во времени стоит на месте.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PatternMoment(pub String);

/// Знак четверти в записи места.
const QUARTER: char = 'q';

/// Четверти словами: «2q», «3/2q».
fn quarters_of(places: i64) -> String {
    let (size, whole) = (places.unsigned_abs(), BEAT_PLACES.unsigned_abs());
    let sign = if places < 0 { "-" } else { "" };
    let divisor = common_divisor(size, whole);
    match (size / divisor, whole / divisor) {
        (up, 1) => format!("{sign}{up}{QUARTER}"),
        (up, down) => format!("{sign}{up}/{down}{QUARTER}"),
    }
}

const fn common_divisor(mut one: u64, mut other: u64) -> u64 {
    while other > 0 {
        (one, other) = (other, one % other);
    }
    one
}

/// Доля, которой ровно места нет, встаёт на ближайшее: в четверти их больше миллиона.
fn places_of(quarters: &str) -> Result<i64, Fault> {
    let broken = || Fault::unreadable("pattern_moment");
    let (up, down) = super::amounts::parse_fraction(quarters).ok_or_else(broken)?;
    let far = || Fault::with_code(RefusalCode::OutOfRange, reasons::VALUE_OUT_OF_RANGE);
    let scaled = up.checked_mul(i128::from(BEAT_PLACES)).ok_or_else(far)?;
    let rounded = (scaled.abs() + down / 2) / down * scaled.signum();
    i64::try_from(rounded).map_err(|_| far())
}

impl Wire for PatternMoment {
    type Model = Anchor;

    fn read(self, _: &Around<'_>) -> Result<Anchor, Fault> {
        Ok(match self.0.strip_suffix(QUARTER) {
            Some(quarters) => Anchor::Beat(Beat::from_places(places_of(quarters)?)),
            None => Anchor::Time(ProjectTime::from_ticks(ticks_of(&self.0)?)),
        })
    }

    fn write(model: &Anchor) -> Self {
        Self(match model {
            Anchor::Beat(beat) => quarters_of(beat.places()),
            Anchor::Time(at) => text_of(at.ticks()),
        })
    }
}

impl JsonSchema for PatternMoment {
    fn schema_name() -> Cow<'static, str> {
        "PatternMoment".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "Место или длина в паттерне: в четвертях — «2q», «3/2q» — или во времени — «0.5s». Доли едут \
                            вслед за темпом, время стоит на месте.",
            "type": "string",
            "pattern": r"^-?[0-9]+(\.[0-9]+)?(/[0-9]+)?[qs]$",
            "x-clock": "pattern",
        })
    }
}

/// Чем инструмент считается.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-refusals" = ["instrument.unknown"]))]
pub struct InstrumentSound {
    /// Чей он. Не назван — инструмент самой программы. Чужой, которого здесь нет, хранит всё, что о нём сказали, и молчит.
    #[serde(default = "our_provider", skip_serializing_if = "is_ours")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    #[schemars(extend("x-content" = true))]
    pub provider: String,
    /// Имя инструмента. Свои перечисляет `instrument.catalogue`.
    #[schemars(extend("x-content" = true))]
    pub name: String,
}

fn our_provider() -> String {
    OUR_PROVIDER.to_owned()
}

fn is_ours(provider: &String) -> bool {
    provider == OUR_PROVIDER
}

impl Wire for InstrumentSound {
    type Model = InstrumentKind;

    fn read(self, _: &Around<'_>) -> Result<InstrumentKind, Fault> {
        let Self { provider, name } = self;
        let kind = InstrumentKind { provider, name };
        if is_ours(&kind.provider) && kind.node().is_none() {
            let unknown = Fault::with_code(RefusalCode::NotFound, reasons::INSTRUMENT_UNKNOWN);
            return Err(unknown.with("got", kind.name.as_str()).inside("name"));
        }
        Ok(kind)
    }

    fn write(model: &InstrumentKind) -> Self {
        let InstrumentKind { provider, name } = model;
        Self {
            provider: provider.clone(),
            name: name.clone(),
        }
    }
}

mirror! {
    /// Что бывает, когда паттерн кончился, а клип — ещё нет.
    #[derive(Copy, Default)]
    enum Repeats = Model {
        /// Дальше тихо.
        #[default]
        Once,
        /// Паттерн идёт сначала.
        Round,
    }
}

/// Нота паттерна.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Note {
    /// Начало, от начала паттерна.
    pub from: PatternMoment,
    /// Конец, тоже от начала паттерна.
    pub to: PatternMoment,
    /// Высота, как в MIDI: 69 — ля первой октавы. Бывает и доля полутона.
    pub pitch: Semitones,
    /// Сила; единица — обычная.
    #[serde(default = "usual_strength", skip_serializing_if = "is_usual_strength")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub strength: Plain,
    /// Свойства по именам: какие из них понимает инструмент, говорит `instrument.catalogue`.
    #[serde(default, skip_serializing_if = "KnobValues::is_empty")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub expression: KnobValues,
}

const fn usual_strength() -> Plain {
    Plain(1.0)
}

fn is_usual_strength(strength: &Plain) -> bool {
    *strength == usual_strength()
}

impl Wire for Note {
    type Model = ModelNote;

    fn read(self, around: &Around<'_>) -> Result<ModelNote, Fault> {
        Ok(ModelNote {
            from: field!(around, self.from, "from"),
            to: field!(around, self.to, "to"),
            pitch: field!(around, self.pitch, "pitch"),
            strength: field!(around, self.strength, "strength"),
            expression: field!(around, self.expression, "expression"),
        })
    }

    fn write(model: &ModelNote) -> Self {
        let ModelNote {
            from,
            to,
            pitch,
            strength,
            expression,
        } = model;
        Self {
            from: Wire::write(from),
            to: Wire::write(to),
            pitch: Semitones(*pitch),
            strength: Plain(*strength),
            expression: KnobValues::write(expression),
        }
    }
}

/// Что меняется у ноты. Не названное остаётся.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct NoteChange {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<PatternMoment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<PatternMoment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pitch: Option<Semitones>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strength: Option<Plain>,
    /// Свойства, которые поставить.
    #[serde(skip_serializing_if = "KnobValues::is_empty")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub expression: KnobValues,
    /// Свойства, которые вернуть к обычным.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub without: Vec<Key>,
}

impl Wire for NoteChange {
    type Model = ModelChange;

    fn read(self, around: &Around<'_>) -> Result<ModelChange, Fault> {
        let put = field!(around, self.expression, "expression");
        let put = put.into_iter().map(|(name, value)| (name, Some(value)));
        let without = field!(around, self.without, "without");
        Ok(ModelChange {
            from: field!(around, self.from, "from"),
            to: field!(around, self.to, "to"),
            pitch: field!(around, self.pitch, "pitch"),
            strength: field!(around, self.strength, "strength"),
            expression: put
                .chain(without.into_iter().map(|name| (name, None)))
                .collect(),
        })
    }

    fn write(model: &ModelChange) -> Self {
        let ModelChange {
            from,
            to,
            pitch,
            strength,
            expression,
        } = model;
        let put = expression.iter();
        let put = put.filter_map(|(name, value)| Some((*name, value.clone()?)));
        let without = expression.iter().filter(|(_, value)| value.is_none());
        Self {
            from: Wire::write(from),
            to: Wire::write(to),
            pitch: Wire::write(pitch),
            strength: Wire::write(strength),
            expression: KnobValues::write(&put.collect()),
            without: without.map(|(name, _)| Key::write(name)).collect(),
        }
    }
}

/// Правка одной ноты.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum NoteEdit {
    Add {
        /// Чья это партия. Не назван — единственный инструмент паттерна.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instrument: Option<InstrumentRef>,
        note: Note,
    },
    Change {
        note: NoteRef,
        change: NoteChange,
    },
    Remove(NoteRef),
}

impl Wire for NoteEdit {
    type Model = ModelEdit;

    fn read(self, around: &Around<'_>) -> Result<ModelEdit, Fault> {
        let add = |fault: Fault| fault.inside("add");
        let edit = |fault: Fault| fault.inside("change");
        Ok(match self {
            Self::Add { instrument, note } => ModelEdit::Add {
                instrument: instrument
                    .read(around)
                    .map_err(|fault| add(fault.inside("instrument")))?,
                note: note
                    .read(around)
                    .map_err(|fault| add(fault.inside("note")))?,
            },
            Self::Change { note, change } => ModelEdit::Change {
                note: note
                    .read(around)
                    .map_err(|fault| edit(fault.inside("note")))?,
                change: change
                    .read(around)
                    .map_err(|fault| edit(fault.inside("change")))?,
            },
            Self::Remove(note) => {
                let note: NoteId = field!(around, note, "remove");
                ModelEdit::Remove(note)
            }
        })
    }

    fn write(model: &ModelEdit) -> Self {
        match model {
            ModelEdit::Add { instrument, note } => Self::Add {
                instrument: Wire::write(instrument),
                note: Note::write(note),
            },
            ModelEdit::Change { note, change } => Self::Change {
                note: NoteRef::write(note),
                change: NoteChange::write(change),
            },
            ModelEdit::Remove(note) => Self::Remove(NoteRef::write(note)),
        }
    }
}

/// Удары, на каждый из которых инструмент отвечает.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Hits {
    /// Клипы, чьи столкновения слышны: тела того же монтажа. Разрезанный — всеми кусками.
    pub of: Vec<ClipRef>,
    /// Высота ответа. Не названа — какая у инструмента для ударов своя, а у играющего только ноты — тоника проекта.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<Semitones>,
    /// Сколько держать ноту после удара. Колоколу и барабану это безразлично.
    #[serde(default = "usual_length", skip_serializing_if = "is_usual_length")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub length: PatternMoment,
}

fn usual_length() -> PatternMoment {
    PatternMoment::write(&ModelHits::of(Vec::new()).length)
}

fn is_usual_length(length: &PatternMoment) -> bool {
    *length == usual_length()
}

impl Wire for Hits {
    type Model = ModelHits;

    fn read(self, around: &Around<'_>) -> Result<ModelHits, Fault> {
        Ok(ModelHits {
            of: field!(around, self.of, "of"),
            pitch: field!(around, self.pitch, "pitch"),
            length: field!(around, self.length, "length"),
        })
    }

    fn write(model: &ModelHits) -> Self {
        let ModelHits { of, pitch, length } = model;
        Self {
            of: Wire::write(of),
            pitch: Wire::write(pitch),
            length: Wire::write(length),
        }
    }
}

/// Паттерн, который клип играет.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayedPattern {
    pub pattern: PatternRef,
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub repeats: Repeats,
}

/// Что клип играет.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Plays {
    Notes(PlayedPattern),
    Hits(Hits),
}

/// Клип, который звучит сам. Инструмент и паттерн лежат в проекте, и два клипа вправе звучать одним.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Performance {
    pub instrument: InstrumentRef,
    pub plays: Plays,
    /// Ноты, которые ждут, пока клип отвечает на удары: их вернёт `instrument.play_notes`.
    #[serde(default, skip_serializing_if = "Option::is_none", skip_deserializing)]
    pub resting: Option<PlayedPattern>,
    /// Ключи ручек инструмента. Постоянные значения — у самого инструмента.
    #[serde(default, skip_serializing_if = "KnobTracks::is_empty")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub animation: KnobTracks,
}

impl Wire for Performance {
    type Model = ModelPerformance;

    fn read(self, around: &Around<'_>) -> Result<ModelPerformance, Fault> {
        let instrument = field!(around, self.instrument, "instrument");
        let plays = match self.plays {
            Plays::Notes(PlayedPattern { pattern, repeats }) => ModelPlays::Pattern {
                pattern: pattern
                    .read(around)
                    .map_err(|fault| fault.at_path(&path(["plays", "notes", "pattern"])))?,
                repeats: repeats.read(around)?,
            },
            Plays::Hits(hits) => {
                let hits = hits.read(around);
                ModelPlays::Hits(hits.map_err(|fault| fault.inside("hits").inside("plays"))?)
            }
        };
        let known = around.project.instruments().get(instrument);
        self.animation
            .check(|knob| known.and_then(|known| known.knob(knob)))?;
        let animation: KnobKeyframes = field!(around, self.animation, "animation");
        Ok(ModelPerformance::restored(
            instrument, plays, None, animation,
        ))
    }

    fn write(model: &ModelPerformance) -> Self {
        let played = |(pattern, repeats)| PlayedPattern {
            pattern: PatternRef::write(&pattern),
            repeats: Repeats::write(&repeats),
        };
        Self {
            instrument: InstrumentRef::write(&model.instrument()),
            plays: match model.plays() {
                ModelPlays::Pattern { pattern, repeats } => {
                    Plays::Notes(played((*pattern, *repeats)))
                }
                ModelPlays::Hits(hits) => Plays::Hits(Hits::write(hits)),
            },
            resting: model.resting().map(played),
            animation: KnobTracks::write(model.keyframes()),
        }
    }
}

fn path<const COUNT: usize>(steps: [&str; COUNT]) -> [String; COUNT] {
    steps.map(str::to_owned)
}

/// Что играет новый клип.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum NewPlays {
    /// Свой паттерн с такими нотами.
    Notes {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notes: Vec<Note>,
        /// Длина круга. Не названа — столько тактов, сколько накрывает клип.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length: Option<PatternMoment>,
        #[serde(default, skip_serializing_if = "is_default")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        repeats: Repeats,
    },
    Hits(Hits),
}

impl Default for NewPlays {
    fn default() -> Self {
        Self::write(&NewPlay::EMPTY)
    }
}

impl Wire for NewPlays {
    type Model = NewPlay;

    fn read(self, around: &Around<'_>) -> Result<NewPlay, Fault> {
        let inside = |fault: Fault| fault.inside("notes");
        Ok(match self {
            Self::Notes {
                notes,
                length,
                repeats,
            } => NewPlay::Notes {
                notes: notes
                    .read(around)
                    .map_err(|fault| inside(fault.inside("notes")))?,
                length: length
                    .read(around)
                    .map_err(|fault| inside(fault.inside("length")))?,
                repeats: repeats.read(around)?,
            },
            Self::Hits(hits) => NewPlay::Hits(field!(around, hits, "hits")),
        })
    }

    fn write(model: &NewPlay) -> Self {
        match model {
            NewPlay::Notes {
                notes,
                length,
                repeats,
            } => Self::Notes {
                notes: Wire::write(notes),
                length: Wire::write(length),
                repeats: Repeats::write(repeats),
            },
            NewPlay::Hits(hits) => Self::Hits(Hits::write(hits)),
        }
    }
}

/// Новый инструмент клипом: вместе с ним появляется и его паттерн.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewInstrument {
    pub sound: InstrumentSound,
    /// Место на таймлайне.
    pub timeline: Span,
    /// Не названо — новая нижняя дорожка.
    #[serde(default = "new_row", skip_serializing_if = "is_new_row")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub place: ClipPlace,
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub plays: NewPlays,
    /// Имя, которое увидит человек. Не названо — как зовётся сам инструмент.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-content" = true))]
    pub name: Option<String>,
    /// Постоянные значения ручек. Не названные стоят на заводских.
    #[serde(default, skip_serializing_if = "KnobValues::is_empty")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub values: KnobValues,
    /// Собственная запись поставщика, в base64: что в ней, знает только он.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("contentEncoding" = "base64", "x-content" = true))]
    pub state: Option<String>,
    /// Имя выхода, в который инструмент играет. Не назван — на дорожку своего клипа.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-content" = true))]
    pub output: Option<String>,
}

fn new_row() -> ClipPlace {
    ClipPlace::write(&MediaPlace::NewTrack(NewTrackPlace::Bottom))
}

fn is_new_row(place: &ClipPlace) -> bool {
    *place == new_row()
}

impl Wire for NewInstrument {
    type Model = InstrumentPlace;

    fn read(self, around: &Around<'_>) -> Result<InstrumentPlace, Fault> {
        let kind: InstrumentKind = field!(around, self.sound, "sound");
        let own = field!(around, self.values, "values");
        if let Some(node) = kind.node() {
            super::knobs::check_values(&own, |knob| node.knob(knob))?;
        }
        let name = self
            .name
            .unwrap_or_else(|| ModelInstrument::new(kind.clone()).name);
        let mut instrument = ModelInstrument::restored(name, kind, own);
        let state = self.state.map(|state| STANDARD.decode(state)).transpose();
        let state = state.map_err(|_| Fault::unreadable("base64").inside("state"))?;
        instrument.state = state.map(Into::into);
        instrument.output = self.output;
        Ok(InstrumentPlace {
            instrument,
            timeline: field!(around, self.timeline, "timeline"),
            place: field!(around, self.place, "place"),
            plays: field!(around, self.plays, "plays"),
        })
    }

    fn write(model: &InstrumentPlace) -> Self {
        let InstrumentPlace {
            instrument,
            timeline,
            place,
            plays,
        } = model;
        Self {
            sound: InstrumentSound::write(&instrument.kind),
            timeline: Span::write(timeline),
            place: ClipPlace::write(place),
            plays: NewPlays::write(plays),
            name: Some(instrument.name.clone()),
            values: KnobValues::write(instrument.values()),
            state: instrument.state.as_deref().map(|own| STANDARD.encode(own)),
            output: instrument.output.clone(),
        }
    }
}

/// Темп в четвертях в минуту.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(inline)]
pub struct Tempo(pub BeatsPerMinute<f64>);

impl Wire for Tempo {
    type Model = Bpm;

    fn read(self, around: &Around<'_>) -> Result<Bpm, Fault> {
        let typed = self.0.read(around)?;
        Bpm::new(typed).ok_or_else(|| {
            let wrong = Fault::with_code(RefusalCode::OutOfRange, reasons::MUSIC_WRONG);
            wrong.with("least", Bpm::SLOWEST).with("most", Bpm::FASTEST)
        })
    }

    fn write(model: &Bpm) -> Self {
        Self(BeatsPerMinute(model.value()))
    }
}

/// Размер: сколько долей в такте и каких.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-refusals" = ["music.wrong"]))]
pub struct Meter {
    pub beats: u8,
    /// Какая это доля: 4 — четверть, 8 — восьмая.
    pub unit: u8,
}

impl Meter {
    /// Доли, которыми пишут размер.
    const UNITS: [u8; 7] = [1, 2, 4, 8, 16, 32, 64];
}

impl Wire for Meter {
    type Model = ModelMeter;

    fn read(self, _: &Around<'_>) -> Result<ModelMeter, Fault> {
        let wrong = || Fault::with_code(RefusalCode::OutOfRange, reasons::MUSIC_WRONG);
        if self.beats == 0 {
            return Err(wrong().with("least", 1).inside("beats"));
        }
        ModelMeter::new(self.beats, self.unit)
            .ok_or_else(|| wrong().with("allowed", Self::UNITS.to_vec()).inside("unit"))
    }

    fn write(model: &ModelMeter) -> Self {
        Self {
            beats: model.beats(),
            unit: model.unit(),
        }
    }
}

/// Нота, от которой идёт лад.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tonic {
    C,
    CSharp,
    D,
    DSharp,
    E,
    F,
    FSharp,
    G,
    GSharp,
    A,
    ASharp,
    B,
}

impl Tonic {
    /// По порядку полутонов от до.
    const ALL: [Self; 12] = [
        Self::C,
        Self::CSharp,
        Self::D,
        Self::DSharp,
        Self::E,
        Self::F,
        Self::FSharp,
        Self::G,
        Self::GSharp,
        Self::A,
        Self::ASharp,
        Self::B,
    ];
}

/// Лад: готовый по имени или свой, ступенями от тоники в полутонах.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Scale {
    Named(ScaleName),
    Steps(#[schemars(inner(range(max = 11)))] Vec<u8>),
}

/// Имя готового лада.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ScaleName(pub Key);

impl ScaleName {
    fn names() -> Vec<&'static str> {
        ModelScale::READY.iter().map(|ready| ready.id).collect()
    }
}

impl JsonSchema for ScaleName {
    fn schema_name() -> Cow<'static, str> {
        "ScaleName".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "Имя готового лада.", "type": "string", "enum": Self::names(),
        })
    }
}

impl Wire for Scale {
    type Model = ModelScale;

    fn read(self, _: &Around<'_>) -> Result<ModelScale, Fault> {
        match self {
            Self::Named(ScaleName(name)) => ModelScale::named(&name.0).ok_or_else(|| {
                let unknown = Fault::new(reasons::VALUE_UNKNOWN_NAME).inside("named");
                unknown
                    .with("got", name.0.as_str())
                    .with("allowed", ScaleName::names())
            }),
            Self::Steps(steps) => ModelScale::from_steps(steps).ok_or_else(|| {
                let far = Fault::with_code(RefusalCode::OutOfRange, reasons::MUSIC_WRONG);
                far.with("least", 0).with("most", 11).inside("steps")
            }),
        }
    }

    fn write(model: &ModelScale) -> Self {
        model.ready().map_or_else(
            || Self::Steps(model.steps().collect()),
            |ready| Self::Named(ScaleName(Key(ready.id.to_owned()))),
        )
    }
}

/// Лад проекта. Нот он не меняет: по нему сетка подсказывает, что поставить.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-refusals" = ["music.wrong"]))]
pub struct MusicKey {
    pub tonic: Tonic,
    pub scale: Scale,
}

impl Wire for MusicKey {
    type Model = ModelKey;

    fn read(self, around: &Around<'_>) -> Result<ModelKey, Fault> {
        let scale = field!(around, self.scale, "scale");
        ModelKey::new(self.tonic as u8, scale).ok_or(Fault::new(reasons::MUSIC_WRONG))
    }

    fn write(model: &ModelKey) -> Self {
        Self {
            tonic: Tonic::ALL[usize::from(model.tonic()) % Tonic::ALL.len()],
            scale: Scale::write(&model.scale),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn quarters_are_written_shortly_and_read_exactly() {
        for (places, text) in [
            (0, "0q"),
            (BEAT_PLACES * 2, "2q"),
            (BEAT_PLACES * 3 / 2, "3/2q"),
            (-BEAT_PLACES / 12, "-1/12q"),
            (1, "1/1209600q"),
        ] {
            assert_eq!(quarters_of(places), text);
            assert_eq!(
                places_of(text.strip_suffix(QUARTER).unwrap()).unwrap(),
                places
            );
        }
        assert_eq!(places_of("0.25").unwrap(), BEAT_PLACES / 4);
        assert!(places_of("1/0").is_err());
    }

    #[test]
    fn tonics_go_by_semitones() {
        for (place, tonic) in Tonic::ALL.into_iter().enumerate() {
            assert_eq!(tonic as usize, place);
        }
    }
}
