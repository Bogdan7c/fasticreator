//! Записи голоса открытого проекта: когда следующему запуску предлагать их уже незачем.
//!
//! Постоянное имя у файла есть раньше, чем дубль стоит в сохранённом проекте, и рядом с ним лежит отметка «ещё не в проекте» ([`media_engine::recording`]). Пока проект открыт, её не трогают:
//! дубль отменяют, возвращают и сохраняют снова, и каждое такое решение ещё может поменяться. Убирают её, когда с проектом расстались, а вся его работа доказанно лежит в файле. Тогда дубль либо стоит
//! в нём, либо человек убрал его сам.
//!
//! Не доказано — отметка остаётся, и запись предложит следующий запуск.
use super::{
    Reached,
    home::{Place, ProjectHome, whole},
    in_time::within,
    proof::Claim,
};
use crate::{
    model::project::Project,
    project_file::{Variants, load_document},
};
use kernel::Host;
use media_engine::recording::{
    belongs_to, is_recording_name, is_same_file, is_settled, is_unplaced,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Duration,
};

impl ProjectHome {
    /// Дубль встал в открытый проект. Отменят его и сохранят уже это — решение человека, и спрашивать о нём не станут.
    pub fn has_voices(&self, files: impl IntoIterator<Item = PathBuf>) {
        whole(&self.0.place).voices.extend(files);
    }

    /// Программа заканчивает, и вся работа до места `reached` лежит в своём файле. Работают при этом ещё могли: дубль, который встал позже, в файл не вошёл, и тогда отметок не трогают вовсе.
    pub fn is_done_with_voices(&self, host: &Host, reached: Reached) {
        let (claim, voices) = {
            let place = whole(&self.0.place);
            if place.turn != reached.turn {
                return;
            }
            (place.in_own_file(reached.work), place.all_voices())
        };
        // Сверяют после того, как записи перечислили: вставая, дубль сперва меняет проект.
        if let Some(claim) = claim
            && self.reached(host) == reached
        {
            self.settles_voices(&claim, &voices);
        }
    }

    /// Проект записан в этот файл. Отметки его записей назовут теперь это место: по нему следующий запуск и поймёт, что дубль сохранён.
    pub(super) fn voices_are_saved_in(&self, claim: &Claim) {
        let Some(file) = claim.own_file() else {
            return;
        };
        let voices = {
            let place = whole(&self.0.place);
            if place.turn != claim.turn() {
                return;
            }
            place.all_voices()
        };
        for own in voices.iter().filter(|own| is_unplaced(own)) {
            belongs_to(own, file);
        }
    }

    /// Ходит на диск: сам файл проекта сверяют здесь же, вплотную к отметкам.
    pub(super) fn settles_voices(&self, claim: &Claim, voices: &BTreeSet<PathBuf>) {
        let mut folders = BTreeMap::<_, Vec<_>>::new();
        for own in voices.iter().filter(|own| is_unplaced(own)) {
            folders.entry(own.parent()).or_default().push(own);
        }
        // Сколько проживёт файл, решает его папка: проект читают один раз на каждую.
        for voices in folders.into_values() {
            if claim.outlasts(voices[0], &self.safe_places()) {
                voices.into_iter().for_each(|own| is_settled(own));
            }
        }
    }
}

impl Place {
    /// И те, что встали при этом окне, и те, что лежат в файле: возвращённую ввозят, как любой другой.
    pub(super) fn all_voices(&self) -> BTreeSet<PathBuf> {
        let in_file = self.in_file.as_ref();
        let in_file = in_file.map(|own| recordings_in(&own.document, &own.variants));
        let in_file = in_file.into_iter().flatten();
        in_file.chain(self.voices.iter().cloned()).collect()
    }
}

/// Записи голоса во всех ветках проекта. Судят по имени: лишнее имя не мешает, отметки рядом с ним просто нет.
fn recordings_in(document: &Project, variants: &Variants) -> Vec<PathBuf> {
    let branches = variants.list.iter().map(|own| &own.document);
    let sources = std::iter::once(document)
        .chain(branches)
        .flat_map(Project::media_sources);
    let files = sources.filter_map(|own| own.asset_path().map(PathBuf::from));
    files.filter(|own| is_recording_name(own)).collect()
}

/// Стоит ли запись в файле этого проекта, каким он лежит на диске сейчас. Не прочли его за `patience` — «нет»: тогда о записи спросят.
pub fn is_in_project_file(project: &Path, recording: &Path, patience: Duration) -> bool {
    let (project, recording) = (project.to_owned(), recording.to_owned());
    let looks = move || {
        let Ok(loaded) = load_document(&project) else {
            return false;
        };
        let known = recordings_in(&loaded.document, &loaded.variants);
        known.iter().any(|own| is_same_file(own, &recording))
    };
    within(&|| patience, looks).unwrap_or(false)
}
