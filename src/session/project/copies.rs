//! Копии работы, которой не нашлось места в своём файле. Это обычные проекты, и открыть их можно без нас, из проводника.
//!
//! Рядом с копией лежит записка `.имя.note`: где проект жил, что мы в копию записали и знает ли о ней человек. По записке копию и
//! узнают, откуда бы её ни открыли: своим файлом она не становится, а исчезает вместе с запиской, как только всё, что в ней есть, легло
//! в свой файл. Лежит под этим именем не то, о чём записка, — перед нами обычный проект, и убирать его никто не вправе.
//!
//! Где копии лежат, решает [`SafePlaces`](super::SafePlaces).
use super::{
    ProjectHome,
    home::Taken,
    queue::{NewestSafe, SnapshotNumber},
};
use crate::{
    project_file::{
        AtomicProjectWriter, Consent, DEFAULT_FILE_NAME, FilePrint, NotStored, OwnFile,
        PreparedFile, ProjectRecord, Removal, WriteError,
    },
    terminal::say,
};
use kernel::{Host, Moment, ProjectTurn, Whole};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
};

/// Чем кончаются имена записок.
pub(super) const NOTE: &str = ".note";
/// На сколько имя соседа копии — записки или замка — длиннее её собственного. Копию называют так, чтобы сосед влез целиком:
/// по имени записки находят саму копию, и укорачивать его нельзя.
pub(super) const BESIDE_ROOM: usize = ".".len() + NOTE.len();

/// Работа, которую пора сберечь: все ветки проекта.
#[derive(Debug, Clone)]
pub struct Work {
    pub project: Whole,
    /// Всё до этого мига в неё вошло.
    pub at: Moment,
    /// Который это проект по счёту: пока копию пишут, его могли и сменить.
    pub turn: ProjectTurn,
    pub(super) number: SnapshotNumber,
    newest_safe: NewestSafe,
    /// Имя проекта, каким его знает человек.
    name: String,
    /// Файл, в котором проект живёт или куда его собирались записать.
    former: Option<PathBuf>,
    /// Копии, в которых лежала прежняя работа этого же проекта. Другие ему чужие, даже если нашлись позже.
    copies: Vec<KeptCopy>,
    /// Текст копии. Собирают его один раз, сколько бы мест потом ни пробовали.
    file: OnceLock<Result<PreparedFile, WriteError>>,
    #[cfg(test)]
    when_written: WhenWritten,
}

/// Проверкам: что позвать, когда копия уже записана, а нужна ли она ещё, не спрошено.
#[cfg(test)]
#[derive(Clone, Default)]
struct WhenWritten(Option<Arc<dyn Fn() + Send + Sync>>);

#[cfg(test)]
impl std::fmt::Debug for WhenWritten {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("WhenWritten")
    }
}

