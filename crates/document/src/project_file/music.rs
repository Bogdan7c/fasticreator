//! Инструменты, паттерны и темп в файле проекта.
//!
//! Незнакомое не теряется: инструмент без поставщика, его собственная запись, ручки и свойства нот, которых эта версия не
//! знает, читаются как есть и так же пишутся обратно.
use super::{
    LoadError,
    keyframes::{AnimatedParameterFile, knob_animation_file, knob_animation_of},
    knobs::{KnobValueFile, KnobValuesFile, knob_values_file, knob_values_of},
    numbers::Number,
    schema::is_default,
};
use crate::model::{
    band::Band,
    ids::{ClipId, InstrumentId, NoteId, PatternId},
    instrument::{Instrument, InstrumentKind},
    music::{Bpm, Key, MeterMark, Music, Scale, TempoMark},
    pattern::{Note, Pattern},
    performance::{Hits, Performance, Plays, Repeats},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use sound::{Anchor, Beat, Meter, ProjectTime};

/// Место или длина: в долях такта или во времени.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorFile {
    /// Долями четверти; в четверти их [`sound::BEAT_PLACES`].
    Beat(i64),
    Ticks(i64),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MusicFile {
    pub tempos: Vec<TempoMarkFile>,
    pub meters: Vec<MeterMarkFile>,
    pub key: KeyFile,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TempoMarkFile {
    #[serde(default, skip_serializing_if = "is_default")]
    pub from_beat: i64,
    pub bpm: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeterMarkFile {
    #[serde(default, skip_serializing_if = "is_default")]
    pub from_bar: i64,
    pub beats: u8,
    pub unit: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyFile {
    /// Полутонов от до.
    pub tonic: u8,
    /// Ступени от тоники, в полутонах.
    pub scale: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstrumentFile {
    pub id: Number,
    pub name: String,
    pub provider: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "KnobValuesFile::is_empty")]
    pub values: KnobValuesFile,
    /// Запись поставщика как есть, в base64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatternFile {
    pub id: Number,
    pub name: String,
    pub length: AnchorFile,
    pub parts: Vec<PartFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartFile {
    pub instrument: Number,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<NoteFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoteFile {
    pub id: Number,
    pub from: AnchorFile,
    pub to: AnchorFile,
    pub pitch: f32,
    pub strength: f32,
    #[serde(default, skip_serializing_if = "KnobValuesFile::is_empty")]
    pub expression: KnobValuesFile,
}

/// Что играет клип с инструментом.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerformanceFile {
    pub instrument: Number,
    pub plays: PlaysFile,
    /// Ноты, которые ждут, пока клип отвечает на удары.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resting: Option<PlayedPatternFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation: Vec<AnimatedParameterFile<KnobValueFile>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaysFile {
    Notes(PlayedPatternFile),
    Hits {
        of: Vec<Number>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pitch: Option<f32>,
        length: AnchorFile,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PlayedPatternFile {
    pub pattern: Number,
    #[serde(default, skip_serializing_if = "is_default")]
    pub round: bool,
}

impl From<Anchor> for AnchorFile {
    fn from(anchor: Anchor) -> Self {
        match anchor {
            Anchor::Beat(beat) => Self::Beat(beat.places()),
            Anchor::Time(at) => Self::Ticks(at.ticks()),
        }
    }
}

impl From<AnchorFile> for Anchor {
    fn from(file: AnchorFile) -> Self {
        match file {
            AnchorFile::Beat(places) => Self::Beat(Beat::from_places(places)),
            AnchorFile::Ticks(ticks) => Self::Time(ProjectTime::from_ticks(ticks)),
        }
    }
}

pub(super) fn music_file(music: &Music) -> MusicFile {
    MusicFile {
        tempos: music
            .tempos()
            .iter()
            .map(|mark| TempoMarkFile {
                from_beat: mark.from.places(),
                bpm: mark.bpm.value(),
            })
            .collect(),
        meters: music
            .meters()
            .iter()
            .map(|mark| MeterMarkFile {
                from_bar: mark.bar,
                beats: mark.meter.beats(),
                unit: mark.meter.unit(),
            })
            .collect(),
        key: KeyFile {
            tonic: music.key.tonic(),
            scale: music.key.scale.steps().collect(),
        },
    }
}

/// `None` — темпа, размера или лада с такими числами не бывает.
fn known_music(file: &MusicFile) -> Option<Music> {
    let tempos = file.tempos.iter().map(|mark| {
        Some(TempoMark {
            from: Beat::from_places(mark.from_beat),
            bpm: Bpm::new(mark.bpm)?,
        })
    });
    let meters = file.meters.iter().map(|mark| {
        Some(MeterMark {
            bar: mark.from_bar,
            meter: Meter::new(mark.beats, mark.unit)?,
        })
    });
    let scale = Scale::from_steps(file.key.scale.iter().copied())?;
    let key = Key::new(file.key.tonic, scale)?;
    Music::restored(
        tempos.collect::<Option<_>>()?,
        meters.collect::<Option<_>>()?,
        key,
    )
}

pub(super) fn music_of(file: Option<&MusicFile>) -> Result<Music, LoadError> {
    // У проекта старше музыки её записи нет.
    file.map_or_else(
        || Ok(Music::default()),
        |file| known_music(file).ok_or(LoadError::BrokenMusic),
    )
}

fn instrument_file(id: InstrumentId, instrument: &Instrument) -> InstrumentFile {
    InstrumentFile {
        id: id.into(),
        name: instrument.name.clone(),
        provider: instrument.kind.provider.clone(),
        kind: instrument.kind.name.clone(),
        values: knob_values_file(instrument.values()),
        state: instrument.state.as_deref().map(|own| STANDARD.encode(own)),
        output: instrument.output.clone(),
    }
}

fn instrument_of(file: &InstrumentFile) -> Result<(InstrumentId, Instrument), LoadError> {
    let kind = InstrumentKind {
        provider: file.provider.clone(),
        name: file.kind.clone(),
    };
    let state = file.state.as_ref().map(|own| STANDARD.decode(own));
    let state = state.transpose().map_err(|_| LoadError::BrokenMusic)?;
    let values = knob_values_of(&file.values)?;
    let mut instrument = Instrument::restored(file.name.clone(), kind, values);
    instrument.state = state.map(Into::into);
    instrument.output.clone_from(&file.output);
    Ok((InstrumentId::from(file.id), instrument))
}

fn pattern_file(id: PatternId, pattern: &Pattern) -> PatternFile {
    let parts = pattern.parts().map(|(instrument, part)| PartFile {
        instrument: instrument.into(),
        notes: part.iter().map(note_file).collect(),
    });
    PatternFile {
        id: id.into(),
        name: pattern.name.clone(),
        length: pattern.length.into(),
        parts: parts.collect(),
    }
}

fn note_file((id, note): (NoteId, &Note)) -> NoteFile {
    NoteFile {
        id: id.into(),
        from: note.from.into(),
        to: note.to.into(),
        pitch: note.pitch,
        strength: note.strength,
        expression: knob_values_file(&note.expression),
    }
}

fn pattern_of(file: &PatternFile) -> Result<(PatternId, Pattern), LoadError> {
    let parts = file.parts.iter().map(|part| {
        let notes = part.notes.iter().map(note_of);
        let notes = notes.collect::<Result<Vec<_>, _>>()?;
        Ok((InstrumentId::from(part.instrument), notes))
    });
    let parts = parts.collect::<Result<Vec<_>, LoadError>>()?;
    let pattern = Pattern::restored(file.name.clone(), file.length.into(), parts);
    let pattern = pattern.ok_or(LoadError::BrokenMusic)?;
    Ok((PatternId::from(file.id), pattern))
}

fn note_of(file: &NoteFile) -> Result<(NoteId, Note), LoadError> {
    let note = Note {
        from: file.from.into(),
        to: file.to.into(),
        pitch: file.pitch,
        strength: file.strength,
        expression: knob_values_of(&file.expression)?,
    };
    if !note.is_playable() {
        return Err(LoadError::BrokenMusic);
    }
    Ok((NoteId::from(file.id), note))
}

/// Записи инструментов и паттернов. Их же везёт скопированный клип.
pub(super) fn band_files(band: &Band) -> (Vec<InstrumentFile>, Vec<PatternFile>) {
    let instruments = band.instruments().iter();
    let instruments = instruments.map(|(id, one)| instrument_file(id, one));
    let patterns = band.patterns().iter();
    let patterns = patterns.map(|(id, one)| pattern_file(id, one));
    (instruments.collect(), patterns.collect())
}

pub(super) fn instruments_of(
    files: &[InstrumentFile],
) -> Result<Vec<(InstrumentId, Instrument)>, LoadError> {
    files.iter().map(instrument_of).collect()
}

pub(super) fn patterns_of(files: &[PatternFile]) -> Result<Vec<(PatternId, Pattern)>, LoadError> {
    files.iter().map(pattern_of).collect()
}

fn played_file((pattern, repeats): (PatternId, Repeats)) -> PlayedPatternFile {
    PlayedPatternFile {
        pattern: pattern.into(),
        round: repeats == Repeats::Round,
    }
}

fn played_of(file: PlayedPatternFile) -> (PatternId, Repeats) {
    let repeats = if file.round {
        Repeats::Round
    } else {
        Repeats::Once
    };
    (PatternId::from(file.pattern), repeats)
}

pub(super) fn performance_file(performance: &Performance) -> PerformanceFile {
    PerformanceFile {
        instrument: performance.instrument().into(),
        plays: match performance.plays() {
            Plays::Pattern { pattern, repeats } => {
                PlaysFile::Notes(played_file((*pattern, *repeats)))
            }
            Plays::Hits(hits) => PlaysFile::Hits {
                of: hits.of.iter().map(|clip| (*clip).into()).collect(),
                pitch: hits.pitch,
                length: hits.length.into(),
            },
        },
        resting: performance.resting().map(played_file),
        animation: knob_animation_file(performance.keyframes()),
    }
}

pub(super) fn performance_of(file: &PerformanceFile) -> Result<Performance, LoadError> {
    let plays = match &file.plays {
        PlaysFile::Notes(played) => {
            let (pattern, repeats) = played_of(*played);
            Plays::Pattern { pattern, repeats }
        }
        PlaysFile::Hits { of, pitch, length } => Plays::Hits(Hits {
            of: of.iter().copied().map(ClipId::from).collect(),
            pitch: pitch.map(super::text::finite).transpose()?,
            length: (*length).into(),
        }),
    };
    Ok(Performance::restored(
        InstrumentId::from(file.instrument),
        plays,
        file.resting.map(played_of),
        knob_animation_of(&file.animation)?,
    ))
}
