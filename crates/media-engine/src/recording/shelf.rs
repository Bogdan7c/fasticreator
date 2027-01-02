//! Папки записей: имена дублей, место готового и место спасённого.
//!
//! Пока человек говорит, файл носит рабочее имя: «Voice 3 (unfinished).wav» рядом с будущим «Voice 3.wav». По нему незаконченную запись узнаёт и человек, и следующий запуск. А когда имя уже
//! постоянное, но в проекте дубля ещё нет, его узнают по отметке рядом: [`unplaced`].
use super::{
    draft::{Disk, Draft, confirm_name},
    unplaced,
    wav::{HEADER_BYTES, is_marked},
};
use crate::error::{EngineError, Result};
use free_place::FileIdentity;
use std::{
    fs::File,
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

const NAME: &str = "Voice";
const EXTENSION: &str = "wav";
const UNFINISHED: &str = "(unfinished)";
/// Столько соседних имён пробуют, прежде чем признать, что с папкой что-то не так. Не настройка: человеку такого не выбирать.
const NAMES_TRIED: u32 = 1000;

/// Столько раз переписывают звук в одну папку, если копия не сходится с оригиналом. Не настройка: соврать могло и само чтение, и тогда второй раз сойдётся, а диск, который врёт дважды, не
/// исправится и на третий.
const COPIES_TRIED: u32 = 2;

/// Чем называют молчание диска.
pub(super) const SILENT: &str = "the disk does not answer";

/// Куда писать.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakeFolders {
    /// Папка записей проекта.
    pub usual: PathBuf,
    /// Куда складывать, когда в неё не выходит: диск отказал, папку убрали или файл подменили. `None` — больше некуда.
    pub rescued: Option<PathBuf>,
    /// Файл проекта, для которого записывают: его называет отметка готовой записи. `None` — файла у проекта ещё нет.
    pub project: Option<PathBuf>,
}

/// Файл на своём месте.
#[derive(Debug)]
pub(super) struct Placed {
    pub path: PathBuf,
    pub identity: Option<FileIdentity>,
    pub is_rescued: bool,
    /// Сколько отсчётов в нём на самом деле.
    pub samples: u64,
}

/// Чем кончились поиски места для файла.
pub(super) struct Settled {
    pub placed: Result<Placed>,
    /// Файлы с тем же звуком, которые так и лежат под рабочими именами. Чей звук целиком оказался в постоянных, те не нужны: следующий запуск предлагал бы вернуть уже возвращённое.
    /// Видно это, когда улягутся все файлы записи.
    pub spare: Vec<Draft>,
}

impl Settled {
    const fn at(placed: Placed, spare: Vec<Draft>) -> Self {
        Self {
            placed: Ok(placed),
            spare,
        }
    }

    const fn nowhere(why: EngineError, spare: Vec<Draft>) -> Self {
        Self {
            placed: Err(why),
            spare,
        }
    }
}

/// Куда удалось переписать звук.
#[derive(Default)]
struct Copies {
    /// Прочитанное в них сошлось с оригиналом, хотя целиком он поместиться мог и не во всякую.
    good: Vec<Draft>,
    /// Не сошлось. Что-то в них могло и уцелеть, поэтому они остаются под рабочими именами, пока весь звук не окажется в другом месте.
    broken: Vec<Draft>,
    /// Почему отказала первая папка.
    why: Option<EngineError>,
}

pub(super) struct Shelf {
    folders: TakeFolders,
    disk: Arc<dyn Disk>,
    begun: Begun,
    /// Папки, чей диск замолчал. Эта запись к ним больше не обращается: каждая просьба стоила бы ещё одного срока.
    silent: Mutex<Vec<PathBuf>>,
}

/// Все рабочие файлы этой записи. Копия — та же самая память: о них спрашивают и тогда, когда поток записи упал.
#[derive(Clone)]
pub(super) struct Begun {
    files: Arc<Mutex<Vec<BegunFile>>>,
    disk: Arc<dyn Disk>,
}

