//! Файл открытого проекта: где он лежит, как на проект смотрели, когда записывали, и всё, что касается файла и документа сразу.
//!
//! Документ принадлежит сессии, а место файла — программе. Порознь их менять нельзя: взять место одного проекта и снимок
//! другого — значит записать второй поверх первого. Поэтому сменить проект, начать запись и принять её можно только отсюда, под
//! одним замком. Берут его раньше замка сессии и никогда не наоборот: ядро зовёт порты программы без своего замка.
//!
//! Можно ли писать в сам файл, решает [`OwnFile`]: диска он касается без этого замка.
use super::{
    aside::Leaving,
    copies::KeptCopy,
    file::ProjectFile,
    has_nothing_to_lose,
    lineage::Lineage,
    names::{ChosenFile, Destination, Spot, Wanted},
    places::SafePlaces,
    proof::Claim,
    queue::{FileQueue, NewestSafe, Silent, SnapshotNumber},
    reason_of,
    saving::{PhysicsLeft, Saving, StoreError, What, WholeSave},
    silent::InFlight,
    tidying::{Chores, Landed},
};
use crate::{
    editor::{AutosaveScope, SaveTarget},
    model::{project::Project, window_view::WindowView},
    project_file::{
        AtomicProjectWriter, Consent, FilePrint, FileTrouble, LoadError, Locks, NotStored, OwnFile,
        ProjectWriter, WorkMarks, WriteError,
    },
    saving::{Autosaving, SafetyCopies},
    session::services::ahead::physics::known::KnownPhysics,
};
use kernel::{
    AutosaveStart, Cause, Host, Moment, Opened, ProjectSave, ProjectTurn, Whole, WorkVersion,
    reasons,
};
use protocol::{Refusal, VariantId};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError},
    time::{Duration, SystemTime},
};

/// Копия стоит указателя.
#[derive(Clone)]
pub struct ProjectHome(pub(super) Arc<Home>);

pub(super) struct Home {
    pub(super) place: Mutex<Place>,
    /// По одному пути пишут по очереди.
    pub(super) queue: FileQueue,
    /// Файлы, которые держит эта программа: себе она не чужая.
    pub(super) locks: Locks,
    pub(super) chores: Chores,
    writer: Mutex<Arc<dyn ProjectWriter>>,
    /// Пишет ли проект себя сам. По этому же выбору решают, трогать ли его файл в самом конце.
    autosaving: Mutex<Autosaving>,
    /// Кладут ли страховочные копии, пока проект открыт.
    safety_copies: Mutex<SafetyCopies>,
    /// Лишние копии убирает один: двое, каждый со своей новой, убрали бы друг друга обе.
    pub(super) tidying: Mutex<()>,
    /// Проекты, работу которых человек сохранять отказался.
    pub(super) declined: Mutex<BTreeSet<ProjectTurn>>,
    /// Куда класть работу, которой нет места в своём файле.
    safe_places: Mutex<SafePlaces>,
    /// Проверкам: что стало с работой, когда проект сменили. `None` — с прошлого вопроса его не меняли.
    #[cfg(test)]
    was_left: Mutex<Option<super::Left>>,
    #[cfg(test)]
    pub(super) writes_end_within: Mutex<Duration>,
    /// Кому рассказать, что проект теперь живёт в другом файле.
    follower: OnceLock<Box<dyn Follower>>,
    /// Кончилась ещё одна запись.
    pub(super) write_ended: Condvar,
    /// Файлы, где проект этого сеанса жил, и копии, которые легли. Рядом с ними и ищут оставшееся: проект оттуда мог давно уйти.
    visited: Mutex<BTreeSet<PathBuf>>,
}

/// Слышит, что случилось с файлом проекта. Зовут его вне замков, а диска он касаться не вправе: ждёт его тот, кто сохраняет.
pub trait Follower: Send + Sync {
    /// Открыли проект из этого файла. `left_at` — прежние его файлы, от которых физика ещё не доехала.
    fn opens(&self, file: Option<&Path>, left_at: &[PathBuf]);

    /// Проект жил в одном файле, а теперь живёт в другом.
    fn moves(&self, from: &Path, to: &Path);

    /// Работа всех веток легла в файл.
    fn is_saved(&self);
}

impl Follower for KnownPhysics {
    fn opens(&self, file: Option<&Path>, left_at: &[PathBuf]) {
        Self::opens(self, file, left_at);
    }

    fn moves(&self, from: &Path, to: &Path) {
        self.has_moved(from, to);
    }

    fn is_saved(&self) {
        Self::is_saved(self);
    }
}

