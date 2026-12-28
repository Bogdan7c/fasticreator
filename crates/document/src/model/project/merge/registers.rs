//! Слияние всего, что ни в одном монтаже не стоит: настройки, файлы, предметы, таблицы, форматы и составные клипы.
use super::Sides;
use crate::model::{
    inherit::{Inherit, Way, pick},
    project::{Project, frames::Formats},
};
use std::sync::Arc;

impl Sides<'_> {
    /// Документ со всеми общими списками обеих правок. Главный монтаж в нём пока наш.
    pub(super) fn merged_registers(self) -> Project {
        let Self { base, ours, theirs } = self;
        Project {
            settings: ours
                .settings
                .inherited(&base.settings, &theirs.settings, Way::Edits),
            media: ours.media.merged(&base.media, &theirs.media),
            standing: Default::default(),
            montage: ours.montage.clone(),
            compounds: ours.compounds.merged(&base.compounds, &theirs.compounds),
            formats: Formats::merged([&ours.formats, &base.formats, &theirs.formats]),
            speech_fixes: pick(&ours.speech_fixes, &base.speech_fixes, &theirs.speech_fixes),
            objects: ours
                .objects
                .inherited(&base.objects, &theirs.objects, Way::Edits),
            tables: ours
                .tables
                .inherited(&base.tables, &theirs.tables, Way::Edits),
            band: ours.band.inherited(&base.band, &theirs.band, Way::Edits),
            music: if Arc::ptr_eq(&ours.music, &base.music) {
                theirs.music.clone()
            } else {
                Arc::new(ours.music.inherited(&base.music, &theirs.music, Way::Edits))
            },
            // Правка, которую ещё не выпустили, нумерует созданное сама.
            ids: if theirs.has_unconfirmed_numbers() {
                theirs.ids.clone()
            } else {
                ours.ids.clone()
            },
        }
    }
}
