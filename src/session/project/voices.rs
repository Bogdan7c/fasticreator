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
use kernel::{Host, Whole};
use media_engine::recording::{
    belongs_to, is_recording_name, is_same_file, is_settled, is_unfinished_name, is_unplaced,
    takes_over,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Duration,
};

impl ProjectHome {
    /// Запись встала в открытый проект. Отменят её и сохранят уже это — решение человека, и спрашивать о ней не станут.
    pub fn has_voices(&self, files: impl IntoIterator<Item = PathBuf>) {
        let files: Vec<_> = files.into_iter().collect();
        whole(&self.0.place).voices.extend(files.iter().cloned());
        self.chore(move |_| files.iter().for_each(|own| takes_over(own)));
    }

    /// Проект открыли, и записи, которые в нём стоят, теперь у этой программы: прошлая могла упасть и оставить их отметки ничьими. Соседнее окно такую запись предложило бы и по слову человека убрало бы
    /// в корзину из-под открытого проекта. Открыли файл — отметка назовёт его, открыли копию — назовёт тот, в который её сохранят.
    pub(super) fn takes_voices_over(&self) {
        let (file, voices) = {
            let place = whole(&self.0.place);
            let own = place.own.as_ref().map(|own| own.file.real().to_owned());
            (own, place.voices.clone())
        };
        if voices.is_empty() {
            return;
        }
        self.chore(move |_| {
            for own in voices
                .iter()
                .filter(|own| is_unplaced(own) || is_unfinished_name(own))
            {
                match &file {
                    Some(file) => belongs_to(own, file),
                    None => takes_over(own),
                }
            }
        });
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
            let mut place = whole(&self.0.place);
            if place.turn != claim.turn() {
                return;
            }
            // Ввезённую потом могут и удалить: что она здесь стояла, помнят до конца.
            place.voices = place.all_voices();
            place.voices.clone()
        };
        for own in voices
            .iter()
            .filter(|own| is_unplaced(own) || is_unfinished_name(own))
        {
            belongs_to(own, file);
        }
    }

    /// Ходит на диск: сам файл проекта сверяют здесь же, вплотную к отметкам.
    pub(super) fn settles_voices(&self, claim: &Claim, voices: &BTreeSet<PathBuf>) {
        let mut folders = BTreeMap::<_, Vec<_>>::new();
        // Под рабочим именем запись предложили бы и без отметки: с ней хотя бы известно, в каком она проекте.
        let named = voices.iter().filter(|own| !is_unfinished_name(own));
        for own in named.filter(|own| is_unplaced(own)) {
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
        let in_file = in_file.map(voices_of).into_iter().flatten();
        in_file.chain(self.voices.iter().cloned()).collect()
    }
}

/// Записи прочитанного проекта.
pub(super) fn voices_of(whole: &Whole) -> BTreeSet<PathBuf> {
    let found = recordings_in(&whole.document, &whole.variants);
    found.into_iter().collect()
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