#[derive(Debug, Default)]
pub(super) struct Place {
    /// `None` — у проекта ещё нет файла.
    pub(super) own: Option<Own>,
    /// Копии, в которых лежит работа этого проекта: первой та, из которой его открыли. Каждая исчезнет, когда всё, что в ней есть, ляжет
    /// в свой файл.
    pub(super) copies: Vec<KeptCopy>,
    /// Файл, который человек выбрал ещё не записанному проекту. Первая запись могла и не удаться: повтор пойдёт сюда же.
    chosen: Option<ChosenFile>,
    /// Взгляд, записанный в файле.
    look: Look,
    /// Что в файле записано: на это ссылаются лежащие рядом расчёты.
    in_file: Option<Whole>,
    /// Чужая запись на месте нашей: пока файл держало другое окно, оно успело его сохранить.
    rewritten: Option<Rewritten>,
    /// Прежние файлы проекта, рядом с которыми ещё лежит его физика.
    physics_left_at: Vec<PathBuf>,
    /// Сколько записей уже кончилось: по этому числу ждущий узнаёт конец той, что ему мешала.
    pub(super) ended: u64,
    /// Работы нет в файле, и надёжного места страховочной копии не нашлось.
    pub(super) is_homeless: bool,
    /// Копии прошлых запусков, работа которых теперь в файле, уже поискали: чаще раза за открытие это ни к чему.
    is_line_clear: bool,
    /// Которым по счёту был выбор ветки, когда файл записали. Открытый проект начинает этот счёт с нуля.
    pub(super) choices_in_file: u64,
    /// Как смотрит окно сейчас. `None` — окна нет.
    seen_as: Option<Look>,
    /// Который это проект по счёту.
    pub(super) turn: ProjectTurn,
    /// Человек с ним уже расстался, хотя другого не открыл: окно закрывают. Копия, которую дописали после этого, — часть того, от чего он отказался.
    pub(super) is_parted_with: bool,
    /// Файл, в который нынешний проект пишут, пока запись не принята.
    pub(super) claimed: Option<PathBuf>,
    /// Запись, конца которой ждёт ядро.
    pub(super) in_flight: Option<InFlight>,
    newest_safe: NewestSafe,
    pub(super) lineage: Lineage,
}

/// Взгляд, который помнит файл проекта: как смотрят и на какую ветку.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub window: WindowView,
    pub variant: VariantId,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            window: WindowView::USUAL,
            variant: VariantId::MAIN,
        }
    }
}

/// Проект, каким его записали не мы.
#[derive(Debug)]
pub(super) struct Rewritten {
    pub print: FilePrint,
    pub whole: Whole,
}

/// Открытый проект целиком, взятый одним разом.
pub(super) struct Everything {
    pub in_file: InFileNow,
    pub now: Whole,
}

/// Что лежит в файле проекта.
pub(super) enum InFileNow {
    /// Файла у проекта ещё нет.
    Nothing,
    /// Прежняя наша запись.
    Ours(Whole),
    /// Работа другого окна: пока мы ждали файла, оно успело её сохранить.
    Theirs(Whole),
}

/// Файл проекта в один миг.
pub(super) struct OwnPlace {
    pub turn: ProjectTurn,
    pub path: PathBuf,
    pub file: Arc<OwnFile>,
}

impl OwnPlace {
    /// Тот же ли это проект в том же файле.
    pub fn is(&self, other: &Self) -> bool {
        self.turn == other.turn && Arc::ptr_eq(&self.file, &other.file)
    }
}

#[derive(Debug, Clone)]
pub(super) struct Own {
    /// Имя, под которым файл знает человек.
    path: PathBuf,
    pub(super) file: Arc<OwnFile>,
}

/// Работа открытого проекта и всё, что говорит, чья она: взято одним разом.
pub(super) struct Taken {
    pub work: (Whole, Moment),
    /// Который это проект по счёту.
    pub turn: ProjectTurn,
    /// Файл, с которым его связывает человек.
    pub former: Option<PathBuf>,
    /// Копии, в которых уже лежит его работа.
    pub copies: Vec<KeptCopy>,
    pub number: SnapshotNumber,
    pub newest_safe: NewestSafe,
    pub locks: Locks,
    pub marks: WorkMarks,
    /// Проект открыли и ничего в нём не поменяли.
    pub is_untouched: bool,
}

/// До какого места дошла работа открытого проекта.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reached {
    /// Который это проект по счёту.
    pub(super) turn: ProjectTurn,
    pub(super) work: WorkVersion,
}

/// Место прочитанного файла и взгляд, записанный в нём.
#[derive(Debug)]
pub struct At {
    pub lives: Lives,
    pub look: Look,
    /// Какая работа там уже лежит.
    pub marks: WorkMarks,
    /// Каким проект прочли.
    pub whole: Whole,
    pub physics_left_at: Vec<PathBuf>,
}

/// Где проект лежит.
#[derive(Debug)]
pub enum Lives {
    InFile {
        path: PathBuf,
        file: Arc<OwnFile>,
    },
    /// Только в копии: своего файла у него ещё нет.
    InCopy(KeptCopy),
}

