//! Копии работы, которой не нашлось места в своём файле. Это обычные проекты, и открыть их можно без нас, из проводника.
//!
//! Что перед нами копия, сказано в ней самой: в начале файла записано, что это копия, где она лежит, где проект жил и какая в ней работа. По этому её и узнают, откуда бы её
//! ни открыли: своим файлом она не становится, а исчезает, как только всё, что в ней есть, легло в другое надёжное место. Сохранил человек проект на её место или унёс её
//! руками — пометки нет или она о другом месте: перед нами обычный проект, и убирать его никто не вправе.
//!
//! Ложится копия одним движением: есть она — есть и пометка. Ответы человека о ней лежат отдельно, в личной папке.
//!
//! Пишут копию один раз. Работа ушла дальше — рядом ложится новая, а какие стали лишними, решает уборка ([`tidying`](super::tidying)). Решает она по месту в самой работе, а не по
//! содержимому: прежнее человек мог вернуть и сам.
//!
//! Где копии лежат, решает [`SafePlaces`](super::SafePlaces).
use super::{
    ProjectHome,
    home::{Reached, Taken},
    places::{OldNote, SafePlaces, UnreadNote},
    proof::Claim,
    queue::{NewestSafe, SnapshotNumber},
};
use crate::{
    project_file::{
        AtomicProjectWriter, Consent, CopyLabel, DEFAULT_FILE_NAME, FilePrint, Head, LoadedProject,
        Locks, NotStored, OwnFile, PreparedCopy, ProjectRecord, Removal, Unread, WorkMark,
        WorkMarks, WriteError, load_document, real_place,
    },
    terminal::say,
};
use document::disk;
use kernel::{Host, Moment, ProjectTurn, Whole};
use std::{
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

/// На сколько имя замка копии длиннее её собственного. Копию называют так, чтобы сосед влез целиком: укороченного имени не узнало бы соседнее окно.
pub(super) const BESIDE_ROOM: usize = ".".len() + ".lock".len();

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
    /// Какая работа сюда вошла. Собственное место у неё есть всегда: новой копии не спутать ни с какой другой.
    marks: WorkMarks,
    /// Проект открыли и ничего в нём не поменяли.
    is_untouched: bool,
    /// Текст копии. Собирают его один раз, сколько бы мест потом ни пробовали.
    file: OnceLock<Result<PreparedCopy, WriteError>>,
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
            is_untouched,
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
            is_untouched,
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
        use crate::model::identity::IdentitySource as _;
        let opening = crate::identity::SystemIdentities.fresh();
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
            marks: WorkMarks::none().continued(crate::project_file::WorkMark {
                opening: crate::project_file::Opening::new(opening),
                work: at.work.0,
                choices: at.choices,
            }),
            is_untouched: false,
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

    /// Она лежит в этой копии, и перезагрузку та переживёт. Впервые ли: нет — значит, лежит она в надёжном месте уже или лежит и более новая, и ещё одна копия ни к чему.
    pub(super) fn is_safe_in(&self, copy: &KeptCopy) -> bool {
        self.newest_safe
            .reach(self.number, Claim::in_copy(self.turn, copy))
    }

    /// Где лежит самая новая работа этого проекта. Там ли она до сих пор, надо ещё спросить.
    pub(super) fn newest(&self) -> Option<Claim> {
        self.newest_safe.place()
    }

    /// Лежит ли в надёжном месте она сама или более новая.
    pub(super) fn is_safe_by_now(&self) -> bool {
        self.newest_safe.is_at(self.number)
    }

    /// Более новая работа того же проекта уже ложилась в надёжное место.
    pub(super) fn is_outdated(&self) -> bool {
        self.newest_safe.is_past(self.number)
    }

    /// Она и сейчас там, и беречь эту незачем. Спрашивает диск: стёрли ту — и эта снова последнее, что есть.
    pub(super) fn is_needless(&self, places: &SafePlaces) -> bool {
        let newest = self.newest().filter(|_| self.is_outdated());
        newest.is_some_and(|newest| newest.holds(&self.marks, places))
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

    pub(super) fn prepared(&self) -> Result<&PreparedCopy, NotKept> {
        let file = self.file.get_or_init(|| {
            // Личности у копии нет: она появится, когда копию откроют, и с прежним проектом её не спутают.
            let record = ProjectRecord::of_project(&self.project.document, None);
            let record = record.with_variants(&self.project.variants);
            PreparedCopy::of(record.marked(&self.marks), self.former())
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

/// Что за копия лежит в файле.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Identity {
    /// Файл, в котором проект жил.
    pub former: Option<PathBuf>,
    /// Вся работа, которая в ней есть. Собственное место у неё есть всегда.
    pub work: WorkMarks,
    /// Отметки её не разобрались, и место работы названо по содержимому. Сохраняли её где-нибудь или отказались от неё, уже не узнать.
    pub is_unmarked: bool,
    /// Ответ, который прежняя сборка записала рядом с копией.
    pub former_answer: Option<FormerAnswer>,
}

/// Ответ человека, каким его записывали прежние сборки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FormerAnswer {
    Shown,
    Discarded,
}

/// Что лежит по этому пути.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Contents {
    Copy(Identity),
    /// Копия, но сказано в ней о другом месте: папку переименовали или перенесли вместе с нею, переложили руками, или знак в ней испортился. Прятать такую нельзя, а убирать за человеком — тоже.
    Moved(Identity),
    /// Ничего, или обычный проект: место человека, и убирать здесь нечего.
    NotACopy,
    /// Файл есть, а что в нём, не узнать: он закрыт, испорчен или не читается записка о нём. Копий здесь нет — так об этом не говорят.
    Unknown,
}

impl Contents {
    /// Самого проекта не читает: хватает первых строк.
    pub fn at(path: &Path) -> Self {
        let head = match Head::read(path) {
            Ok(head) => head,
            // В пустом файле работы нет: место только что заняли под копию или убили того, кто её клал.
            Err(Unread::Gone | Unread::Blank) => return Self::NotACopy,
            Err(Unread::Refused(_) | Unread::Damaged) => return Self::Unknown,
        };
        if let Some(label) = head.label() {
            let is_here = label.is_at(&real_place(path));
            let former = label.clone().into_former();
            let is_unmarked = head.marks.own().is_none();
            // Копия, а отметки её не разобрались. Сама работа при этом может быть и цела.
            let work = match is_unmarked {
                false => Some(head.marks),
                true => work_by_its_content(path),
            };
            let Some(work) = work else {
                return Self::Unknown;
            };
            let known = Identity {
                former,
                work,
                is_unmarked,
                former_answer: None,
            };
            return match is_here {
                true => Self::Copy(known),
                false => Self::Moved(known),
            };
        }
        match OldNote::beside_of(path) {
            Ok(Some(note)) => Self::Copy(note.into()),
            Ok(None) => Self::NotACopy,
            Err(UnreadNote) => Self::Unknown,
        }
    }
}

/// Работа копии, об отметках которой ничего не известно: место её называет само содержимое. Ни с чем, кроме неё самой и того, что из неё открыли и сохранили, она не совпадёт, и лишней её не
/// сочтут. `None` — не читается и сам проект.
fn work_by_its_content(path: &Path) -> Option<WorkMarks> {
    let loaded = load_document(path).ok()?;
    Some(unmarked(loaded.print))
}

fn unmarked(print: FilePrint) -> WorkMarks {
    WorkMarks::none().continued(WorkMark::of_unmarked(print))
}

impl Identity {
    /// Для того, кто копию ищет, чтобы убрать или открыть: неизвестное для него — не копия.
    pub fn of(path: &Path) -> Option<Self> {
        match Contents::at(path) {
            Contents::Copy(known) => Some(known),
            Contents::Moved(_) | Contents::NotACopy | Contents::Unknown => None,
        }
    }
}

impl From<OldNote> for Identity {
    fn from(note: OldNote) -> Self {
        Self {
            former_answer: match (note.is_discarded, note.is_told) {
                (true, _) => Some(FormerAnswer::Discarded),
                (false, true) => Some(FormerAnswer::Shown),
                (false, false) => None,
            },
            former: note.former,
            work: note.marks,
            is_unmarked: false,
        }
    }
}

/// Какой работа копии приходится той, что лежит в файле её проекта.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BesideItsFile {
    /// Новее неё там ничего нет.
    Newest,
    /// В файле есть то, чего нет в ней.
    Older,
    /// Файл не ответил: новее ли он, неизвестно.
    Unknown,
}

/// Копия, которую мы оставили или открыли проектом. Записали её один раз, и другой работы в ней уже не бывает.
#[derive(Debug, Clone)]
pub struct KeptCopy {
    path: PathBuf,
    file: Arc<OwnFile>,
    former: Option<PathBuf>,
    work: WorkMarks,
    whose: Whose,
}

/// Чем кончилась уборка копии.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TakenAway {
    /// Её больше нет, или она теперь чужая: помнить о ней незачем.
    Gone,
    /// Диск её не отдал, и убирать придётся снова.
    NotYet,
    /// Работы её в другом месте больше нет: она снова последнее, что есть.
    StillNeeded,
}