impl Work {
    /// Подтверждённое на этот миг.
    pub fn of(host: &Host, home: &ProjectHome) -> Self {
        let Taken {
            work: (project, at),
            turn,
            former,
            copies,
            number,
            newest_safe,
        } = home.take(host);
        let named = former.as_deref().unwrap_or(Path::new(DEFAULT_FILE_NAME));
        Self {
            project,
            at,
            turn,
            number,
            newest_safe,
            name: named
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            former,
            copies,
            file: OnceLock::new(),
            #[cfg(test)]
            when_written: WhenWritten::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn for_tests(
        project: impl Into<Whole>,
        at: Moment,
        name: &str,
        former: Option<&Path>,
    ) -> Self {
        Self {
            project: project.into(),
            at,
            turn: ProjectTurn::FIRST,
            number: SnapshotNumber::default(),
            newest_safe: NewestSafe::default(),
            name: name.to_owned(),
            former: former.map(Path::to_owned),
            copies: Vec::new(),
            file: OnceLock::new(),
            when_written: WhenWritten::default(),
        }
    }

    /// Та же работа, но записавший копию зовёт `pause` и идёт дальше, только когда тот вернётся.
    #[cfg(test)]
    pub(super) fn pausing_when_written(mut self, pause: impl Fn() + Send + Sync + 'static) -> Self {
        self.when_written = WhenWritten(Some(Arc::new(pause)));
        self
    }

    /// Копия записана. Вне проверок здесь ничего не происходит.
    #[cfg(test)]
    pub(super) fn is_written(&self) {
        if let Some(pause) = &self.when_written.0 {
            pause();
        }
    }

    /// Работа, из которой файл не собрать: запись копии сорвётся посередине, уже заняв место.
    #[cfg(test)]
    pub(super) fn that_cannot_be_written(self) -> Self {
        let message = "asked for by the test".to_owned();
        let set = self.file.set(Err(WriteError::NotSerializable { message }));
        assert!(set.is_ok(), "копию уже собрали");
        self
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Она лежит там, где переживёт и перезагрузку.
    pub fn is_safe(&self) {
        self.newest_safe.reach(self.number);
    }

    /// Более новая работа того же проекта уже в надёжном месте, и беречь эту незачем.
    pub(super) fn is_outdated(&self) -> bool {
        self.newest_safe.is_past(self.number)
    }

    pub(super) fn former(&self) -> Option<&Path> {
        self.former.as_deref()
    }

    /// Копии, куда можно положить и новую работу: каждую сверяют ещё раз, когда до неё дойдёт запись.
    pub fn copies(&self) -> &[KeptCopy] {
        &self.copies
    }

    /// Собирает копию в памяти, если она ещё не собрана. Диска не касается: зовут это раньше, чем начинают его ждать.
    pub fn prepare(&self) {
        // Не собралась — об этом скажет сама запись.
        let _ = self.prepared();
    }

    fn prepared(&self) -> Result<&PreparedFile, NotKept> {
        let file = self.file.get_or_init(|| {
            // Личности у копии нет: она появится, когда копию откроют, и с прежним проектом её не спутают.
            let record = ProjectRecord::of_project(&self.project.document, None);
            PreparedFile::of(record.with_variants(&self.project.variants))
        });
        file.as_ref().map_err(|why| NotKept::File(why.clone()))
    }
}

/// Почему копия не легла.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotKept {
    Disk(ErrorKind),
    File(WriteError),
    /// Диск не ответил вовремя.
    TooSlow,
    /// У пользователя нет ни одной папки, куда можно писать.
    NoPlace,
    /// Пока диск не отвечал, сберегли более новую работу. Со старой копией при запуске не разобрались бы, какая из двух свежее.
    Outdated,
}

impl From<io::Error> for NotKept {
    fn from(error: io::Error) -> Self {
        Self::Disk(error.kind())
    }
}

/// Что записано рядом с копией.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Note {
    former: Option<PathBuf>,
    is_told: bool,
    /// Что мы в копию записали.
    print: FilePrint,
}

impl Note {
    /// `None` — записки нет, или она испорчена: перед нами обычный проект. О том ли файле записка, она сама не знает: сверяют отпечаток.
    fn of(copy: &Path) -> Option<Self> {
        let bytes = fs::read(beside(copy, NOTE)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    fn write(&self, copy: &Path) -> io::Result<()> {
        let known = Self {
            // Имя, которого не записать текстом, подсказать потом не выйдет. Сама копия от этого не хуже.
            former: self.former.clone().filter(|path| path.to_str().is_some()),
            ..*self
        };
        let bytes = serde_json::to_vec(&known)?;
        // В записке назван проект: видна она тем же, кому и копия.
        document::atomic_file::replace_like(&beside(copy, NOTE), &bytes, copy).map(drop)
    }
}

/// Имя соседнего файла: начинается с точки, и рядом с копией его не видно.
fn beside(copy: &Path, ending: &str) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(copy.file_name().unwrap_or_default());
    name.push(ending);
    copy.with_file_name(name)
}

/// Копия, которую мы оставили или открыли проектом.
#[derive(Debug, Clone)]
pub struct KeptCopy {
    path: PathBuf,
    file: Arc<OwnFile>,
    former: Option<PathBuf>,
    /// Под этим замком копию пишут и убирают: запоздавшее сохранение не должно убрать то, что положили туда только что.
    inside: Arc<Mutex<Inside>>,
}

/// Что в копии лежит.
#[derive(Debug)]
struct Inside {
    /// Каким проект был, когда его сюда положили. `None` — то, с чего открыли проект: любая правка новее.
    held: Option<Moment>,
    /// Что об этом сказано в записке.
    print: FilePrint,
}

impl KeptCopy {
    /// `None` — по этому пути лежит обычный проект. `file` только что прочли.
    pub(super) fn at(path: &Path, file: &Arc<OwnFile>) -> Option<Self> {
        let note = Note::of(path).filter(|note| file.left() == Some(note.print))?;
        let (held, print) = (None, note.print);
        Some(Self {
            path: path.to_owned(),
            file: file.clone(),
            former: note.former,
            inside: Arc::new(Mutex::new(Inside { held, print })),
        })
    }