/// На что меняют открытый проект.
pub enum Next {
    File(Box<ProjectFile>),
    New(Box<Project>),
}

/// Почему запись не началась.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotBegun {
    /// Файла у проекта ещё нет.
    NoFile,
    /// Прежняя запись не кончилась.
    Busy,
    /// Просили о другом проекте, а он уже закрыт.
    Replaced,
}

impl Default for ProjectHome {
    fn default() -> Self {
        Self::written_by(Arc::new(AtomicProjectWriter::new()))
    }
}

pub(super) fn whole<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    // Под этими замками лишь переставляют готовое: упавший поток оставил после себя целое.
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ProjectHome {
    /// `writer` пишет файл, когда его просит не окно: у окна исполнитель свой.
    pub fn written_by(writer: Arc<dyn ProjectWriter>) -> Self {
        let never = Autosaving {
            is_on: false,
            every: Duration::MAX,
        };
        Self(Arc::new(Home {
            place: Mutex::default(),
            queue: FileQueue::default(),
            locks: Locks::default(),
            chores: Chores::default(),
            writer: Mutex::new(writer),
            autosaving: Mutex::new(never),
            safety_copies: Mutex::new(SafetyCopies::OFF),
            tidying: Mutex::default(),
            declined: Mutex::default(),
            safe_places: Mutex::default(),
            #[cfg(test)]
            was_left: Mutex::default(),
            #[cfg(test)]
            writes_end_within: Mutex::new(super::silent::WRITES_END_WITHIN),
            follower: OnceLock::new(),
            write_ended: Condvar::new(),
            visited: Mutex::default(),
        }))
    }

    /// Рассказывать об этом файле ему. Лежащее рядом с проектом едет за ним, а возит его служба.
    pub fn is_followed_by(&self, follower: impl Follower + 'static) {
        let is_first = self.0.follower.set(Box::new(follower)).is_ok();
        debug_assert!(is_first, "за проектом следует кто-то один");
        self.tell_opened();
    }

    fn tell_opened(&self) {
        let Some(follower) = self.0.follower.get() else {
            return;
        };
        let (file, left_at) = {
            let place = whole(&self.0.place);
            let own = place.own.as_ref().map(|own| own.path.clone());
            (own, place.physics_left_at.clone())
        };
        follower.opens(file.as_deref(), &left_at);
    }

    /// Файл, в котором проект живёт. `None` — его ещё не записывали.
    pub(super) fn own_place(&self) -> Option<OwnPlace> {
        let place = whole(&self.0.place);
        let own = place.own.as_ref()?;
        Some(OwnPlace {
            turn: place.turn,
            path: own.path.clone(),
            file: own.file.clone(),
        })
    }

    /// Проект, каким он лежит в этом файле и какой он сейчас. `None` — живёт он уже не здесь.
    pub(super) fn everything(&self, host: &Host, own: &OwnPlace) -> Option<Everything> {
        // Проект меняют под этим же замком.
        let place = whole(&self.0.place);
        if !place.is(own) {
            return None;
        }
        let in_file = match &place.rewritten {
            Some(own) => InFileNow::Theirs(own.whole.clone()),
            None => place
                .in_file
                .clone()
                .map_or(InFileNow::Nothing, InFileNow::Ours),
        };
        Some(Everything {
            in_file,
            now: host.work().0,
        })
    }

    /// Прочли ли уже запись с этим отпечатком, которую на месте нашей оставил кто-то другой.
    pub(super) fn knows_rewritten(&self, own: &OwnPlace, print: FilePrint) -> bool {
        let place = whole(&self.0.place);
        let known = place.rewritten.as_ref();
        place.is(own) && known.is_some_and(|known| known.print == print)
    }

    /// В файле теперь лежит вот что. `None` — то, что оставили мы сами.
    pub(super) fn is_rewritten(&self, own: &OwnPlace, by: Option<Rewritten>) {
        let mut place = whole(&self.0.place);
        if place.is(own) {
            place.rewritten = by;
        }
    }

    /// Физика, лежавшая рядом с этими прежними файлами, доехала. Из файла проекта память о них уйдёт со следующей записью.
    pub(super) fn brought_from(&self, is_it: impl Fn(&Path) -> bool) {
        whole(&self.0.place)
            .physics_left_at
            .retain(|file| !is_it(file));
    }

    pub fn writer(&self) -> Arc<dyn ProjectWriter> {
        whole(&self.0.writer).clone()
    }

    /// Проверкам: пусть чужие программы пишут тем же диском, что и окно.
    #[cfg(test)]
    pub fn writes_with(&self, writer: Arc<dyn ProjectWriter>) {
        *whole(&self.0.writer) = writer;
    }

    /// Имя, под которым файл знает человек.
    pub fn path(&self) -> Option<PathBuf> {
        whole(&self.0.place)
            .own
            .as_ref()
            .map(|own| own.path.clone())
    }

    /// Куда класть работу, которой нет места в своём файле.
    pub fn safe_places(&self) -> SafePlaces {
        whole(&self.0.safe_places).clone()
    }

    pub fn keep_copies_in(&self, places: SafePlaces) {
        *whole(&self.0.safe_places) = places;
    }

    /// Рядом с этим файлом стоит искать оставшееся до конца сеанса.
    pub(super) fn has_been_at(&self, file: &Path) {
        whole(&self.0.visited).insert(file.to_owned());
    }

    pub(super) fn places_visited(&self) -> Vec<PathBuf> {
        whole(&self.0.visited).iter().cloned().collect()
    }

    /// Копия, из которой только что открыли спасённую работу. `None` — у проекта обычная судьба.
    pub fn rescued_from(&self) -> Option<KeptCopy> {
        whole(&self.0.place).copies.first().cloned()
    }

    /// Берёт работу вместе со всем, что говорит, чья она. Порознь нельзя: проект успели бы сменить, и работа одного легла бы в копию другого.
    pub(super) fn take(&self, host: &Host) -> Taken {
        // Проект меняют под этим же замком.
        let mut place = whole(&self.0.place);
        let work = host.work();
        let (at, now) = (work.1, (&work.0.document, &work.0.variants));
        Taken {
            is_untouched: place.lineage.is_untouched(at, now),
            marks: place.lineage.up_to(at),
            work,
            turn: place.turn,
            former: place.lives_at(),
            copies: place.copies.clone(),
            number: self.0.queue.next_number(),
            newest_safe: place.newest_safe.clone(),
            locks: self.0.locks.clone(),
        }
    }

    /// Работа проекта `turn` легла ещё и в эту копию.
    pub fn is_kept_in(&self, copy: KeptCopy, turn: ProjectTurn) {
        let mut place = whole(&self.0.place);
        if place.turn == turn && !place.is_parted_with {
            place.copies.push(copy);
            return;
        }
        drop(place);
        // С тем проектом человек уже расстался. Расстаться — не значит отказаться: не говорил он «не сохранять» — о копии спросит следующий запуск.
        let is_declined = whole(&self.0.declined).contains(&turn);
        self.chore(move |home| {
            if is_declined {
                home.safe_places().are_declined(copy.work());
            }
            copy.let_go();
        });
    }

    /// Какой проект открыт и до какого места дошла его работа: одно без другого ничего не значит.
    pub fn reached(&self, host: &Host) -> Reached {
        // Проект меняют под этим же замком.
        let place = whole(&self.0.place);
        Reached {
            turn: place.turn,
            work: host.work_version(),
        }
    }

    /// Файл, с которым проект связывает человек: свой, выбранный для первой записи или тот, где жила спасённая работа.
    pub fn lives_at(&self) -> Option<PathBuf> {
        whole(&self.0.place).lives_at()
    }

    /// Место, выбранное ещё не записанному проекту.
    pub fn chosen(&self) -> Option<ChosenFile> {
        whole(&self.0.place).chosen.clone()
    }

    /// Человек выбрал место проекту `about`. Пока проект туда не лёг, своим оно не становится. Открыт уже другой — ему это место не достаётся.
    pub fn choose(&self, about: ProjectTurn, chosen: ChosenFile) {
        let mut place = whole(&self.0.place);
        if place.turn == about && place.own.is_none() {
            place.chosen = Some(chosen);
        }
    }

    /// Файлы, которые держит программа: свой у проекта и копии с его работой.
    pub(super) fn held_files(&self) -> Vec<Arc<OwnFile>> {
        let place = whole(&self.0.place);
        let own = place.own.iter().map(|own| &own.file);
        let copies = place.copies.iter().map(KeptCopy::file);
        own.chain(copies).cloned().collect()
    }

    fn own_file(&self) -> Option<Arc<OwnFile>> {
        whole(&self.0.place)
            .own
            .as_ref()
            .map(|own| own.file.clone())
    }

    /// Тот ли это файл, в котором проект лежит. Ссылки раскрываются: имя другое, а файл может быть тот же.
    pub fn is_at(&self, path: &Path) -> bool {
        self.own_file().is_some_and(|own| own.is_at(path))
    }

    /// Почему в свой файл сейчас не записать: так вышло в прошлый раз.
    pub fn trouble(&self) -> Option<FileTrouble> {
        self.own_file().and_then(|own| own.trouble())
    }

    pub fn autosaving(&self) -> Autosaving {
        *whole(&self.0.autosaving)
    }

    pub fn safety_copies(&self) -> SafetyCopies {
        *whole(&self.0.safety_copies)
    }

    pub(super) fn set_safety_copies(&self, wanted: SafetyCopies) {
        *whole(&self.0.safety_copies) = wanted;
    }

    pub(super) fn set_autosaving(&self, wanted: Autosaving) {
        *whole(&self.0.autosaving) = wanted;
    }

    /// Как на проект смотрят в окне. В файл это попадёт со следующей записью.
    pub fn look_as(&self, look: Look) {
        whole(&self.0.place).seen_as = Some(look);
    }

    /// Смотрят не так, как записано в файле.
    pub fn has_unkept_view(&self) -> bool {
        whole(&self.0.place).has_unkept_view()
    }

    /// Читает проект с диска. Открытым он ещё не становится, но его файл уже наш, если его не занял другой.
    ///
    /// Прежнего чтения того же файла не ждут, даже если оно ещё идёт: замок у них общий, а зависший поток не держит никого, кроме себя. Копию,
    /// которую прямо сейчас убирают, ждут: или её не станет, или она останется. А прочли раньше — убирать её уже не станут.
    pub fn read(&self, wanted: impl Into<Wanted>) -> Result<ProjectFile, LoadError> {
        ProjectFile::read(wanted.into(), &self.0.locks)
    }

    /// С какого файла сессия начнёт. Документ этого файла ей отдадут при рождении: пока её нет, разойтись им не с чем.
    pub fn begin_at(&self, at: At) {
        let place = Place::of(at);
        self.has_moved(&place);
        *whole(&self.0.place) = place;
        self.tell_opened();
    }

    /// Сессия родилась с этим проектом. Зовут раньше, чем к ней пустят клиентов.
    pub fn is_carried_by(&self, host: &Host) {
        let mut place = whole(&self.0.place);
        place.lineage.begins(host.work_version());
        place.tell_trouble(host);
    }

    fn has_moved(&self, place: &Place) {
        if let Some(path) = place.lives_at() {
            self.has_been_at(&path);
        }
    }

    /// Открывает другой проект. Не открылся — не изменилось ничего: ни документ, ни место, ни копии.
    ///
    /// Диска здесь не касаются: зовёт это и окно. Прибирают за прежним проектом потом ([`ProjectHome::chore`]).
    pub fn replace(
        &self,
        host: &Host,
        next: Next,
        leaving: impl Into<Leaving>,
    ) -> Result<(), Refusal> {
        let (parting, left, then) = leaving.into().into_parts();
        let (opened, at) = match next {
            Next::File(file) => {
                let (opened, at) = file.split();
                (opened, Some(at))
            }
            Next::New(document) => (Opened::new(*document), None),
        };
        let mut next = at.map(Place::of).unwrap_or_default();
        let mut place = whole(&self.0.place);
        // Спрашивают раньше, чем проекта не станет: лежит ли вся его работа в файле, знает только ядро.
        let in_file = (!self.has_work(host)).then(|| host.work_version());
        let in_file = in_file.and_then(|work| place.in_own_file(work));
        if let Err(refusal) = host.open_losing(opened, parting) {
            drop(place);
            // Непригодившийся файл отпускают тоже не здесь.
            self.chore(move |_| drop(next));
            return Err(refusal);
        }
        #[cfg(test)]
        whole(&self.0.was_left).get_or_insert(left.clone());
        let turn = host.project_turn();
        next.lineage.begins(host.work_version());
        self.has_moved(&next);
        let mut former = std::mem::replace(&mut *place, Place { turn, ..next });
        // Ждали записи прежнего проекта — ждать больше нечего.
        self.0.write_ended.notify_all();
        place.tell_trouble(host);
        drop(place);
        self.tell_opened();
        let copies = std::mem::take(&mut former.copies);
        let former = former.parted(copies, in_file);
        self.remembers_refusal(former.turn, &left);
        self.chore(move |this| this.parts_with(&former, left, then));
        Ok(())
    }

    /// Что стало с работой, когда проект сменили в первый раз после прошлого вопроса. `None` — его не меняли.
    #[cfg(test)]
    pub fn how_it_was_left(&self) -> Option<super::Left> {
        whole(&self.0.was_left).take()
    }

    /// Рассказывает клиентам, что в файл не записать.
    fn tell_trouble(&self, host: &Host) {
        whole(&self.0.place).tell_trouble(host);
    }

    /// Смотрит, не прошла ли беда с файлом, и говорит, с каким. Не было её — диска не касается.
    pub(super) fn look_again(&self, host: &Host) -> Option<(Spot, FileTrouble)> {
        let own = whole(&self.0.place).own.clone()?;
        own.file.trouble()?;
        let real = own.file.real();
        let number = self.0.queue.next_number();
        // Файл держит замолчавшая запись: о беде известно то же, что и раньше.
        let trouble = match self.0.queue.take(real, number, self.writes_end_within()) {
            Ok(_turn) => {
                let trouble = own.file.look_again();
                if trouble.is_none() && own.file.is_as_we_left() {
                    // Чужую запись отменили: своя снова на месте.
                    host.work_is_back_in_its_file();
                }
                trouble
            }
            Err(Silent) => own.file.trouble(),
        };
        self.tell_trouble(host);
        let spot = Spot::known(own.path, own.file.real().to_owned());
        Some((spot, trouble?))
    }

    /// Та же беда, насколько о ней известно и без диска.
    pub(super) fn known_trouble(&self) -> Option<(Spot, FileTrouble)> {
        let own = whole(&self.0.place).own.clone()?;
        let trouble = own.file.trouble()?;
        Some((Spot::known(own.path, own.file.real().to_owned()), trouble))
    }

    /// Начинает запись: снимок, место и проект, которому они принадлежат, берутся вместе. `about` — проект, о котором просили: согласие
    /// занять место давали ему, и другой туда не пишут. `view` — как на проект смотрят; `None` — просит не окно, и в файле остаётся прежний
    /// взгляд.
    pub fn begin_save(
        &self,
        host: &Host,
        to: Destination,
        about: ProjectTurn,
        view: Option<WindowView>,
        cause: Cause,
    ) -> Result<Saving, NotBegun> {
        let mut place = self.place_of(about)?;
        let target = Target::of(&place, to, &self.0.locks)?;
        let begin = host.begin_save(target.kind, cause).ok_or(NotBegun::Busy)?;
        place.claimed = Some(target.own.file.real().to_owned());
        let view = view.unwrap_or(place.look.window);
        // Физика за проектом едет уже после записи. Закроют программу раньше — о прежнем месте напомнит сам файл.
        let own = place.own.as_ref();
        let leaves = own.filter(|own| !Arc::ptr_eq(&own.file, &target.own.file));
        let leaves = leaves.map(|own| own.path.clone());
        let physics = PhysicsLeft::behind(place.physics_left_at.clone(), leaves);
        // Нетронутый проект остаётся в своём файле байт в байт прежним. А в другом отметки новые: по ним узнают и копии, которые легли после открытия.
        let marks = match place.is_in(&target.own.file) {
            true => place.marks_in_own_file(&begin),
            false => place.lineage.up_to(begin.at),
        };
        let what = What::Project(Box::new(WholeSave::new(begin, (view, marks), physics)));
        // Место ещё под замком: чей снимок взяли позже, у того и номер больше.
        Ok(self.saving(&mut place, target.own, target.consent, what))
    }

    /// Место проекта, о котором просили.
    fn place_of(&self, about: ProjectTurn) -> Result<MutexGuard<'_, Place>, NotBegun> {
        let place = whole(&self.0.place);
        match place.turn == about {
            true => Ok(place),
            false => Err(NotBegun::Replaced),
        }
    }

    /// То же без просьбы: работа, которой нет в файле, новый взгляд или один счёт номеров. `None` — писать нечего, некуда или
    /// нельзя: файл сейчас не наш.
    pub fn begin_autosave(&self, host: &Host, scope: AutosaveScope) -> Option<Saving> {
        let mut place = whole(&self.0.place);
        let view = place.seen_as.unwrap_or(place.look).window;
        let Some(own) = place.own.clone() else {
            let (chosen, about) = (place.chosen.clone()?, place.turn);
            drop(place);
            // Файла ещё нет: счёту номеров отставать не от чего, а повторяют только неудавшуюся запись.
            let is_wanted = scope == AutosaveScope::Everything && self.has_work(host);
            let to = is_wanted.then(|| chosen.destination())?;
            let saving = self.begin_save(host, to, about, Some(view), Cause::kernel());
            return saving.ok();
        };
        if own.file.trouble().is_some() {
            return None;
        }
        let begun = match scope {
            // Документ мог и не измениться: тогда пишут ради одного взгляда.
            AutosaveScope::Everything if place.has_unkept_view() => host
                .begin_save(SaveTarget::OwnFile, Cause::kernel())
                .map(AutosaveStart::Project),
            _ => host.begin_autosave(scope),
        };
        let what = match begun? {
            AutosaveStart::Project(begin) => {
                place.claimed = Some(own.file.real().to_owned());
                let physics = PhysicsLeft::behind(place.physics_left_at.clone(), None);
                let marks = place.marks_in_own_file(&begin);
                What::Project(Box::new(WholeSave::new(begin, (view, marks), physics)))
            }
            AutosaveStart::Counter(begin) => What::Counter(begin),
        };
        Some(self.saving(&mut place, own, Consent::OwnWork, what))
    }

    fn saving(&self, place: &mut Place, own: Own, consent: Consent, what: What) -> Saving {
        let saving = Saving {
            home: self.clone(),
            turn: place.turn,
            is_at_home: place.is_in(&own.file),
            number: self.0.queue.next_number(),
            line: place.lineage.whole(),
            path: own.path,
            file: own.file,
            consent,
            what,
        };
        place.in_flight = Some(InFlight::of(&saving));
        saving
    }

    /// Принимает конец записи. `false` — проект уже другой: файл прежнего цел, а нынешнего это не касается.
    pub(super) fn finish(
        &self,
        host: &Host,
        saving: &Saving,
        stored: &Result<SystemTime, StoreError>,
    ) -> bool {
        let mut place = whole(&self.0.place);
        let is_own = match stored {
            Ok(written_at) => host.complete_save(saving.ticket(), *written_at),
            Err(_) => host.fail_save(saving.ticket()),
        };
        if !is_own {
            return false;
        }
        place.ended += 1;
        place.in_flight = None;
        self.0.write_ended.notify_all();
        let (mut former, mut kept) = (None, None);
        let mut moved_in = Vec::new();
        if let What::Project(own) = &saving.what {
            let begin = &own.begin;
            place.claimed = None;
            // Место занято не нами: повтор туда же ничего не изменит, и в следующий раз о месте спросят снова.
            let is_taken =
                matches!(stored, Err(StoreError::NotStored(why)) if why.is_place_taken());
            if stored.is_ok() || is_taken {
                place.chosen = None;
            }
            place.chosen_is_tried();
            if stored.is_ok() {
                // Записали прямо в копию: домом она становится под тем же замком, под которым перестаёт быть копией.
                let is_home_now = |copy: &mut KeptCopy| copy.file().real() == saving.file.real();
                moved_in = place.copies.extract_if(.., is_home_now).collect();
                let saved = place.lineage.up_to(begin.at);
                let saved = Claim::in_file(saving.turn, saved, &saving.file);
                place.newest_safe.reach(saving.number, saved.clone());
                kept = Some(saved);
                place.is_homeless = false;
                place.choices_in_file = begin.at.choices;
                if !place.is_in(&saving.file) {
                    place.lineage.has_moved();
                }
                former = place.own.replace(Own {
                    path: saving.path.clone(),
                    file: saving.file.clone(),
                });
                place.look = Look {
                    window: own.view,
                    variant: VariantId(begin.variants.shown),
                };
                place.in_file = Some(Whole {
                    document: Project::clone(&begin.snapshot),
                    variants: begin.variants.clone(),
                });
                place.rewritten = None;
                place.physics_left_at = own.physics_left_at();
            }
        }
        match stored {
            Err(StoreError::NotStored(why))
                if place.is_in(&saving.file) && !saving.is_counter() =>
            {
                if why.trouble().is_some()
                    || matches!(why, NotStored::File(WriteError::PlaceIsGone { .. }))
                {
                    // На месте файла чужое, или его диск отключили: прежней нашей записи там тоже больше нет.
                    host.work_left_its_file();
                }
                // Беда с диском — тоже ответ на вопрос, почему файл отстал.
                let reason = why.trouble().map_or(reasons::FILE_NOT_WRITTEN, reason_of);
                host.tell_file_trouble(Some(reason));
            }
            _ => place.tell_trouble(host),
        }
        drop(place);
        if let Some(follower) = self.0.follower.get() {
            let moved_from = former.as_ref().map(|former| &*former.path);
            if let Some(from) = moved_from.filter(|from| *from != saving.path) {
                follower.moves(from, &saving.path);
            }
            if kept.is_some() {
                follower.is_saved();
            }
        }
        // Проект переехал в другой файл: прежний отпускают уже без замка.
        if let Some(former) = former.filter(|former| !Arc::ptr_eq(&former.file, &saving.file)) {
            former.file.let_go();
        }
        moved_in.iter().for_each(KeptCopy::is_a_project_now);
        // Работа всех веток легла в свой файл. Копия, в которой за это время появилось что-то новее, остаётся.
        if let Some(claim) = kept {
            self.has_been_at(&saving.path);
            let file = saving.file.clone();
            let landed = match saving.is_at_home() {
                true => Landed::AtHome,
                false => Landed::InNewPlace,
            };
            // Файл уже записан, и просившему об этом пора знать: папка с копиями могла и зависнуть.
            self.chore(move |home| {
                home.tidy(&claim);
                home.clear_line(&claim, &file, landed);
            });
        }
        true
    }

    /// Занял ли этот файл другой проект, пока запись ждала очереди. Тогда она уже ничья и новое не затирает.
    pub(super) fn is_taken_from(&self, saving: &Saving) -> bool {
        let place = whole(&self.0.place);
        let own = place.own.as_ref().map(|own| own.file.real());
        let mut held = [own, place.claimed.as_deref()].into_iter().flatten();
        place.turn != saving.turn && held.any(|path| path == saving.file.real())
    }

    /// Который это проект по счёту.
    pub(super) fn turn(&self) -> ProjectTurn {
        whole(&self.0.place).turn
    }

    /// Держит ли этот файл другая программа. Спрашивает диск.
    pub(super) fn is_open_elsewhere(&self, file: &Path) -> bool {
        self.0.locks.is_held_elsewhere(file)
    }

    /// Проверкам: файл держит кто-то ещё.
    #[cfg(test)]
    pub(super) fn occupies(&self, real: &Path) -> super::queue::Turn<'_> {
        self.0.queue.try_take(real).expect("файл занят")
    }

    /// Есть ли работа, которой нет в файле.
    pub fn has_work(&self, host: &Host) -> bool {
        !has_nothing_to_lose(host.file_state())
    }
}

