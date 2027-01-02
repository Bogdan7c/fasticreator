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
    ffi::OsString,
    io,
    path::{Path, PathBuf},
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
    /// Нужны и другому монтажу.
    pub shared: Vec<Shared>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Shared {
    pub file: PathBuf,
    /// Кому ещё.
    pub by: Vec<Needing>,
}

/// Монтаж, которому нужен файл.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Needing {
    /// Номер документа среди остальных. `None` — это другое место того же самого документа.
    pub document: Option<usize>,
    pub place: Place,
}

impl Sorted {
    fn put(&mut self, file: PathBuf, by: Vec<Needing>) {
        if by.is_empty() {
            self.free.push(file);
        } else {
            self.shared.push(Shared { file, by });
        }
    }
}

/// Лежащие рядом файлы, какими их видит уборка.
struct Beside {
    tapes: Vec<Arc<KeptTape>>,
    /// Падения, у которых есть свой собственный файл, посчитанный нынешним решателем.
    exact: HashSet<Key>,
    /// Эти падения сохранили заново, когда силуэты или звук стали другими. Нет больше нового — прежний снова нужен: лучше него ничего нет.
    replaced: HashSet<PathBuf>,
}

impl Beside {
    /// Чего не открыть, того не судят: такой файл остаётся лежать. `replaced` — имена тех, вместо которых уже записали новые.
    fn of(shelf: &KeptShelf, replaced: &HashSet<OsString>) -> io::Result<Self> {
        let folder = shelf.beside_project.as_deref();
        let files = folder.map_or_else(|| Ok(Vec::new()), files_in)?;
        let tapes: Vec<_> = files
            .iter()
            .filter(|path| !shelf.health.is_spoiled(path))
            .filter_map(|path| shelf.open(path).ok())
            .collect();
        let replaced: HashSet<PathBuf> = {
            let paths = tapes.iter().map(|own| own.path());
            let gone =
                paths.filter(|path| path.file_name().is_some_and(|own| replaced.contains(own)));
            gone.map(Path::to_owned).collect()
        };
        let played = tapes.iter().filter(|own| own.is_solved_as_here());
        let played = played.filter(|own| !replaced.contains(own.path()));
        let exact = played.map(|own| *own.document());
        Ok(Self {
            exact: exact.collect(),
            tapes,
            replaced,
        })
    }

    /// Нужен ли файл этому падению. Свой нужен всегда. Чужой с теми же предметами или от прежнего решателя — пока у падения нет своего: правка цвета меняет отпечаток, а играет оно из прежнего
    /// файла.
    fn is_needed(&self, tape: &KeptTape, fall: &Fall) -> bool {
        let is_replaced = self.replaced.contains(tape.path());
        let is_own = fall.owns(tape) && tape.is_solved_as_here() && !is_replaced;
        is_own || !self.exact.contains(&fall.key) && tape.is_about_any(&fall.clips)
    }
}