    /// Кладёт работу в пустой файл, который для неё только что завели.
    pub(super) fn put(path: PathBuf, work: &Work) -> Result<Self, NotKept> {
        let file = Arc::new(OwnFile::at(&path));
        let writer = AtomicProjectWriter::new();
        // Кроме пустого места, которое сами и завели, заменять здесь нечего.
        let consent = Consent::Seen(FilePrint::of(&[]));
        let saved = work.prepared().and_then(|ready| {
            let saved = file.save(ready, consent, &writer);
            saved.map_err(not_kept)
        });
        let print = match (saved, file.left()) {
            (Ok(_), Some(print)) => print,
            (saved, _) => {
                // Пустого файла под именем проекта не оставляют. А непустой или занятый — уже не наш.
                if let Removal::Refused(why) = file.remove_blank() {
                    say(format_args!("{} stays empty: {why}", path.display()));
                }
                return Err(saved.err().unwrap_or(NotKept::NoPlace));
            }
        };
        let held = Some(work.at);
        let copy = Self {
            path,
            file,
            former: work.former.clone(),
            inside: Arc::new(Mutex::new(Inside { held, print })),
        };
        copy.tell(print, false);
        // Держать копию незачем: открыть её может кто угодно.
        copy.let_go();
        Ok(copy)
    }

    /// Наша ли это копия и правда ли, что человеку о ней ещё не говорили. Под её именем может лежать уже и другой проект: чтобы это
    /// узнать, читают его целиком.
    pub(super) fn is_untold(copy: &Path) -> bool {
        let note = Note::of(copy).filter(|note| !note.is_told);
        note.is_some_and(|note| {
            FilePrint::on_disk(copy).is_ok_and(|found| found == Some(note.print))
        })
    }

    /// Человек о копии знает. Сама она остаётся ему.
    pub fn is_told(copy: &Path) {
        let Some(note) = Note::of(copy) else {
            return;
        };
        let told = Note {
            is_told: true,
            ..note
        };
        if let Err(error) = told.write(copy) {
            say(format_args!(
                "{} will be told about again: {error}",
                copy.display()
            ));
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Файл, в котором проект жил.
    pub fn former(&self) -> Option<&Path> {
        self.former.as_deref()
    }

    pub(super) const fn file(&self) -> &Arc<OwnFile> {
        &self.file
    }

    /// Одна ли это копия.
    pub(super) fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.file, &other.file)
    }

    fn inside(&self) -> MutexGuard<'_, Inside> {
        // Упавший поток о новом не сказал: здесь то, что в копии лежало раньше.
        self.inside.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// На месте ли копия и то ли в ней, что мы оставили.
    pub(super) fn is_in_place(&self) -> bool {
        self.lies_as_we_left(&self.inside())
    }

    fn lies_as_we_left(&self, inside: &Inside) -> bool {
        self.has_our_note(inside.print) && self.file.is_as_we_left()
    }

    /// Та ли это работа, которую сюда клали. Диска не касается.
    pub fn holds(&self, work: &Work) -> bool {
        // Занято — в копию пишут прямо сейчас. Диск при этом мог и зависнуть, а ждать его здесь некому.
        let inside = self.inside.try_lock();
        inside.is_ok_and(|inside| inside.held == Some(work.at))
    }

