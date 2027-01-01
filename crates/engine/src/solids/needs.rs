//! Кому нужны файлы рядом с проектом. Ошибка здесь стоит дорого: удалённое считают заново, а на другом компьютере такого же уже не выйдет. Поэтому во всём сомнительном файл нужен.
use super::{
    head::Key,
    kept::KeptTape,
    shelf::{KeptShelf, files_in},
    shelved::MontagePhysics,
};
use crate::model::{
    knowledge::Knowledge,
    project::{Place, Project, SequenceId},
};
use std::{
    collections::{BTreeSet, HashSet},
    io,
    path::PathBuf,
    sync::Arc,
};

/// Падение, на которое ссылается документ.
struct Fall {
    key: Key,
    /// Кто в нём участвует, по возрастанию.
    clips: Vec<u64>,
}

/// Файлы монтажа, физику которого просят убрать.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sorted {
    /// Нужны только ему или не нужны уже никому.
    pub free: Vec<PathBuf>,
    /// Нужны и другому монтажу. Какому, говорит номер документа среди остальных: у своего документа это другой вид или формат.
    pub shared: Vec<(PathBuf, Option<usize>)>,
}

/// Лежащие рядом файлы, какими их видит уборка.
struct Beside {
    tapes: Vec<Arc<KeptTape>>,
    /// Падения, у которых есть свой собственный файл.
    exact: HashSet<Key>,
}

impl Beside {
    /// Чего не открыть, того не судят: такой файл остаётся лежать.
    fn of(shelf: &KeptShelf) -> io::Result<Self> {
        let folder = shelf.beside_project.as_deref();
        let files = folder.map_or_else(|| Ok(Vec::new()), files_in)?;
        let tapes: Vec<_> = files
            .iter()
            .filter(|path| !shelf.health.is_spoiled(path))
            .filter_map(|path| shelf.open(path).ok())
            .collect();
        let exact = tapes.iter().filter_map(|own| own.document().copied());
        Ok(Self {
            exact: exact.collect(),
            tapes,
        })
    }

    /// Нужен ли файл этому падению. Свой нужен всегда. Чужой с теми же предметами — пока у падения нет своего: правка цвета меняет отпечаток, а играет оно из прежнего файла.
    fn is_needed(&self, tape: &KeptTape, fall: &Fall) -> bool {
        fall.owns(tape) || !self.exact.contains(&fall.key) && tape.is_about_any(&fall.clips)
    }
}

impl Fall {
    /// Посчитан ли файл для него самого.
    fn owns(&self, tape: &KeptTape) -> bool {
        tape.document() == Some(&self.key)
    }
}

/// Все места, откуда на проект смотрят: главный монтаж в каждом формате и каждая графика в каждом виде.
fn places(project: &Project) -> impl Iterator<Item = Place> + '_ {
    let formats = project.formats().iter().map(|format| Some(format.id()));
    let root = std::iter::once(None).chain(formats);
    let root = root.map(|format| Place {
        format,
        ..Place::MAIN
    });
    let inside = project.compounds().iter().flat_map(|compound| {
        let sequence = SequenceId::Compound(compound.id());
        // Первый вид назвать можно и без номера.
        let looks = compound.looks().iter().skip(1).map(|look| Some(look.id()));
        std::iter::once(None).chain(looks).map(move |look| Place {
            look,
            ..Place::of(sequence)
        })
    });
    root.chain(inside)
}

/// Падения документа, в которых есть хоть один из этих предметов.
fn falls_of(project: &Project, about: &BTreeSet<u64>) -> Vec<Fall> {
    let mut clips = project.clips_everywhere();
    if !clips.any(|clip| about.contains(&clip.id().value())) {
        return Vec::new();
    }
    let knowledge = Knowledge::default();
    let falls = places(project).filter_map(|place| {
        let seen = project.seen_from(place, &knowledge).ok()?;
        let physics = MontagePhysics::of_document(&seen)?;
        Some(Fall {
            key: physics.document_print().0,
            clips: physics.clips(),
        })
    });
    falls.collect()
}

impl KeptShelf {
    /// Файлы рядом с проектом, которых не ждёт ни один из этих документов. `None` — велели остановиться. Документы берут по одному и только пока есть о чём спрашивать: их бывают сотни.
    pub fn unneeded<Document: AsRef<Project>>(
        &self,
        documents: impl IntoIterator<Item = Document>,
        should_stop: &dyn Fn() -> bool,
    ) -> io::Result<Option<Vec<PathBuf>>> {
        let beside = Beside::of(self)?;
        let mut left: Vec<_> = beside.tapes.iter().collect();
        for document in documents {
            if left.is_empty() {
                break;
            }
            if should_stop() {
                return Ok(None);
            }
            let about = left.iter().flat_map(|own| own.clips()).copied().collect();
            let falls = falls_of(document.as_ref(), &about);
            left.retain(|tape| !falls.iter().any(|fall| beside.is_needed(tape, fall)));
        }
        let left = left.into_iter().map(|own| own.path().to_owned());
        Ok(Some(left.collect()))
    }

    /// Разбирает файлы монтажа `montage`: он открыт в документе `own`, а `others` — остальные документы, которым они могут быть нужны. Монтаж называют по одному документу
    /// ([`MontagePhysics::of_document`]).
    pub fn sorted_for<'a>(
        &self,
        (montage, own): (&MontagePhysics, &'a Project),
        others: impl IntoIterator<Item = &'a Project>,
    ) -> io::Result<Sorted> {
        let beside = Beside::of(self)?;
        let here = Fall {
            key: montage.document_print().0,
            clips: montage.clips(),
        };
        let about = here.clips.iter().copied().collect();
        // В своём документе остальные места — тоже чужие.
        let mut rest: Vec<(Option<usize>, Fall)> = falls_of(own, &about)
            .into_iter()
            .filter(|fall| fall.key != here.key)
            .map(|fall| (None, fall))
            .collect();
        for (number, other) in others.into_iter().enumerate() {
            let falls = falls_of(other, &about).into_iter();
            rest.extend(falls.map(|fall| (Some(number), fall)));
        }
        let mut sorted = Sorted::default();
        for tape in &beside.tapes {
            if !tape.is_about_any(&here.clips) {
                continue;
            }
            let path = tape.path().to_owned();
            let needs = |(_, fall): &&(Option<usize>, Fall)| beside.is_needed(tape, fall);
            let is_ours = here.owns(tape)
                // Посчитано для соседа — его и есть, хотя бы у нас своего файла и не было.
                || beside.is_needed(tape, &here) && !rest.iter().any(|(_, fall)| fall.owns(tape));
            match rest.iter().find(needs) {
                None => sorted.free.push(path),
                Some((whose, _)) if is_ours => sorted.shared.push((path, *whose)),
                // До файла соседа этому монтажу дела нет.
                Some(_) => {}
            }
        }
        Ok(sorted)
    }

    /// Испорченные файлы, имя которых обещает физику этого монтажа. Нужны они не были никому.
    pub fn spoiled_for(&self, montage: &MontagePhysics) -> Vec<PathBuf> {
        let mine = |path: &PathBuf| {
            Self::is_named_for(path, montage.key())
                && (self.health.is_spoiled(path) || self.open(path).is_err())
        };
        self.files().into_iter().filter(mine).collect()
    }
}