/// Откуда у проекта эта копия.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Whose {
    /// Её положило это окно.
    Laid,
    /// С неё проект открыли. Какой человек её открыл, такой она и лежит, пока он не сохранит проект.
    Opened,
}

impl KeptCopy {
    /// `None` — по этому пути лежит обычный проект. `file` и `loaded` — то, что там только что прочли. `offered` — работа, которую редактор здесь предложил: тогда это копия, даже если сказано в ней
    /// о другом месте. Сам человек открыл такую из своей папки — это его проект.
    pub(super) fn opened(
        path: &Path,
        (file, loaded): (&Arc<OwnFile>, &LoadedProject),
        offered: Option<WorkMark>,
    ) -> Option<Self> {
        let label = loaded.copy.clone();
        let is_ours = |label: &CopyLabel| offered.is_some() || label.is_at(file.real());
        let (former, work) = match label.filter(is_ours) {
            // Отметки не разобрались — место работы называет её содержимое, как и при поиске.
            Some(label) => match loaded.marks.own() {
                Some(_) => (label.into_former(), loaded.marks.clone()),
                None => (label.into_former(), unmarked(loaded.print)),
            },
            None => {
                let note = OldNote::about(path)?;
                (note.former, note.marks)
            }
        };
        Some(Self {
            path: path.to_owned(),
            file: file.clone(),
            former,
            work,
            whose: Whose::Opened,
        })
    }