#[derive(Clone, Debug)]
struct BegunFile {
    path: PathBuf,
    /// Сам файл: под тем же именем потом может лежать уже другой.
    identity: Option<FileIdentity>,
    /// Его диск замолчал, и посмотреть на файл нельзя. Сказанное, которое в нём есть, нигде больше не записано.
    is_out_of_reach: bool,
}

impl Begun {
    fn files(&self) -> MutexGuard<'_, Vec<BegunFile>> {
        // Под замком только список: упавший сосед его не портит.
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn note(&self, draft: &Draft) {
        self.files().push(BegunFile {
            path: draft.path().to_owned(),
            identity: draft.identity(),
            is_out_of_reach: false,
        });
    }

    fn is_out_of_reach(&self, path: &Path) {
        let mut begun = self.files();
        let own = begun.iter_mut().filter(|own| own.path == path);
        own.for_each(|own| own.is_out_of_reach = true);
    }

    /// Что из них так и лежит под рабочим именем со звуком внутри. Ходит на диск.
    pub(super) fn left(&self) -> Vec<PathBuf> {
        // Диска ждут без замка.
        let begun = self.files().clone();
        let left = begun.into_iter().filter(|own| self.holds_sound(own));
        left.map(|own| own.path).collect()
    }

    /// Диск не ответил — звук там, скорее всего, есть: назвать лишнее не страшно, а промолчать нельзя.
    fn holds_sound(&self, own: &BegunFile) -> bool {
        if own.is_out_of_reach {
            return true;
        }
        let Some(identity) = own.identity else {
            return false;
        };
        let found = self.disk.identity_at(&own.path);
        found.map_or(true, |found| {
            found == Some(identity) && self.disk.has_sound(&own.path).unwrap_or(true)
        })
    }
}

/// Есть ли под этим именем наш звук. Сам файл может быть прежним, а лежать в нём — уже чужое.
pub(super) fn has_sound(path: &Path) -> io::Result<bool> {
    let mut start = Vec::new();
    let most = u64::from(HEADER_BYTES) + 1;
    let read = File::open(path)?.take(most).read_to_end(&mut start)?;
    Ok(read as u64 == most && is_marked(&start))
}

impl Shelf {
    pub(super) fn new(folders: TakeFolders, disk: Arc<dyn Disk>) -> Self {
        Self {
            folders,
            begun: Begun {
                files: Arc::default(),
                disk: Arc::clone(&disk),
            },
            disk,
            silent: Mutex::default(),
        }
    }

    pub(super) fn begun(&self) -> Begun {
        self.begun.clone()
    }

    /// Все папки по порядку: сперва своя, потом запасная.
    pub(super) fn folders(&self) -> Vec<PathBuf> {
        let usual = std::iter::once(self.folders.usual.clone());
        usual.chain(self.folders.rescued.clone()).collect()
    }

    /// Диск этого файла замолчал. Файл остаётся под рабочим именем: вернуть его предложат, когда диск ответит.
    pub(super) fn loses_reach_of(&self, draft: &Draft) {
        // У кого нет имени, того не найдёт и следующий запуск.
        if draft.written() > 0 && draft.is_named() {
            self.begun.is_out_of_reach(draft.path());
        }
        self.falls_silent(draft.folder());
    }

    fn falls_silent(&self, folder: &Path) {
        let mut silent = self.silent.lock().unwrap_or_else(PoisonError::into_inner);
        if !silent.iter().any(|own| own == folder) {
            silent.push(folder.to_owned());
        }
    }

    /// Какой-то диск не отказал, а промолчал.
    pub(super) fn has_silent(&self) -> bool {
        let silent = self.silent.lock().unwrap_or_else(PoisonError::into_inner);
        !silent.is_empty()
    }