impl Place {
    /// Проект только что открыли.
    fn of(at: At) -> Self {
        let (own, copies) = match at.lives {
            Lives::InFile { path, file } => (Some(Own { path, file }), Vec::new()),
            Lives::InCopy(copy) => (None, vec![copy]),
        };
        Self {
            // Копия спасённой работы — не файл проекта: на неё никто не ссылается.
            in_file: own.is_some().then(|| at.whole.clone()),
            lineage: Lineage::after(at.marks, Some(at.whole)),
            own,
            copies,
            look: at.look,
            physics_left_at: at.physics_left_at,
            ..Self::default()
        }
    }

    /// Согласие заменить то, что лежало на выбранном месте, было на одну попытку: пока диск чинят, туда могли положить чужое.
    pub(super) fn chosen_is_tried(&mut self) {
        self.chosen = self.chosen.take().map(ChosenFile::once_tried);
    }

    fn lives_at(&self) -> Option<PathBuf> {
        let own = self.own.as_ref().map(|own| own.path.clone());
        let chosen = || Some(self.chosen.as_ref()?.path().to_owned());
        let former = || Some(self.copies.first()?.former()?.to_owned());
        own.or_else(chosen).or_else(former)
    }

    fn marks_in_own_file(&mut self, begin: &ProjectSave) -> WorkMarks {
        let now = (&*begin.snapshot, &begin.variants);
        self.lineage.in_own_file(begin.at, now)
    }

