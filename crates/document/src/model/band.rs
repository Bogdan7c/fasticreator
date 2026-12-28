//! Инструменты и паттерны вместе: всё, что нужно клипу, чтобы звучать самому.
//!
//! Тем же набором ездит скопированный клип: оригинал могли убрать, а вставленная копия обязана играть.
use crate::model::{
    difference::{Compare, DocumentObject},
    ids::{IdAllocator, InstrumentId, PatternId},
    inherit::inherits,
    instrument::{Instrument, Instruments},
    pattern::{Pattern, Patterns},
    performance::Performance,
    wanted::{Picked, Wanted},
    weight::{PartsApart, SharedPart},
};
use std::collections::HashMap;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Band {
    pub(in crate::model) instruments: Instruments,
    pub(in crate::model) patterns: Patterns,
}

inherits!(Band { ; instruments, patterns });

/// Во что превратились инструменты и паттерны за одно копирование. Половины разрезанного клипа и в копии играют один паттерн
/// одним инструментом.
#[derive(Debug, Clone, Default)]
pub(in crate::model) struct CopiedMusic {
    instruments: HashMap<InstrumentId, InstrumentId>,
    patterns: HashMap<PatternId, PatternId>,
}

impl Band {
    /// Берёт у `now` выбранное: инструменты, паттерны и ноты.
    pub(in crate::model) fn take(&mut self, now: &Self, picked: Picked<'_>) {
        if self.is_same(now) {
            return;
        }
        let instruments = |id| DocumentObject::Instrument(id);
        self.instruments
            .take(&now.instruments, picked, instruments, |id, own, now| {
                let has = |property| picked.takes(instruments(id), property);
                own.take(now, Wanted::of(&has));
            });
        let patterns = |id| DocumentObject::Pattern(id);
        self.patterns
            .take(&now.patterns, picked, patterns, |id, own, now| {
                own.take_all(now, id, picked);
            });
    }

    /// Набор из записи. Чего в нём не хватает, скажет проверка документа.
    pub(crate) fn restored(
        instruments: Vec<(InstrumentId, Instrument)>,
        patterns: Vec<(PatternId, Pattern)>,
    ) -> Self {
        let mut band = Self::default();
        for (id, instrument) in instruments {
            band.instruments.put(id, instrument);
        }
        for (id, pattern) in patterns {
            band.patterns.put(id, pattern);
        }
        band
    }

    pub const fn instruments(&self) -> &Instruments {
        &self.instruments
    }

    pub const fn patterns(&self) -> &Patterns {
        &self.patterns
    }

    pub(in crate::model) fn is_same(&self, other: &Self) -> bool {
        self.instruments.is_same(&other.instruments) && self.patterns.is_same(&other.patterns)
    }

    /// Возвращает общими с `before` инструменты и паттерны, которые такие же.
    pub(in crate::model) fn rejoin(&mut self, before: &Self) {
        self.instruments.rejoin(&before.instruments);
        self.patterns.rejoin(&before.patterns);
    }

    pub fn is_empty(&self) -> bool {
        self.instruments.is_empty() && self.patterns.is_empty()
    }

    /// Отдаёт скопированному клипу его собственные инструмент и ноты. Оригиналы берут в `source`: это бывает и другой
    /// проект.
    pub(in crate::model) fn give_copy(
        &mut self,
        performance: &mut Performance,
        source: &Self,
        copied: &mut CopiedMusic,
        ids: &mut IdAllocator,
    ) {
        let instrument = self.copy_instrument(performance.instrument(), source, copied, ids);
        performance.move_to(instrument, |pattern| {
            self.copy_pattern(pattern, source, copied, ids)
        });
    }

    fn copy_instrument(
        &mut self,
        own: InstrumentId,
        source: &Self,
        copied: &mut CopiedMusic,
        ids: &mut IdAllocator,
    ) -> InstrumentId {
        if let Some(known) = copied.instruments.get(&own) {
            return *known;
        }
        let copy = ids.instrument_like(own);
        copied.instruments.insert(own, copy);
        if let Some(instrument) = source.instruments.get(own) {
            self.instruments.put(copy, instrument.clone());
        }
        copy
    }

    fn copy_pattern(
        &mut self,
        own: PatternId,
        source: &Self,
        copied: &mut CopiedMusic,
        ids: &mut IdAllocator,
    ) -> PatternId {
        if let Some(known) = copied.patterns.get(&own) {
            return *known;
        }
        let copy = ids.pattern_like(own);
        copied.patterns.insert(own, copy);
        if let Some(pattern) = source.patterns.get(own) {
            // Сперва инструменты: номер им раздаёт тот же счётчик, что и нотам.
            let players: HashMap<_, _> = pattern
                .parts()
                .map(|(player, _)| (player, self.copy_instrument(player, source, copied, ids)))
                .collect();
            let pattern = pattern.copied(|player| players[&player], |note| ids.note_like(note));
            self.patterns.put(copy, pattern);
        }
        copy
    }

    /// Только то, на чём играют `performances`.
    pub(in crate::model) fn only<'a>(
        &self,
        performances: impl Iterator<Item = &'a Performance>,
    ) -> Self {
        let mut only = self.clone();
        only.keep_played(performances);
        only
    }

    /// Убирает инструменты и паттерны, на которые никто не смотрит.
    pub(in crate::model) fn keep_played<'a>(
        &mut self,
        performances: impl Iterator<Item = &'a Performance>,
    ) {
        let (mut players, mut patterns) = (Vec::new(), Vec::new());
        for performance in performances {
            players.push(performance.instrument());
            patterns.extend(performance.patterns());
        }
        for pattern in &patterns {
            let pattern = self.patterns.get(*pattern).into_iter();
            players.extend(pattern.flat_map(|pattern| pattern.parts().map(|(player, _)| player)));
        }
        self.patterns.retain(|id| patterns.contains(&id));
        self.instruments.retain(|id| players.contains(&id));
    }

    /// Берёт из другого проекта всё, чего здесь ещё нет.
    pub(in crate::model) fn take_missing(&mut self, other: &Self) {
        for (id, instrument) in other.instruments.iter() {
            if self.instruments.get(id).is_none() {
                self.instruments.put(id, instrument.clone());
            }
        }
        for (id, pattern) in other.patterns.iter() {
            if self.patterns.get(id).is_none() {
                self.patterns.put(id, pattern.clone());
            }
        }
    }

    /// Есть ли всё, на чём клип играет: инструмент, паттерны и партия инструмента в каждом.
    pub(in crate::model) fn has_all_of(&self, performance: &Performance) -> bool {
        let has_part = |pattern: PatternId| {
            let pattern = self.patterns.get(pattern);
            pattern.is_some_and(|known| known.part(performance.instrument()).is_some())
        };
        self.instruments.get(performance.instrument()).is_some()
            && performance.patterns().all(has_part)
    }

    pub(in crate::model) fn note_shared(&self, found: &mut Vec<SharedPart>) {
        self.instruments.note_shared(found);
        self.patterns.note_shared(found);
    }

    pub(in crate::model) fn weight_apart(&self, other: &Self, parts: &mut PartsApart) -> usize {
        self.instruments.weight_apart(&other.instruments, parts)
            + self.patterns.weight_apart(&other.patterns, parts)
    }
}
