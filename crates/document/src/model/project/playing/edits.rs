//! Правки музыки: вставить инструмент, поправить ноты, покрутить инструмент, сменить темп и лад.
use super::{Clip, ClipOpError, ClipSpec, Project};
use crate::model::{
    ids::{ClipId, InstrumentId, NoteId, PatternId},
    instrument::{Instrument, InstrumentKind},
    music::{Bpm, Key},
    pattern::{Note, Pattern},
    performance::{Hits, Performance, Plays, Repeats},
    project::{EditOutcome, InsertedMedia, MediaPlace},
    time::TimeRange,
};
use effect_catalog::KnobValues;
use property::{Id, KnobValue};
use sound::{Anchor, Beat, Meter, ProjectTime};
use std::sync::Arc;

/// Новый клип с инструментом.
#[derive(Debug, Clone, PartialEq)]
pub struct InstrumentPlace {
    pub instrument: Instrument,
    pub timeline: TimeRange,
    pub place: MediaPlace,
    pub plays: NewPlay,
}

/// Что новый клип играет.
#[derive(Debug, Clone, PartialEq)]
pub enum NewPlay {
    /// Свой паттерн с такими нотами. `None` вместо длины — столько тактов, сколько накрывает клип.
    Notes {
        notes: Vec<Note>,
        length: Option<Anchor>,
        repeats: Repeats,
    },
    Hits(Hits),
}

impl NewPlay {
    /// Пустой паттерн, в который ноты ещё поставят.
    pub const EMPTY: Self = Self::Notes {
        notes: Vec::new(),
        length: None,
        repeats: Repeats::Once,
    };
}