    /// Молчавшие папки снова можно спрашивать. Ответ — чем их молчание назвать, `None` — таких нет.
    pub(super) fn hears_the_silent_out(&self) -> Option<EngineError> {
        let mut silent = self.silent.lock().unwrap_or_else(PoisonError::into_inner);
        let path = silent.drain(..).next()?;
        Some(EngineError::Output {
            path,
            reason: SILENT.to_owned(),
        })
    }

    /// Рабочий файл в этой папке. Папку заводят. Занял имя кто-то другой в этот самый миг — берут следующее.
    pub(super) fn begin_in(&self, folder: &Path) -> Result<Draft> {
        let silent = self.silent.lock().unwrap_or_else(PoisonError::into_inner);
        let is_silent = silent.iter().any(|own| own == folder);
        drop(silent);
        let refused = |error: io::Error| {
            if error.kind() == io::ErrorKind::TimedOut {
                self.falls_silent(folder);
            }
            EngineError::Output {
                path: folder.to_owned(),
                reason: error.to_string(),
            }
        };
        if is_silent {
            return Err(refused(io::Error::new(io::ErrorKind::TimedOut, SILENT)));
        }
        let latest = self.disk.latest_number(folder).map_err(refused)?;
        let first = latest.saturating_add(1);
        for number in first..first.saturating_add(NAMES_TRIED) {
            match Draft::create(&self.disk, folder.join(working_name(number))) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(refused(error)),
                Ok(draft) => {
                    self.begun.note(&draft);
                    return Ok(draft);
                }
            }
        }
        Err(refused(io::ErrorKind::AlreadyExists.into()))
    }

    /// Даёт готовому файлу постоянное имя. Под рабочим именем уже не он, папки нет или имя сменить не вышло — всё сказанное переписывают в папку спасённого. Не вышло и там —
    /// файл остаётся под рабочим именем, если он всё ещё под ним, а нет — остаётся то, что успели переписать.
    pub(super) fn settle(&self, mut draft: Draft) -> Settled {
        let own = draft.path().to_owned();
        if draft.is_whole()
            && draft.is_at(&own)
            && let Ok(path) = self.names(&draft)
            // Имя сменилось, а взглянуть на него диск уже не дал: это всё ещё он, сверяли прямо перед сменой.
            && (draft.is_at(&path) || draft.is_silent())
        {
            return Settled::at(self.placed(path, &draft), Vec::new());
        }
        if draft.is_silent() {
            let why = draft.failure(SILENT);
            return Settled::nowhere(why, vec![draft]);
        }
        let Copies {
            mut good,
            broken,
            why,
        } = self.copies_of(&mut draft);
        let fullest = good.iter().enumerate();
        let fullest = fullest.max_by_key(|(_, copy)| copy.confirmed());
        let best = fullest.map(|(at, _)| at).map(|at| good.swap_remove(at));
        let mut spare = good;
        spare.extend(broken);
        let copied = best.as_ref().map_or(0, Draft::confirmed);
        if copied < draft.confirmed() && draft.is_whole() && draft.is_at(&own) {
            spare.extend(best);
            return Settled::at(self.placed(own, &draft), spare);
        }
        let nowhere = why.unwrap_or_else(|| draft.failure("the copy is broken"));
        let Some(mut copy) = best else {
            spare.push(draft);
            return Settled::nowhere(nowhere, spare);
        };
        if copied == 0 || !copy.is_whole() {
            spare.extend([copy, draft]);
            return Settled::nowhere(nowhere, spare);
        }
        let working = copy.path().to_owned();
        let path = self.names(&copy).unwrap_or(working);
        // Исходник уйдёт, только если в копии есть всё, что в нём подтверждено: прочитанное уже сверили.
        if copied == draft.confirmed() && copy.is_at(&path) {
            spare.push(draft);
        }
        Settled::at(self.placed(path, &copy), spare)
    }

    fn names(&self, draft: &Draft) -> io::Result<PathBuf> {
        draft.takes_name(self.folders.project.as_deref())
    }

    /// Переписывает весь звук туда, где для него есть место. Копия — начало того же звука, и бывает их две: первая папка отказала на полпути. Не сошлась с оригиналом — дублем ей не быть: её
    /// пробуют переписать ещё раз и в другой папке.
    fn copies_of(&self, draft: &mut Draft) -> Copies {
        let mut copies = Copies::default();
        // Спасённое кладут отдельно, чтобы его не искали среди обычного. Своя папка — последняя надежда.
        for folder in self.folders().into_iter().rev() {
            for _ in 0..COPIES_TRIED {
                let (mut copy, copied) = match self.begin_in(&folder) {
                    Ok(mut copy) => {
                        let copied = draft.copy_into(&mut copy);
                        (copy, copied)
                    }
                    Err(error) => {
                        copies.why.get_or_insert(error);
                        break;
                    }
                };
                let is_same = copy.repeats(draft);
                if is_same {
                    copies.good.push(copy);
                } else {
                    eprintln!("Копия записи не сошлась с ней: {}", copy.path().display());
                    copies.broken.push(copy);
                }
                match copied {
                    Ok(()) if is_same => return copies,
                    Ok(()) => {}
                    Err(error) => {
                        copies.why.get_or_insert(error);
                        break;
                    }
                }
            }
        }
        copies
    }

    fn placed(&self, path: PathBuf, draft: &Draft) -> Placed {
        let rescued = self.folders.rescued.as_deref();
        Placed {
            is_rescued: rescued.is_some() && path.parent() == rescued,
            path,
            identity: draft.identity(),
            samples: draft.confirmed(),
        }
    }
}