    /// Кладёт сюда и эту работу. Лежит уже — только убеждается, что копия на месте: убрать её могли и мимо нас. Пишет поверх прежней
    /// записи — своей: копию могли открыть и поправить, и тогда она уже не наша.
    pub(super) fn take_in(&self, work: &Work) -> Result<(), NotKept> {
        let mut inside = self.inside();
        let held = Some(work.at);
        if inside.held == held && self.lies_as_we_left(&inside) {
            return Ok(());
        }
        let ready = work.prepared()?;
        let saved = self
            .file
            .save(ready, Consent::OwnWork, &AtomicProjectWriter::new());
        saved.map_err(not_kept)?;
        *inside = Inside {
            held,
            print: self.file.left().unwrap_or(inside.print),
        };
        self.tell(inside.print, false);
        Ok(())
    }

    /// Проект, каким он был в миг `saved`, лёг в другое надёжное место. Копию убирают, если в ней нет ничего новее — ни работы, ни выбора
    /// ветки, — лежит то самое, что мы оставили, и никто её не открыл. `false` — помнить о ней ещё надо: там есть и то, чего больше нигде
    /// нет, или диск её не отдал, и убирать придётся снова.
    ///
    /// Что файл — ещё копия, а не дом проекта, знает [`ProjectHome`]: зовут отсюда только его.
    pub(super) fn is_not_needed(&self, saved: Moment) -> bool {
        // Занято — в копию пишут прямо сейчас, и пишут то, чего в файле ещё не было.
        let Ok(inside) = self.inside.try_lock() else {
            return false;
        };
        if inside.held.is_some_and(|held| !saved.covers(held)) {
            return false;
        }
        self.remove(inside.print)
    }

    /// Только что положенная копия не пригодилась, а рассказать о ней ещё никому не успели.
    pub(super) fn withdraw(&self) {
        self.remove(self.inside().print);
    }

    /// `false` — диск её не отдал.
    fn remove(&self, print: FilePrint) -> bool {
        match self.file.remove() {
            Removal::Removed => self.forget_note(print),
            // Открыли её или поправили: теперь она того, кто это сделал.
            Removal::NotOurs => {}
            Removal::Refused(why) => {
                self.stays(print, why);
                return false;
            }
        }
        true
    }

    /// Копию убрать не вышло, а всё, что в ней есть, уже лежит в другом месте. Останется она и до следующего запуска — говорить о ней
    /// человеку нечего.
    fn stays(&self, print: FilePrint, why: ErrorKind) {
        let is_untold = |note: Note| note.print == print && !note.is_told;
        if Note::of(&self.path).is_some_and(is_untold) {
            say(format_args!("{} stays for now: {why}", self.path.display()));
            self.tell(print, true);
        }
    }

    /// Проект записали прямо сюда: теперь это его файл, а не копия.
    pub(super) fn is_a_project_now(&self) {
        self.forget_note(self.inside().print);
    }

    /// С проектом расстались, а сама копия остаётся человеку. Спрашивать о ней больше не станут.
    pub fn leave(&self) {
        let print = self.inside().print;
        if self.has_our_note(print) {
            self.tell(print, true);
        }
        self.file.let_go();
    }

    pub fn let_go(&self) {
        self.file.let_go();
    }

    fn has_our_note(&self, print: FilePrint) -> bool {
        Note::of(&self.path).is_some_and(|note| note.print == print)
    }

    fn tell(&self, print: FilePrint, is_told: bool) {
        let note = Note {
            former: self.former.clone(),
            is_told,
            print,
        };
        // Копия цела и без записки. Но при запуске о ней тогда не скажут.
        if let Err(error) = note.write(&self.path) {
            say(format_args!(
                "The note about {} was not written: {error}",
                self.path.display()
            ));
        }
    }

    fn forget_note(&self, print: FilePrint) {
        if self.has_our_note(print) {
            // Не убралась — не беда: без копии она ничего не значит.
            let _ = fs::remove_file(beside(&self.path, NOTE));
        }
    }
}

fn not_kept(why: NotStored) -> NotKept {
    match why {
        NotStored::File(error) => NotKept::File(error),
        NotStored::OpenElsewhere | NotStored::LockUnreadable | NotStored::Counter(_) => {
            NotKept::Disk(ErrorKind::ResourceBusy)
        }
    }
}