    /// Копия работы под именем, которое для неё выбрали. На диске её ещё нет.
    pub(super) fn in_a_blank(path: PathBuf, work: &Work) -> Self {
        Self {
            file: Arc::new(OwnFile::at(&path, &work.locks)),
            path,
            former: work.former.clone(),
            work: work.marks.clone(),
            whose: Whose::Laid,
        }
    }

    /// Кладёт её. Дальше она заперта, пока живо это окно или пока с проектом не расстались: работа в ней — того, кто сейчас за ней сидит, и предлагать её
    /// соседнему окну нельзя. Убьют программу — замка не станет вместе с ней.
    pub(super) fn lay(&self, work: &Work) -> Result<(), NotKept> {
        let ready = work.prepared()?.laid_at(self.file.real());
        // Кроме пустого места, которое сами и завели, заменять здесь нечего.
        let consent = Consent::Seen(FilePrint::of(&[]));
        let saved = self.file.save(&ready, consent, &AtomicProjectWriter::new());
        saved.map(drop).map_err(not_kept)
    }

    /// Держит ли это имя другое окно. Не держит никто — дальше держим мы.
    pub(super) fn is_held_by_others(&self) -> bool {
        matches!(self.file.hold(), Err(NotStored::OpenElsewhere))
    }

    /// Не легла — не остаётся и места, которое для неё завели.
    pub(super) fn has_not_landed(&self) {
        let removal = match self.file.left() {
            // Пустого файла под именем проекта не оставляют. А непустой или занятый — уже не наш.
            None => self.file.remove_blank(),
            // Легла, но диск её не подтвердил, и сбережённой она не считается. Работа сейчас в памяти, положат её в другое место, а такие копии копились бы с каждым сроком.
            Some(_) => self.file.remove(&|| true),
        };
        if let Removal::Refused(why) = removal {
            say(format_args!("{} stays: {why}", self.path.display()));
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
        self.file.is_as_we_left()
    }

    /// Ровно ли эта работа здесь лежит. Спасённую узнают по тому, что проект с тех пор, как его с неё открыли, не меняли: похожее содержимое ничего не значит, прежнее человек
    /// мог и вернуть. Диска не касается.
    pub fn holds(&self, work: &Work) -> bool {
        match self.whose {
            Whose::Laid => self.work.own() == work.marks.own(),
            Whose::Opened => work.is_untouched,
        }
    }

    /// С неё проект открыли, а не она с него снята.
    pub(super) fn is_rescued(&self) -> bool {
        self.whose == Whose::Opened
    }

    /// Какая работа в ней лежит.
    pub(super) const fn work(&self) -> &WorkMarks {
        &self.work
    }

    /// Есть ли в файле, где проект жил, что-то, чего нет в ней. Спрашивает диск.
    pub(super) fn beside_its_file(&self) -> BesideItsFile {
        let Some(former) = self.former.as_deref() else {
            return BesideItsFile::Newest;
        };
        let in_file = match Head::read(former) {
            Ok(head) => head.marks,
            Err(Unread::Refused(_)) => return BesideItsFile::Unknown,
            Err(Unread::Gone | Unread::Blank | Unread::Damaged) => WorkMarks::none(),
        };
        let told = |is_older| match is_older {
            true => BesideItsFile::Older,
            false => BesideItsFile::Newest,
        };
        if in_file.own().is_some() {
            return told(!self.work.cover_all(&in_file));
        }
        // Файл записала программа, которая отметок не ставит. Остаются часы, и врут они редко. Чего не узнать, того и не утверждают.
        let written_at = |file: &Path| disk::metadata(file).ok()?.modified().ok();
        told(
            written_at(former)
                .is_some_and(|file| written_at(&self.path).is_some_and(|own| file > own)),
        )
    }

    /// Убирает копию, если в ней лежит то самое, что мы оставили, и никто её не открыл.
    ///
    /// Нужна ли она ещё, решает не она: `is_spare` подтверждает, что её работа есть в другом месте, и спрашивают его последним, когда копия уже в руках.
    pub(super) fn remove(&self, is_spare: &dyn Fn() -> bool) -> TakenAway {
        match self.file.remove(is_spare) {
            Removal::Removed => OldNote::forget(&self.path),
            // Открыли её или поправили: теперь она того, кто это сделал.
            Removal::NotOurs => {}
            Removal::StillNeeded => return TakenAway::StillNeeded,
            Removal::Refused(why) => {
                say(format_args!("{} stays for now: {why}", self.path.display()));
                return TakenAway::NotYet;
            }
        }
        TakenAway::Gone
    }

    /// Проект записали прямо сюда: теперь это его файл, а не копия.
    pub(super) fn is_a_project_now(&self) {
        OldNote::forget(&self.path);
    }

    pub fn let_go(&self) {
        self.file.let_go();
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