impl Fall {
    /// Посчитан ли файл для него самого.
    fn owns(&self, tape: &KeptTape) -> bool {
        tape.document() == &self.key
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

/// Падения документа, в которых есть хоть один из этих предметов, и места, откуда их видно.
fn falls_of(project: &Project, about: &BTreeSet<u64>) -> Vec<(Place, Fall)> {
    let mut clips = project.clips_everywhere();
    if !clips.any(|clip| about.contains(&clip.id().value())) {
        return Vec::new();
    }
    let knowledge = Knowledge::default();
    let falls = places(project).filter_map(|place| {
        let seen = project.seen_from(place, &knowledge).ok()?;
        let physics = MontagePhysics::of_document(&seen)?;
        let fall = Fall {
            key: physics.document_print().0,
            clips: physics.clips(),
        };
        Some((place, fall))
    });
    falls.collect()
}

impl KeptShelf {
    /// Остальные файлы с этим же падением на бумаге: силуэты или звук у них другие. Записали их здесь раньше или на другом компьютере, где предметы выглядят иначе, по самим файлам не отличить.
    pub fn same_on_paper(&self, file: &Path) -> io::Result<Vec<PathBuf>> {
        let beside = Beside::of(self, &HashSet::new())?;
        let mut tapes = beside.tapes.iter();
        let own = tapes.find(|own| own.path() == file);
        let Some(fall) = own.map(|own| own.document()) else {
            return Ok(Vec::new());
        };
        let others = beside
            .tapes
            .iter()
            .filter(|own| own.path() != file && own.document() == fall && own.is_solved_as_here());
        Ok(others.map(|own| own.path().to_owned()).collect())
    }

    /// Файлы рядом с проектом, которых не ждёт ни один из этих документов. `replaced` — имена тех, вместо которых здесь же записали новые. `None` — велели остановиться. Документы берут по одному и только пока есть о чём спрашивать: их бывают сотни.
    pub fn unneeded<Document: AsRef<Project>>(
        &self,
        documents: impl IntoIterator<Item = Document>,
        replaced: &HashSet<OsString>,
        should_stop: &dyn Fn() -> bool,
    ) -> io::Result<Option<Vec<PathBuf>>> {
        let beside = Beside::of(self, replaced)?;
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
            left.retain(|tape| !falls.iter().any(|(_, fall)| beside.is_needed(tape, fall)));
        }
        let left = left.into_iter().map(|own| own.path().to_owned());
        Ok(Some(left.collect()))
    }

    /// Разбирает файлы монтажа `montage`: он открыт в документе `own`, а `others` — остальные документы, которым они могут быть нужны. Монтаж называют по одному документу
    /// ([`MontagePhysics::of_document`]). `spoiled` — испорченные файлы, имя которых обещает его же физику ([`spoiled_for`](Self::spoiled_for)): описанию внутри верить нельзя, и нужны они тем,
    /// у кого падают те же предметы, а своего целого файла нет.
    pub fn sorted_for<'a>(
        &self,
        (montage, own): (&MontagePhysics, &'a Project),
        others: impl IntoIterator<Item = &'a Project>,
        spoiled: Vec<PathBuf>,
    ) -> io::Result<Sorted> {
        let beside = Beside::of(self, &HashSet::new())?;
        let here = Fall {
            key: montage.document_print().0,
            clips: montage.clips(),
        };
        let about = here.clips.iter().copied().collect();
        // В своём документе остальные места — тоже чужие.
        let needing = |document: Option<usize>| {
            move |(place, fall): (Place, Fall)| (Needing { document, place }, fall)
        };
        let mut rest: Vec<(Needing, Fall)> = falls_of(own, &about)
            .into_iter()
            .filter(|(_, fall)| fall.key != here.key)
            .map(needing(None))
            .collect();
        for (number, other) in others.into_iter().enumerate() {
            let falls = falls_of(other, &about).into_iter();
            rest.extend(falls.map(needing(Some(number))));
        }
        let named = |needs: &dyn Fn(&Fall) -> bool| {
            let by = rest.iter().filter(|(_, fall)| needs(fall));
            by.map(|(whose, _)| *whose).collect::<Vec<Needing>>()
        };
        let mut sorted = Sorted::default();
        for tape in &beside.tapes {
            if !tape.is_about_any(&here.clips) {
                continue;
            }
            let is_ours = here.owns(tape)
                // Посчитано для соседа — его и есть, хотя бы у нас своего файла и не было.
                || beside.is_needed(tape, &here) && !rest.iter().any(|(_, fall)| fall.owns(tape));
            let by = named(&|fall| beside.is_needed(tape, fall));
            // До файла соседа этому монтажу дела нет.
            if by.is_empty() || is_ours {
                sorted.put(tape.path().to_owned(), by);
            }
        }
        for file in spoiled {
            let plays_same = |fall: &Fall| fall.clips.iter().any(|own| about.contains(own));
            let by = named(&|fall| !beside.exact.contains(&fall.key) && plays_same(fall));
            sorted.put(file, by);
        }
        Ok(sorted)
    }

    /// Испорченные файлы, имя которых обещает физику этого монтажа. Монтаж здесь такой, каким его играют: вместе с ответами служб.
    pub fn spoiled_for(&self, montage: &MontagePhysics) -> io::Result<Vec<PathBuf>> {
        let mine =
            |path: &PathBuf| Self::is_named_for(path, montage.key()) && self.is_spoiled(path);
        Ok(self.files()?.into_iter().filter(mine).collect())
    }
}