    /// Вся ли работа копий прошлых запусков, от которых проект пошёл, ещё не искана. Второй раз ответит «нет».
    pub(super) fn has_line_to_clear(&mut self) -> bool {
        let is_first = !std::mem::replace(&mut self.is_line_clear, true);
        is_first && !self.lineage.former().is_empty()
    }

    fn has_unkept_view(&self) -> bool {
        self.seen_as.is_some_and(|seen| seen != self.look)
    }

    /// Тот ли это проект и в том же ли файле он живёт.
    fn is(&self, own: &OwnPlace) -> bool {
        self.turn == own.turn && self.is_in(&own.file)
    }

    fn is_in(&self, file: &Arc<OwnFile>) -> bool {
        self.own
            .as_ref()
            .is_some_and(|own| Arc::ptr_eq(&own.file, file))
    }

    pub(super) fn tell_trouble(&self, host: &Host) {
        let trouble = self.own.as_ref().and_then(|own| own.file.trouble());
        if matches!(trouble, Some(FileTrouble::ChangedOutside { .. })) {
            // Чужое на месте файла — это и есть «нашей работы в нём нет», кто бы это ни увидел.
            host.work_left_its_file();
        }
        host.tell_file_trouble(trouble.map(reason_of));
    }
}

/// Чем станет запись: своим файлом или копией, и что при этом можно заменить.
struct Target {
    own: Own,
    kind: SaveTarget,
    consent: Consent,
}

