//! Чем отличаются инструменты и паттерны. Каждая нота — свой объект: двое правят разные ноты одного паттерна и не спорят.
use super::{Both, Found, own_changes};
use crate::model::{
    band::Band,
    difference::DocumentObject,
    ids::NoteId,
    pattern::{Note, Pattern},
    project::place::Place,
};
use std::{collections::BTreeMap, sync::Arc};

impl Found {
    pub(super) fn band(&mut self, bands: Both<&Band>) {
        let instruments = bands.map(|band| band.instruments().iter().collect());
        self.compare(
            instruments,
            |id, _| (Place::MAIN, DocumentObject::Instrument(id)),
            |_, both| own_changes(both.map(|one| one.map(Arc::as_ref))),
        );
        let patterns = bands.map(|band| band.patterns().iter().collect());
        self.compare(
            patterns,
            |id, _| (Place::MAIN, DocumentObject::Pattern(id)),
            |found, both: Both<Option<&Arc<Pattern>>>| {
                if let [Some(was), Some(now)] = both
                    && Arc::ptr_eq(was, now)
                {
                    return Vec::new();
                }
                let patterns = both.map(|one| one.map(Arc::as_ref));
                found.notes(patterns);
                own_changes(patterns)
            },
        );
    }

    fn notes(&mut self, patterns: Both<Option<&Pattern>>) {
        let notes = patterns.map(|pattern| -> BTreeMap<NoteId, &Note> {
            let notes = pattern.into_iter().flat_map(Pattern::notes);
            notes.map(|(_, id, note)| (id, note)).collect()
        });
        self.compare(
            notes,
            |id, _| (Place::MAIN, DocumentObject::Note(id)),
            |_, both| own_changes(both),
        );
    }
}
