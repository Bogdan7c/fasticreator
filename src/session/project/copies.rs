//! Копии работы, которой не нашлось места в своём файле. Это обычные проекты, и открыть их можно без нас, из проводника.
//!
//! Рядом с копией лежит записка `.имя.note`: где проект жил, что мы в копию записали и знает ли о ней человек. По записке копию и
//! узнают, откуда бы её ни открыли: своим файлом она не становится, а исчезает вместе с запиской, как только всё, что в ней есть, легло
//! в другое надёжное место. Лежит под этим именем не то, о чём записка, — перед нами обычный проект, и убирать его никто не вправе.
//!
//! Без записки копию не предложат, поэтому ложится записка первой, а сбережённой работа считается, только когда на месте обе.
//!
//! Пишут копию один раз. Работа ушла дальше — рядом ложится новая, а какие стали лишними, решает уборка ([`tidying`](super::tidying)).
//!
//! Где копии лежат, решает [`SafePlaces`](super::SafePlaces).
use super::{
    LeftCopy, ProjectHome,
    home::{Reached, Taken},
    queue::{NewestSafe, SnapshotNumber},
};
use crate::{
    project_file::{
        AtomicProjectWriter, Consent, DEFAULT_FILE_NAME, FilePrint, Locks, NotStored, OwnFile,
        PreparedFile, ProjectRecord, Removal, WorkMark, WorkMarks, WriteError,
    },
    terminal::say,
};
use kernel::{Host, Moment, ProjectTurn, Whole};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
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
    /// Файлы, которые программа держит: копию, которую она же и читает, она не уберёт.
    locks: Locks,
    /// Какая работа сюда вошла.
    marks: WorkMarks,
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
            locks,
            marks,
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
            locks,
            marks,
            file: OnceLock::new(),
            #[cfg(test)]
            when_written: WhenWritten::default(),
        }
    }

    /// Спасённые копии, от которых эта работа пошла, самая давняя первая.
    fn ancestors(&self) -> Vec<LeftCopy> {
        let rescued = self.copies.iter().filter(|copy| copy.is_rescued());
        rescued.flat_map(KeptCopy::with_ancestors).collect()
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
            locks: Locks::default(),
            marks: WorkMarks::default(),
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

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Какая работа сюда вошла.
    pub const fn marks(&self) -> &WorkMarks {
        &self.marks
    }

    /// До какого места эта работа дошла.
    pub(super) const fn reached(&self) -> Reached {
        Reached {
            turn: self.turn,
            work: self.at.work,
        }
    }

    /// Она лежит там, где переживёт и перезагрузку.
    pub fn is_safe(&self) {
        self.newest_safe.reach(self.number);
    }

    /// То же, и впервые ли. Нет — значит, лежит она там уже или лежит и более новая, и ещё одна копия ни к чему.
    pub(super) fn is_safe_at_last(&self) -> bool {
        self.newest_safe.reach(self.number)
    }

    /// Лежит ли в надёжном месте она сама или более новая.
    pub(super) fn is_safe_by_now(&self) -> bool {
        self.newest_safe.is_at(self.number)
    }

    /// Более новая работа того же проекта уже в надёжном месте, и беречь эту незачем.
    pub(super) fn is_outdated(&self) -> bool {
        self.newest_safe.is_past(self.number)
    }

    pub(super) fn former(&self) -> Option<&Path> {
        self.former.as_deref()
    }

    /// Копии этого проекта, которые уже лежат.
    pub fn copies(&self) -> &[KeptCopy] {
        &self.copies
    }

    /// Собирает копию в памяти, если она ещё не собрана. Диска не касается: зовут это раньше, чем начинают его ждать.
    pub fn prepare(&self) {
        // Не собралась — об этом скажет сама запись.
        let _ = self.prepared();
    }

    pub(super) fn prepared(&self) -> Result<&PreparedFile, NotKept> {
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
pub(super) struct Note {
    pub former: Option<PathBuf>,
    is_told: bool,
    /// Что мы в копию записали.
    print: FilePrint,
    /// Какая работа в ней лежит. Пусто — записку оставил редактор, который об этом не писал.
    #[serde(default, skip_serializing_if = "WorkMarks::is_empty")]
    pub marks: WorkMarks,
    /// Сохранять эту работу человек отказался. Лежит она, пока не выйдет срок: вдруг он передумает.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_discarded: bool,
    /// Здесь живёт обычный проект, а не копия. О нём знают и без нас, и записка нужна одному: чтобы не спрашивали.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_project: bool,
    /// Спасённые копии, от которых эта работа пошла: каждый запуск открывал прежнюю и клал новую рядом. Не нужны они станут все разом.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ancestors: Vec<LeftCopy>,
}

impl Note {
    /// Записка о проекте, который лежит среди копий, но сам не копия.
    const fn of_project(print: FilePrint) -> Self {
        Self {
            former: None,
            is_told: true,
            print,
            ancestors: Vec::new(),
            marks: WorkMarks::none(),
            is_discarded: false,
            is_project: true,
        }
    }

    /// Просили ли не говорить о том, что здесь лежит.
    pub const fn is_told(&self) -> bool {
        self.is_told
    }

    /// Отказались ли от этой работы и давно ли. `None` — не отказывались или не узнать.
    pub fn discarded_for(copy: &Path) -> Option<Duration> {
        Self::of(copy).filter(|note| note.is_discarded)?;
        let decided_at = fs::metadata(beside(copy, NOTE)).ok()?.modified().ok()?;
        // Часы могли и перевести назад: тогда ещё рано.
        decided_at.elapsed().ok()
    }

    /// О том ли файле эта записка. Под этим именем может лежать уже и другой проект.
    pub fn is_about(&self, found: FilePrint) -> bool {
        self.print == found
    }

    /// Самая новая работа, которая лежит в копии.
    pub fn mark(&self) -> Option<WorkMark> {
        self.marks.own()
    }

    /// `None` — записки нет, или она испорчена: перед нами обычный проект. О том ли файле записка, она сама не знает: сверяют отпечаток.
    pub fn of(copy: &Path) -> Option<Self> {
        let bytes = fs::read(beside(copy, NOTE)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// Убирает записку о файле, которого больше нет.
    pub fn forget(copy: &Path) {
        if Self::of(copy).is_some() {
            // Не убралась — не беда: без копии она ничего не значит.
            let _ = fs::remove_file(beside(copy, NOTE));
        }
    }

    fn write(&self, copy: &Path) -> io::Result<()> {
        let known = Self {
            // Имя, которого не записать текстом, подсказать потом не выйдет. Сама копия от этого не хуже.
            former: self.former.clone().filter(|path| path.to_str().is_some()),
            ancestors: self
                .ancestors
                .iter()
                .filter(|copy| copy.path.to_str().is_some())
                .cloned()
                .collect(),
            marks: self.marks.clone(),
            ..*self
        };
        let bytes = serde_json::to_vec(&known)?;
        // В записке назван проект: видна она тем же, кому и копия.
        document::atomic_file::replace_like(&beside(copy, NOTE), &bytes, copy).map(drop)
    }
}

/// Говорить ли человеку о копии при следующем запуске.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tell {
    Ask,
    Nothing,
    /// Тоже ничего, а через срок убрать и саму копию.
    Discarded,
}

/// Имя соседнего файла: начинается с точки, и рядом с копией его не видно.
fn beside(copy: &Path, ending: &str) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(copy.file_name().unwrap_or_default());
    name.push(ending);
    copy.with_file_name(name)
}

/// Копия, которую мы оставили или открыли проектом. Записали её один раз, и другой работы в ней уже не бывает.
#[derive(Debug, Clone)]
pub struct KeptCopy {
    path: PathBuf,
    file: Arc<OwnFile>,
    former: Option<PathBuf>,
    /// Каким проект был, когда его сюда положили. `None` — то, с чего открыли проект: любая правка новее.
    held: Option<Moment>,
    /// Что в ней лежит: это же сказано в записке.
    print: FilePrint,
    /// Спасённые копии, от которых она пошла.
    ancestors: Vec<LeftCopy>,
    marks: WorkMarks,
}

impl KeptCopy {
    /// `None` — по этому пути лежит обычный проект. `file` только что прочли.
    pub(super) fn at(path: &Path, file: &Arc<OwnFile>) -> Option<Self> {
        let is_about_it = |note: &Note| !note.is_project && file.left() == Some(note.print);
        let note = Note::of(path).filter(is_about_it)?;
        Some(Self {
            path: path.to_owned(),
            file: file.clone(),
            former: note.former,
            held: None,
            print: note.print,
            ancestors: note.ancestors,
            marks: note.marks,
        })
    }

    /// Копия работы в пустом файле, который для неё только что завели. На диске её ещё нет.
    ///
    /// Записка ложится первой ([`Self::lay_the_note`]), и только потом она сама ([`Self::lay_itself`]). Убьют программу между ними — останется
    /// записка без копии, и по ней ничего не предложат; наоборот осталась бы копия, о которой никто не узнает.
    pub(super) fn in_a_blank(path: PathBuf, work: &Work) -> Result<Self, NotKept> {
        Ok(Self {
            file: Arc::new(OwnFile::at(&path, &work.locks)),
            path,
            former: work.former.clone(),
            held: Some(work.at),
            print: work.prepared()?.print(),
            ancestors: work.ancestors(),
            marks: work.marks.clone(),
        })
    }

    pub(super) fn lay_the_note(&self) -> Result<(), NotKept> {
        // С этого мига пустой файл никто не уберёт как оставшийся от сбоя. Убрали раньше — записке не с чего снять права, и не ляжет она.
        self.file.hold().map_err(not_kept)?;
        Ok(self.note(Tell::Ask).write(&self.path)?)
    }

    pub(super) fn lay_itself(&self, work: &Work) -> Result<(), NotKept> {
        // Кроме пустого места, которое сами и завели, заменять здесь нечего.
        let consent = Consent::Seen(FilePrint::of(&[]));
        let writer = AtomicProjectWriter::new();
        let saved = self.file.save(work.prepared()?, consent, &writer);
        // Дальше она заперта, пока живо это окно или пока с проектом не расстались: работа в ней — того, кто сейчас за ней сидит, и предлагать её
        // соседнему окну нельзя. Убьют программу — замка не станет вместе с ней.
        saved.map(drop).map_err(not_kept)
    }

    /// Не легла копия или записка о ней — не остаётся ни той, ни другой: сбережённой такая работа не считается.
    pub(super) fn has_not_landed(&self) {
        // Пустого файла под именем проекта не оставляют. А непустой или занятый — уже не наш.
        if let Removal::Refused(why) = self.file.remove_blank() {
            say(format_args!("{} stays empty: {why}", self.path.display()));
        }
        self.forget_note();
    }

    /// Человек об этом проекте знает. Сам он остаётся ему. Ошибка — записать это рядом с ним не вышло.
    pub(super) fn is_told(copy: &Path) -> io::Result<()> {
        let told = match Note::of(copy) {
            Some(note) => Some(Note {
                is_told: true,
                ..note
            }),
            // Записки не было: лежит здесь обычный проект, и копией он от неё не становится.
            None => FilePrint::on_disk(copy)?.map(Note::of_project),
        };
        told.map_or(Ok(()), |told| told.write(copy))
    }

    /// Здесь теперь живёт обычный проект: его открыли или записали сюда сами. Лежит он среди копий, но спрашивать о нём не станут.
    pub(super) fn is_a_project(path: &Path) {
        let found = FilePrint::on_disk(path).ok().flatten();
        if let Some(Err(error)) = found.map(|print| Note::of_project(print).write(path)) {
            let path = path.display();
            say(format_args!("{path} will be asked about: {error}"));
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

    /// На месте ли копия и то ли в ней, что мы оставили.
    pub(super) fn is_in_place(&self) -> bool {
        self.has_our_note() && self.file.is_as_we_left()
    }

    /// То же, и следующий запуск о ней спросит: без этого работа, хоть и лежит, для человека пропала.
    pub(super) fn will_be_offered(&self) -> bool {
        self.our_note().is_some_and(|note| !note.is_told) && self.file.is_as_we_left()
    }

    /// Та ли это работа, которая здесь лежит. Спасённую узнают по содержимому: открыли её и ничего не поменяли — вторая такая же ни к чему.
    /// Диска не касается.
    pub fn holds(&self, work: &Work) -> bool {
        match self.held {
            Some(held) => held == work.at,
            None => work
                .prepared()
                .is_ok_and(|ready| ready.print() == self.print),
        }
    }

    /// С неё проект открыли, а не она с него снята.
    pub(super) fn is_rescued(&self) -> bool {
        self.held.is_none()
    }

    /// Работа снова лежит только здесь: при следующем запуске о копии спросят, даже если уже решили не спрашивать. `false` — спросить не выйдет, и
    /// беречь её надо в другом месте.
    pub(super) fn is_the_last(&self) -> bool {
        match self.our_note() {
            Some(note) if note.is_told => self.tell(Tell::Ask),
            Some(_) => true,
            None => false,
        }
    }

    /// Она сама и все, от кого она пошла.
    fn with_ancestors(&self) -> impl Iterator<Item = LeftCopy> {
        self.ancestors.iter().cloned().chain([self.as_left()])
    }

    pub(super) fn ancestors(&self) -> &[LeftCopy] {
        &self.ancestors
    }

    /// Какая работа в ней лежит.
    pub(super) const fn marks(&self) -> &WorkMarks {
        &self.marks
    }

    /// Записали ли файл, где проект жил, уже после неё. Спрашивает диск.
    pub(super) fn is_older_than_its_file(&self) -> bool {
        let written_at = |file: &Path| fs::metadata(file).ok()?.modified().ok();
        let file = self.former.as_deref().and_then(written_at);
        // Чего не узнать, того и не утверждают.
        file.is_some_and(|file| written_at(&self.path).is_some_and(|own| file > own))
    }

    /// Копия прошлого запуска, какой её запомнили. `None` — под этим именем уже ничего нет или лежит не она: обычный проект, другая работа.
    pub(super) fn remembered(known: &LeftCopy, locks: &Locks) -> Option<Self> {
        let (_, file) = OwnFile::read(&known.path, locks).ok()?;
        let copy = Self::at(&known.path, &Arc::new(file));
        copy.filter(|copy| copy.print == known.print)
    }

    /// Человеку есть что открыть и поновее: копия остаётся ему, а спрашивать о ней больше не станут.
    pub(super) fn is_known(&self) {
        if self.has_our_note() {
            self.tell(Tell::Nothing);
        }
    }

    /// Есть ли всё, что в копии, и в проекте, каким он был в миг `saved`: ни новой работы, ни нового выбора ветки в ней нет.
    pub(super) fn is_covered_by(&self, saved: Moment) -> bool {
        self.held.is_none_or(|held| saved.covers(held))
    }

    /// Только что положенная копия не пригодилась: более новая работа того же проекта уже в надёжном месте.
    pub(super) fn withdraw(&self) {
        self.remove();
    }

    /// Убирает копию, если в ней лежит то самое, что мы оставили, и никто её не открыл. `false` — помнить о ней ещё надо: диск её не отдал, и
    /// убирать придётся снова.
    ///
    /// Нужна ли она ещё, решает не она: зовут отсюда только того, кто подтвердил её работу в другом месте.
    pub(super) fn remove(&self) -> bool {
        match self.file.remove() {
            Removal::Removed => self.forget_note(),
            // Открыли её или поправили: теперь она того, кто это сделал.
            Removal::NotOurs => {}
            Removal::Refused(why) => {
                self.stays(why);
                return false;
            }
        }
        true
    }

    /// Копию убрать не вышло, а всё, что в ней есть, уже лежит в другом месте. Останется она и до следующего запуска — говорить о ней
    /// человеку нечего.
    fn stays(&self, why: ErrorKind) {
        if self.our_note().is_some_and(|note| !note.is_told) {
            say(format_args!("{} stays for now: {why}", self.path.display()));
            self.tell(Tell::Nothing);
        }
    }

    /// Проект записали прямо сюда: теперь это его файл, а не копия.
    pub(super) fn is_a_project_now(&self) {
        self.forget_note();
    }

    /// С проектом расстались, а сама копия остаётся человеку, пока не выйдет её срок. Спрашивать о ней больше не станут. `false` — записать это рядом с
    /// ней не вышло.
    pub(super) fn leave(&self) -> bool {
        let is_noted = !self.has_our_note() || self.tell(Tell::Discarded);
        self.file.let_go();
        is_noted
    }

    /// Она же, какой её запомнят.
    pub(super) fn as_left(&self) -> LeftCopy {
        LeftCopy {
            path: self.path.clone(),
            print: self.print,
        }
    }

    pub fn let_go(&self) {
        self.file.let_go();
    }

    fn our_note(&self) -> Option<Note> {
        Note::of(&self.path).filter(|note| !note.is_project && note.print == self.print)
    }

    fn has_our_note(&self) -> bool {
        self.our_note().is_some()
    }

    fn note(&self, tell: Tell) -> Note {
        Note {
            former: self.former.clone(),
            is_told: tell != Tell::Ask,
            print: self.print,
            ancestors: self.ancestors.clone(),
            marks: self.marks.clone(),
            is_discarded: tell == Tell::Discarded,
            is_project: false,
        }
    }

    /// Переписывает записку. `false` — диск не дал: она прежняя.
    fn tell(&self, tell: Tell) -> bool {
        let written = self.note(tell).write(&self.path);
        if let Err(error) = &written {
            say(format_args!(
                "The note about {} was not written: {error}",
                self.path.display()
            ));
        }
        written.is_ok()
    }

    fn forget_note(&self) {
        if self.has_our_note() {
            Note::forget(&self.path);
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