impl Target {
    /// Диска не касается: куда ведёт выбранное имя, узнали, когда его выбирали.
    fn of(place: &Place, to: Destination, locks: &Locks) -> Result<Self, NotBegun> {
        let own = place.own.as_ref();
        let (spot, consent) = match to {
            Destination::OwnFile => {
                return Ok(Self {
                    own: own.ok_or(NotBegun::NoFile)?.clone(),
                    kind: SaveTarget::OwnFile,
                    consent: Consent::OwnWork,
                });
            }
            Destination::Replacing { spot, seen } => (spot, Consent::Seen(seen)),
            Destination::FreeFile(spot) => (spot, Consent::FreePlace),
        };
        let is_same = own.filter(|own| own.file.real() == spot.real());
        let consent = match consent {
            // В своём файле лежит своя же работа.
            Consent::FreePlace if is_same.is_some() => Consent::OwnWork,
            other => other,
        };
        let held = is_same.map(|own| &own.file);
        // Записать проект можно и прямо в копию с его работой.
        let mut copies = place.copies.iter().map(KeptCopy::file);
        let file = held.or_else(|| copies.find(|copy| copy.real() == spot.real()));
        let (path, real) = spot.into_parts();
        let file = file.cloned();
        let file = file.unwrap_or_else(|| Arc::new(OwnFile::at_real(real, locks)));
        Ok(Self {
            // У ещё не записанного проекта любой файл — свой.
            kind: match own {
                Some(_) if is_same.is_none() => SaveTarget::OtherFile,
                _ => SaveTarget::OwnFile,
            },
            own: Own { path, file },
            consent,
        })
    }
}