/// Поставленный клип и всё, что появилось вместе с ним.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedInstrument {
    pub inserted: InsertedMedia,
    pub instrument: InstrumentId,
    pub pattern: Option<PatternId>,
    pub notes: Vec<NoteId>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InstrumentEdit {
    Rename(String),
    /// Постоянные значения ручек, для всех клипов этого инструмента.
    SetKnobs(KnobValues),
    /// Другой инструмент играет те же ноты.
    BecomeKind(InstrumentKind),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PatternEdit {
    Rename(String),
    SetLength(Anchor),
    /// Вся пачка разом: либо меняются все ноты, либо ни одной.
    Notes(Vec<NoteEdit>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum NoteEdit {
    Add {
        /// Чья партия. `None` — единственная в паттерне.
        instrument: Option<InstrumentId>,
        note: Note,
    },
    Change {
        note: NoteId,
        change: NoteChange,
    },
    Remove(NoteId),
}

/// Что меняется у ноты. Не названное остаётся.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NoteChange {
    pub from: Option<Anchor>,
    pub to: Option<Anchor>,
    pub pitch: Option<f32>,
    pub strength: Option<f32>,
    /// Свойства по именам. `None` убирает своё значение: дальше действует обычное.
    pub expression: Vec<(Id, Option<KnobValue>)>,
}

impl NoteChange {
    /// Нота, какой она станет.
    pub fn applied_to(&self, note: &Note) -> Note {
        let mut note = note.clone();
        note.from = self.from.unwrap_or(note.from);
        note.to = self.to.unwrap_or(note.to);
        note.pitch = self.pitch.unwrap_or(note.pitch);
        note.strength = self.strength.unwrap_or(note.strength);
        for (id, value) in &self.expression {
            match value {
                Some(value) => note.expression.insert(*id, value.clone()),
                None => note.expression.remove(id),
            };
        }
        note
    }
}

/// Правка того, что играет клип.
#[derive(Debug, Clone, PartialEq)]
pub enum PerformanceEdit {
    /// Инструмент отвечает на удары. Ноты ждут, пока удары не выключат.
    PlayHits(Hits),
    /// Инструмент играет ноты: прежние, а если их не было — новый пустой паттерн.
    PlayNotes,
    /// Идёт ли паттерн по кругу.
    SetRepeats(Repeats),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MusicEdit {
    /// Один темп на всю песню.
    Tempo(Bpm),
    /// Один размер на всю песню.
    Meter(Meter),
    Key(Key),
}

impl Project {
    /// Ставит инструмент клипом: вместе с ним появляются он сам и его паттерн.
    pub(crate) fn place_instrument(
        &mut self,
        spec: InstrumentPlace,
    ) -> Result<PlacedInstrument, ClipOpError> {
        let InstrumentPlace {
            instrument,
            timeline,
            place,
            plays,
        } = spec;
        let name = instrument.name.clone();
        let id = self.ids.instrument();
        self.band.instruments.put(id, instrument);
        let (plays, pattern, notes) = match plays {
            NewPlay::Hits(hits) => {
                self.ensure_can_hear(&hits)?;
                (Plays::Hits(hits), None, Vec::new())
            }
            NewPlay::Notes {
                notes,
                length,
                repeats,
            } => {
                let length = length.unwrap_or_else(|| self.whole_bars(timeline));
                let (pattern, notes) = self.add_pattern(id, &name, length, notes)?;
                let plays = Plays::Pattern { pattern, repeats };
                (plays, Some(pattern), notes)
            }
        };
        let spec = ClipSpec::instrument(&name, Performance::new(id, plays), timeline);
        let inserted = self.insert_media(spec, place)?;
        Ok(PlacedInstrument {
            inserted,
            instrument: id,
            pattern,
            notes,
        })
    }

    /// Сколько тактов накрывает отрезок: столько длится новый паттерн.
    fn whole_bars(&self, timeline: TimeRange) -> Anchor {
        let map = self.music.map();
        let [start, end] = [timeline.start(), timeline.end()]
            .map(|at| map.beat_at(ProjectTime::from_ticks(at.ticks())).places());
        let bar = self.music.meter().bar().places();
        let bars = (end - start + bar - 1).div_euclid(bar).max(1);
        Anchor::Beat(Beat::from_places(bar * bars))
    }

    fn add_pattern(
        &mut self,
        instrument: InstrumentId,
        name: &str,
        length: Anchor,
        notes: Vec<Note>,
    ) -> Result<(PatternId, Vec<NoteId>), ClipOpError> {
        let mut pattern = Pattern::new(name.to_owned(), length, instrument);
        if !pattern.set_length(length) {
            return Err(ClipOpError::PatternLengthRejected);
        }
        let id = self.ids.pattern();
        let mut added = Vec::with_capacity(notes.len());
        for note in notes {
            if !note.is_playable() {
                return Err(ClipOpError::NoteRejected);
            }
            let number = self.ids.note();
            pattern.put(instrument, number, note);
            added.push(number);
        }
        self.band.patterns.put(id, pattern);
        Ok((id, added))
    }

    pub(crate) fn edit_instrument(
        &mut self,
        instrument: InstrumentId,
        edit: InstrumentEdit,
    ) -> Result<EditOutcome, ClipOpError> {
        let known = self.band.instruments.get(instrument);
        let mut changed = (**known.ok_or(ClipOpError::InstrumentNotFound)?).clone();
        self.ensure_unlocked(|own| own.instrument() == instrument)?;
        match edit {
            // Стёртое имя — это отказ от правки, а не безымянный инструмент.
            InstrumentEdit::Rename(name) if name.trim().is_empty() => {}
            InstrumentEdit::Rename(name) => changed.name = name.trim().to_owned(),
            InstrumentEdit::SetKnobs(values) => {
                for (knob, value) in values {
                    if changed.knob(knob).is_none() {
                        return Err(ClipOpError::EffectKnobNotFound { knob });
                    }
                    if !changed.set(knob, &value) {
                        return Err(ClipOpError::KnobValueRejected { knob });
                    }
                }
            }
            InstrumentEdit::BecomeKind(kind) if kind == changed.kind => {}
            InstrumentEdit::BecomeKind(kind) => changed.become_kind(kind),
        }
        let is_changed = self.band.instruments.get(instrument).map(AsRef::as_ref) != Some(&changed);
        if is_changed {
            self.band.instruments.put(instrument, changed);
        }
        Ok(EditOutcome::of(is_changed))
    }

    /// Правит паттерн и отдаёт номера новых нот по порядку.
    pub(crate) fn edit_pattern(
        &mut self,
        pattern: PatternId,
        edit: PatternEdit,
    ) -> Result<(EditOutcome, Vec<NoteId>), ClipOpError> {
        let known = self.band.patterns.get(pattern);
        let known = known.ok_or(ClipOpError::PatternNotFound)?.clone();
        self.ensure_unlocked(|own| own.patterns().any(|own| own == pattern))?;
        let mut changed = (*known).clone();
        let mut added = Vec::new();
        match edit {
            PatternEdit::Rename(name) if name.trim().is_empty() => {}
            PatternEdit::Rename(name) => changed.name = name.trim().to_owned(),
            PatternEdit::SetLength(length) => {
                if !changed.set_length(length) {
                    return Err(ClipOpError::PatternLengthRejected);
                }
            }
            PatternEdit::Notes(edits) => {
                for edit in edits {
                    added.extend(self.edit_note(&mut changed, edit)?);
                }
            }
        }
        let is_changed = changed != *known;
        if is_changed {
            self.band.patterns.put(pattern, changed);
        }
        Ok((EditOutcome::of(is_changed), added))
    }

    /// Правит одну ноту. Отдаёт номер новой.
    fn edit_note(
        &mut self,
        pattern: &mut Pattern,
        edit: NoteEdit,
    ) -> Result<Option<NoteId>, ClipOpError> {
        match edit {
            NoteEdit::Add { instrument, note } => {
                if !note.is_playable() {
                    return Err(ClipOpError::NoteRejected);
                }
                let player = instrument.or_else(|| {
                    let mut players = pattern.parts().map(|(player, _)| player);
                    players.next().filter(|_| players.next().is_none())
                });
                let known = player.filter(|player| self.band.instruments.get(*player).is_some());
                let player = known.ok_or(ClipOpError::InstrumentNotFound)?;
                let id = self.ids.note();
                pattern.put(player, id, note);
                Ok(Some(id))
            }
            NoteEdit::Change { note, change } => {
                let (_, known) = pattern.note(note).ok_or(ClipOpError::NoteNotFound)?;
                let changed = change.applied_to(known);
                if !changed.is_playable() {
                    return Err(ClipOpError::NoteRejected);
                }
                pattern.change(note, |note| *note = changed);
                Ok(None)
            }
            NoteEdit::Remove(note) => {
                let is_removed = pattern.remove(note);
                is_removed.then_some(None).ok_or(ClipOpError::NoteNotFound)
            }
        }
    }

    pub(crate) fn edit_performance(
        &mut self,
        clip: ClipId,
        edit: PerformanceEdit,
    ) -> Result<EditOutcome, ClipOpError> {
        let known = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        let mut performance = known
            .performance()
            .ok_or(ClipOpError::InstrumentExpected)?
            .clone();
        // Половины разрезанного клипа играют вместе, но на что отвечает каждая, решают порознь.
        self.editable_clip_mut(clip)?;
        match edit {
            PerformanceEdit::PlayHits(hits) => {
                self.ensure_can_hear(&hits)?;
                performance.play_hits(hits);
            }
            PerformanceEdit::PlayNotes => {
                if performance.pattern().is_some() {
                    return Ok(EditOutcome::Unchanged);
                }
                let (pattern, repeats) = match performance.resting() {
                    Some(resting) => resting,
                    None => (self.empty_pattern_for(clip)?, Repeats::Once),
                };
                performance.play_pattern(pattern, repeats);
            }
            PerformanceEdit::SetRepeats(repeats) => {
                let (pattern, _) = performance.pattern().ok_or(ClipOpError::NotesExpected)?;
                performance.play_pattern(pattern, repeats);
            }
        }
        let own = self.editable_clip_mut(clip)?;
        let own = own.performance_mut();
        let own = own.ok_or(ClipOpError::InstrumentExpected)?;
        let is_changed = *own != performance;
        if is_changed {
            *own = performance;
        }
        Ok(EditOutcome::of(is_changed))
    }

    fn empty_pattern_for(&mut self, clip: ClipId) -> Result<PatternId, ClipOpError> {
        let clip = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        let performance = clip.performance();
        let instrument = performance.map(Performance::instrument);
        let instrument = instrument.ok_or(ClipOpError::InstrumentExpected)?;
        let (name, length) = (clip.name().to_owned(), self.whole_bars(clip.timeline()));
        let (pattern, _) = self.add_pattern(instrument, &name, length, Vec::new())?;
        Ok(pattern)
    }

    /// Можно ли слушать удары этих клипов: каждый стоит в том же монтаже и участвует в физике. Круг через сам звук отвергнет
    /// правило документа.
    fn ensure_can_hear(&self, hits: &Hits) -> Result<(), ClipOpError> {
        if hits.of.is_empty() {
            return Err(ClipOpError::HitsRejected);
        }
        for struck in &hits.of {
            let known = self.clip(*struck).ok_or(ClipOpError::ClipNotFound)?;
            if known.physics().is_none() {
                return Err(ClipOpError::HitsRejected);
            }
        }
        let is_number = |pitch: f32| (Note::LOWEST..=Note::HIGHEST).contains(&pitch);
        let is_length = match hits.length {
            Anchor::Beat(length) => length > Beat::ZERO,
            Anchor::Time(length) => length > ProjectTime::ZERO,
        };
        if !hits.pitch.is_none_or(is_number) || !is_length {
            return Err(ClipOpError::HitsRejected);
        }
        Ok(())
    }

    pub(crate) fn edit_music(&mut self, edit: MusicEdit) -> EditOutcome {
        let mut changed = (*self.music).clone();
        match edit {
            MusicEdit::Tempo(bpm) => changed.set_bpm(bpm),
            MusicEdit::Meter(meter) => changed.set_meter(meter),
            MusicEdit::Key(key) => changed.key = key,
        }
        let is_changed = changed != *self.music;
        if is_changed {
            self.music = Arc::new(changed);
        }
        EditOutcome::of(is_changed)
    }
}

impl Clip {
    /// Клипы, чьи удары этот слушает.
    pub fn struck(&self) -> &[ClipId] {
        let hits = self.performance().and_then(Performance::hits);
        hits.map_or(&[], |hits| &hits.of)
    }
}