/// Чем кончилась смена имени.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Moved {
    To(PathBuf),
    /// Под прежним именем лежит уже другой файл. Он там и остался.
    AnotherIsThere,
}

/// Тот ли файл лежит под этим именем.
pub(super) type IsOwn<'a> = &'a dyn Fn(&Path) -> io::Result<bool>;

/// Меняет рабочее имя на постоянное. Занятого не трогает: номер берут следующий.
///
/// Отметку «ещё не в проекте» кладут раньше: между двумя именами нет мига, когда запись никто не предложил бы. Не легла отметка — не меняют и имени: рабочее говорит то же самое.
pub(super) fn give_name(
    working: &Path,
    project: Option<&Path>,
    is_own: IsOwn<'_>,
) -> io::Result<Moved> {
    for number in numbers_for(working) {
        let place = working.with_file_name(format!("{NAME} {number}.{EXTENSION}"));
        // Под этим именем уже чужая запись, и отметка рядом с ней говорила бы о ней.
        if place.try_exists()? {
            continue;
        }
        match unplaced::put(&place, project) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            put => put?,
        }
        let moved = move_to(working, &place, is_own);
        // Осталась запись здесь, хотя и с ошибкой, — остаётся и отметка. Имя успел занять другой — его запись ни при чём.
        let is_ours_there = match &moved {
            Ok(Some(Moved::To(_))) => true,
            Ok(_) => false,
            Err(_) => !matches!(place.try_exists(), Ok(false)),
        };
        if !is_ours_there {
            unplaced::is_settled(&place);
        }
        if let Some(moved) = moved? {
            if matches!(moved, Moved::To(_)) {
                // Под рабочим именем запись могла стоять в проекте, и отметка была и там.
                unplaced::is_settled(working);
            }
            return Ok(moved);
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// То же в обратную сторону: под рабочим именем запись снова найдут, и отметка ей больше не нужна.
pub(super) fn take_name_away(named: &Path, is_own: IsOwn<'_>) -> io::Result<Moved> {
    for number in numbers_for(named) {
        let place = named.with_file_name(working_name(number));
        if let Some(moved) = move_to(named, &place, is_own)? {
            if matches!(moved, Moved::To(_)) {
                unplaced::is_settled(named);
            }
            return Ok(moved);
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn numbers_for(own: &Path) -> std::ops::Range<u32> {
    let first = number_of(own).unwrap_or(1);
    first..first.saturating_add(NAMES_TRIED)
}

/// Похоже ли имя на то, какое даём готовым записям мы.
pub fn is_named_by_us(path: &Path) -> bool {
    path.extension().is_some_and(|end| end == EXTENSION) && number_of(path).is_some()
}

/// Система переименовывает то, что лежит под именем, а лечь туда другой файл может и между вопросом и переездом. Поэтому сверяют и после: чужой едет обратно. И тот, о ком узнать не вышло, — тоже: неизвестный своим не считается.
///
/// `None` — имя занято, и никто не переезжал.
fn move_to(own: &Path, place: &Path, is_own: IsOwn<'_>) -> io::Result<Option<Moved>> {
    if !is_own(own)? {
        return Ok(Some(Moved::AnotherIsThere));
    }
    let settled = match free_place::settle(own, place) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(None),
        settled => settled?,
    };
    if let Some(error) = settled.draft_stays {
        eprintln!("Прежнее имя записи осталось: {error}");
    }
    let seen = is_own(place);
    if !matches!(seen, Ok(true)) {
        let back = free_place::settle(place, own)?;
        if let Some(error) = back.draft_stays {
            eprintln!("Файл остался и под именем {}: {error}", place.display());
        }
        confirm_name(own);
        return seen.map(|_| Some(Moved::AnotherIsThere));
    }
    confirm_name(place);
    Ok(Some(Moved::To(place.to_owned())))
}

fn working_name(number: u32) -> String {
    format!("{NAME} {number} {UNFINISHED}.{EXTENSION}")
}

/// Рабочее ли это имя. Под ним запись либо ещё пишут, либо её никто не дописал.
pub fn is_working(path: &Path) -> bool {
    let is_sound = path.extension().is_some_and(|end| end == EXTENSION);
    let stem = path.file_stem().and_then(|stem| stem.to_str());
    is_sound && number_of(path).is_some() && stem.is_some_and(|stem| stem.ends_with(UNFINISHED))
}

fn number_of(path: &Path) -> Option<u32> {
    let stem = path.file_stem()?.to_str()?.strip_prefix(NAME)?;
    let stem = stem.strip_suffix(UNFINISHED).unwrap_or(stem);
    stem.trim().parse().ok()
}

/// «Voice 1», «Voice 2» и так далее. Номера удалённых записей не повторяются, пока жива хотя бы одна более новая.
pub(super) fn latest_number(folder: &Path) -> io::Result<u32> {
    std::fs::create_dir_all(folder)?;
    let mut latest = 0;
    for entry in std::fs::read_dir(folder)? {
        latest = latest.max(number_of(Path::new(&entry?.file_name())).unwrap_or(0));
    }
    Ok(latest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recording::tests::{scratch, shelf, sound_in, spoken};

    /// Имя сменили, а чей под ним файл, диск не сказал. Своим его не считают: он едет обратно, и человеку называют причину.
    #[test]
    fn a_file_nobody_could_check_keeps_its_former_name() {
        use std::{cell::Cell, fs};
        let home = scratch("shelf-unknown");
        let working = home.join("Voice 1 (unfinished).wav");
        fs::write(&working, b"sound").unwrap();
        let looks = Cell::new(0);
        let is_own = |_: &Path| {
            looks.set(looks.get() + 1);
            match looks.get() {
                1 => Ok(true),
                _ => Err(io::ErrorKind::TimedOut.into()),
            }
        };
        let error = give_name(&working, None, &is_own).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(working.exists() && !home.join("Voice 1.wav").exists());
        fs::remove_dir_all(home).unwrap();
    }

    /// Соседнее окно ищет брошенные записи и на миг запирает каждый файл, какой увидит. Имя, которое оно застало в этот миг, не берут: под чужим замком запись сочли бы брошенной.
    #[cfg(unix)]
    #[test]
    fn a_neighbour_looking_around_never_takes_the_lock_away() {
        use crate::recording::{draft::lock, unfinished_in};
        use std::{
            fs::File,
            sync::atomic::{AtomicBool, Ordering},
        };
        let home = scratch("shelf-locks");
        let shelf = shelf(&home);
        let usual = shelf.folders.usual.clone();
        let is_held = |path: &Path| File::open(path).unwrap().try_lock().is_err();
        let first = shelf.begin_in(&usual).unwrap();
        let second = File::open(first.path()).unwrap();
        assert!(is_held(first.path()) && !lock(&second), "замок один");
        let is_over = AtomicBool::new(false);
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    while !is_over.load(Ordering::Relaxed) {
                        let _ = unfinished_in(&usual);
                    }
                });
            }
            for _ in 0..300 {
                let draft = shelf.begin_in(&usual).unwrap();
                let is_own = is_held(draft.path());
                draft.remove();
                is_over.store(!is_own, Ordering::Relaxed);
                assert!(is_own, "{} пишут без замка", draft.path().display());
            }
            is_over.store(true, Ordering::Relaxed);
        });
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn takes_are_numbered_and_never_cover_each_other() {
        let folder = scratch("shelf-names");
        let shelf = shelf(&folder);
        let usual = shelf.folders.usual.clone();
        let first = spoken(&shelf, &[0.1; 4]);
        assert_eq!(first.path(), usual.join("Voice 1 (unfinished).wav"));
        assert!(is_working(first.path()));
        // Второе окно пишет в ту же папку в то же время.
        let second = spoken(&shelf, &[0.2; 4]);
        assert_eq!(second.path(), usual.join("Voice 2 (unfinished).wav"));
        // Имя, на которое рассчитывал первый, занял кто-то ещё.
        std::fs::write(usual.join("Voice 1.wav"), b"someone").unwrap();
        let first = shelf.settle(first).placed.unwrap();
        assert_eq!(first.path, usual.join("Voice 2.wav"));
        assert!(!first.is_rescued && !is_working(&first.path));
        assert_eq!(
            shelf.settle(second).placed.unwrap().path,
            usual.join("Voice 3.wav")
        );
        assert_eq!(
            std::fs::read(usual.join("Voice 1.wav")).unwrap(),
            b"someone"
        );
        for name in ["Voice 7.wav", "Voice of a friend.wav"] {
            std::fs::write(usual.join(name), b"").unwrap();
        }
        let next = shelf.begin_in(&usual).unwrap();
        assert_eq!(next.path(), usual.join("Voice 8 (unfinished).wav"));
        assert!(shelf.begin_in(Path::new("/proc/nowhere")).is_err());
    }

    /// Файл подменили, убрали или увезли вместе с папкой, пока он ещё дописывался. Сказанное лежит в открытом файле, оттуда его и берут, а чужого не трогают.
    #[test]
    fn a_take_whose_name_is_lost_is_rescued_from_the_open_file() {
        type Harm = fn(&Path);
        let harms: [(&str, Harm); 3] = [
            ("подменили", |path| {
                std::fs::remove_file(path).unwrap();
                std::fs::write(path, b"someone").unwrap();
            }),
            ("убрали", |path| std::fs::remove_file(path).unwrap()),
            ("папки нет", |path| {
                std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
            }),
        ];
        for (what, harm) in harms {
            let folder = scratch("shelf-rescue");
            let shelf = shelf(&folder);
            let draft = spoken(&shelf, &[0.25; 9]);
            let working = draft.path().to_owned();
            harm(&working);
            let placed = shelf.settle(draft).placed.unwrap();
            assert!(placed.is_rescued, "{what}");
            assert_eq!(
                placed.path,
                folder.join("rescued").join("Voice 1.wav"),
                "{what}"
            );
            assert_eq!(
                sound_in(&placed.path),
                [0.25f32.to_le_bytes(); 9].concat(),
                "{what}"
            );
            if working.exists() {
                assert_eq!(std::fs::read(&working).unwrap(), b"someone");
            }
            std::fs::remove_dir_all(folder).unwrap();
        }
    }
}
