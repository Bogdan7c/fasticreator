//! Файл открытого проекта: где он лежит, как на проект смотрели, когда записывали, и всё, что касается файла и документа сразу.
//!
//! Документ принадлежит сессии, а место файла — программе. Порознь их менять нельзя: взять место одного проекта и снимок
//! другого — значит записать второй поверх первого. Поэтому сменить проект, начать запись и принять её можно только отсюда, под
//! одним замком. Берут его раньше замка сессии и никогда не наоборот: ядро зовёт порты программы без своего замка.
//!
//! Можно ли писать в сам файл, решает [`OwnFile`]: диска он касается без этого замка.
use super::{
    copies::{KeptCopy, NotKept, Work},
    file::ProjectFile,
    has_nothing_to_lose,
    names::ChosenFile,
    places::SafePlaces,
    queue::{FileQueue, NewestSafe, SnapshotNumber, Turn},
    reason_of,
    saving::{Saving, StoreError, What, WholeSave},
};
use crate::{
    editor::{AutosaveScope, SaveTarget},
    engine::solids::folder_beside,
    model::{project::Project, window_view::WindowView},
    project_file::{
        AtomicProjectWriter, Consent, FilePrint, FileTrouble, LoadError, OwnFile, ProjectWriter,
    },
    saving::Autosaving,
    session::services::ahead::physics::known::KnownPhysics,
};
use kernel::{
    AutosaveStart, Cause, Host, Moment, Opened, Parting, ProjectTurn, Whole, WorkVersion, reasons,
};
use protocol::{Refusal, VariantId};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::{Duration, SystemTime},
};

/// Копия стоит указателя.
#[derive(Clone)]
pub struct ProjectHome(Arc<Home>);

struct Home {
    place: Mutex<Place>,
    /// По одному пути пишут по очереди.
    queue: FileQueue,
    writer: Arc<dyn ProjectWriter + Sync>,
    /// Пишет ли проект себя сам. По этому же выбору решают, трогать ли его файл в самом конце.
    autosaving: Mutex<Autosaving>,
    /// Куда класть работу, которой нет места в своём файле.
    safe_places: Mutex<SafePlaces>,
    /// Кому рассказать, что проект теперь живёт в другом файле.
    follower: OnceLock<Box<dyn Follower>>,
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
struct Place {
    /// `None` — у проекта ещё нет файла.
    own: Option<Own>,
    /// Копии, в которых лежит работа этого проекта: первой та, из которой его открыли. Каждая исчезнет, когда всё, что в ней есть, ляжет
    /// в свой файл.
    copies: Vec<KeptCopy>,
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
    /// Которым по счёту был выбор ветки, когда файл записали. Открытый проект начинает этот счёт с нуля.
    choices_in_file: u64,
    /// Как смотрит окно сейчас. `None` — окна нет.
    seen_as: Option<Look>,
    /// Который это проект по счёту.
    turn: ProjectTurn,
    /// Файл, в который нынешний проект пишут, пока запись не принята.
    claimed: Option<PathBuf>,
    newest_safe: NewestSafe,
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
    pub turn: ProjectTurn,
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
struct Own {
    /// Имя, под которым файл знает человек.
    path: PathBuf,
    file: Arc<OwnFile>,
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
}

/// До какого места дошла работа открытого проекта.
#[derive(Debug, Clone, Copy)]
pub struct Reached {
    /// Который это проект по счёту.
    turn: ProjectTurn,
    work: WorkVersion,
}

/// Место прочитанного файла и взгляд, записанный в нём.
#[derive(Debug)]
pub struct At {
    pub lives: Lives,
    pub look: Look,
    /// `None` — это не файл проекта, а копия спасённой работы.
    pub in_file: Option<Whole>,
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

/// Куда писать.
#[derive(Debug, Clone, Copy)]
pub enum Destination<'a> {
    /// Туда, где проект лежит сейчас. Место узнают вместе со снимком: заранее взятое могло стать чужим.
    OwnFile,
    /// Сюда, если здесь по-прежнему лежит `seen`: о замене этого спросили, и согласие получили.
    Replacing { path: &'a Path, seen: FilePrint },
    /// Сюда, если место свободно или файл и так свой.
    FreeFile(&'a Path),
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

fn whole<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    // Под этими замками лишь переставляют готовое: упавший поток оставил после себя целое.
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ProjectHome {
    /// `writer` пишет файл, когда его просит не окно: у окна исполнитель свой.
    pub fn written_by(writer: Arc<dyn ProjectWriter + Sync>) -> Self {
        let never = Autosaving {
            is_on: false,
            every: Duration::MAX,
        };
        Self(Arc::new(Home {
            place: Mutex::default(),
            queue: FileQueue::default(),
            writer,
            autosaving: Mutex::new(never),
            safe_places: Mutex::default(),
            follower: OnceLock::new(),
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

    /// Проект, каким он лежит в файле и какой он сейчас.
    pub(super) fn everything(&self, host: &Host) -> Everything {
        // Проект меняют под этим же замком.
        let place = whole(&self.0.place);
        let in_file = match &place.rewritten {
            Some(own) => InFileNow::Theirs(own.whole.clone()),
            None => place
                .in_file
                .clone()
                .map_or(InFileNow::Nothing, InFileNow::Ours),
        };
        Everything {
            turn: place.turn,
            in_file,
            now: host.work().0,
        }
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

    pub fn writer(&self) -> &dyn ProjectWriter {
        &*self.0.writer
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

    /// Копия, из которой только что открыли спасённую работу. `None` — у проекта обычная судьба.
    pub fn rescued_from(&self) -> Option<KeptCopy> {
        whole(&self.0.place).copies.first().cloned()
    }

    /// Берёт работу вместе со всем, что говорит, чья она. Порознь нельзя: проект успели бы сменить, и работа одного легла бы в копию другого.
    pub(super) fn take(&self, host: &Host) -> Taken {
        // Проект меняют под этим же замком.
        let place = whole(&self.0.place);
        Taken {
            work: host.work(),
            turn: place.turn,
            former: place.lives_at(),
            copies: place.copies.clone(),
            number: self.0.queue.next_number(),
            newest_safe: place.newest_safe.clone(),
        }
    }

    /// Кладёт работу в копию, где уже лежит прежняя работа того же проекта. `None` — писать туда больше нельзя: копия уже не его, или её
    /// прямо сейчас записывают своим файлом, и запись легла бы поверх. Легло туда уже более новое — эта работа в нём есть, и писать нечего.
    pub fn take_in(&self, copy: &KeptCopy, work: &Work) -> Option<Result<(), NotKept>> {
        let turn = self.0.queue.try_take(copy.file().real())?;
        if !whole(&self.0.place).has_copy(copy, work.turn) {
            return None;
        }
        if turn.has_newer_than(work.number) {
            return copy.is_in_place().then_some(Ok(()));
        }
        let taken = copy.take_in(work);
        if taken.is_ok() {
            turn.holds(work.number);
        }
        Some(taken)
    }

    /// Убирает копию проекта `turn`, если всё, что в ней есть, к мигу `saved` лежит в другом надёжном месте. `false` — помнить о ней ещё надо.
    ///
    /// Очередь у файла одна и у того, кто его пишет, и у того, кто убирает. Что он — всё ещё копия, а не дом проекта, смотрят, уже заняв её:
    /// начали писать в него проект раньше — это видно, начнут позже — подождут, пока его уберут, и заведут заново.
    fn clean_away(&self, copy: &KeptCopy, turn: ProjectTurn, saved: Moment) -> bool {
        let Some(_turn) = self.0.queue.try_take(copy.file().real()) else {
            return false;
        };
        let is_copy = whole(&self.0.place).has_copy(copy, turn);
        is_copy && copy.is_not_needed(saved)
    }

    /// Работа проекта `turn` легла ещё и в эту копию.
    pub fn is_kept_in(&self, copy: KeptCopy, turn: ProjectTurn) {
        let mut place = whole(&self.0.place);
        if place.turn == turn {
            place.copies.push(copy);
            return;
        }
        drop(place);
        // С тем проектом человек уже расстался.
        copy.leave();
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

    /// Вся работа до места `reached` лежит в своём файле. Копии, в которых новее нет ничего, убирают.
    pub fn is_safe_in_file(&self, reached: Reached) {
        let choices = whole(&self.0.place).choices_in_file;
        let saved = Moment {
            work: reached.work,
            choices,
        };
        self.is_safe(reached.turn, saved, |_| true);
    }

    /// То же, а лежит она в копии `kept`: остаётся одна эта.
    pub fn is_safe_in_copy(&self, work: &Work, kept: &KeptCopy) {
        self.is_safe(work.turn, work.at, |copy| !copy.is_same(kept));
    }

    /// Копии другого проекта не трогают: пока один берегли, открыть могли и другой, и сбережённое — не о нём.
    fn is_safe(&self, turn: ProjectTurn, saved: Moment, is_spare: impl Fn(&KeptCopy) -> bool) {
        let copies = {
            let place = whole(&self.0.place);
            if place.turn != turn {
                return;
            }
            place.copies.clone()
        };
        let done = copies.into_iter().filter(is_spare);
        self.forget_copies(done.filter(|copy| self.clean_away(copy, turn, saved)), turn);
    }

    /// Эта копия больше не проекта, а человека: вместе с проектом её не приберут и известной ему не сочтут.
    pub(super) fn forgets(&self, copy: &KeptCopy) {
        whole(&self.0.place).copies.retain(|own| !own.is_same(copy));
    }

    /// Копии своё отслужили. Диска к этому мигу уже не касаются.
    fn forget_copies(&self, done: impl Iterator<Item = KeptCopy>, turn: ProjectTurn) {
        let done: Vec<_> = done.collect();
        let mut place = whole(&self.0.place);
        if place.turn == turn {
            let is_needed = |copy: &KeptCopy| !done.iter().any(|done| done.is_same(copy));
            place.copies.retain(is_needed);
        }
    }

    /// Файл, с которым проект связывает человек: свой, выбранный для первой записи или тот, где жила спасённая работа.
    pub fn lives_at(&self) -> Option<PathBuf> {
        whole(&self.0.place).lives_at()
    }

    /// Человек расстаётся с проектом, не записав его. Копии с его работой остаются лежать.
    pub fn part_with_copies(&self) {
        let copies = std::mem::take(&mut whole(&self.0.place).copies);
        copies.iter().for_each(KeptCopy::leave);
    }

    /// Место, выбранное ещё не записанному проекту.
    pub fn chosen(&self) -> Option<ChosenFile> {
        whole(&self.0.place).chosen.clone()
    }

    /// Человек выбрал место. Пока проект туда не лёг, своим оно не становится.
    pub fn choose(&self, chosen: ChosenFile) {
        let mut place = whole(&self.0.place);
        if place.own.is_none() {
            place.chosen = Some(chosen);
        }
    }

    /// Файлы, которые держит программа: свой у проекта и копии с его работой.
    fn held_files(&self) -> Vec<Arc<OwnFile>> {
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
    pub fn read(&self, path: PathBuf) -> Result<ProjectFile, LoadError> {
        let held = self.held_files();
        let now_open = held.iter().find(|file| file.is_at(&path));
        // Копию прямо сейчас могут убирать: дожидаются, чем это кончится. А прочли раньше — убирать её уже не станут.
        let is_copy = |file: &Arc<OwnFile>| {
            let place = whole(&self.0.place);
            place
                .copies
                .iter()
                .any(|copy| Arc::ptr_eq(copy.file(), file))
        };
        let copy = now_open.filter(|file| is_copy(file));
        let _turn = copy.map(|file| self.take_turn(file.real()));
        ProjectFile::read(path, now_open.map(|file| &**file))
    }

    /// С какого файла сессия начнёт. Документ этого файла ей отдадут при рождении: пока её нет, разойтись им не с чем.
    pub fn begin_at(&self, at: At) {
        *whole(&self.0.place) = Place::of(at);
        self.tell_opened();
    }

    /// Открывает другой проект. Не открылся — не изменилось ничего: ни документ, ни место.
    pub fn replace(&self, host: &Host, next: Next, parting: Parting) -> Result<(), Refusal> {
        let (opened, at) = match next {
            Next::File(file) => {
                let (opened, at) = file.split();
                (opened, Some(at))
            }
            Next::New(document) => (Opened::new(*document), None),
        };
        let next = at.map(Place::of).unwrap_or_default();
        let former = {
            let mut place = whole(&self.0.place);
            host.open_losing(opened, parting)?;
            let turn = host.project_turn();
            let former = std::mem::replace(&mut *place, Place { turn, ..next });
            place.tell_trouble(host);
            former
        };
        // Диска под замком не касаются. Прежний файл отпускают сразу, даже если его ещё допишут: ждать его могут уже сейчас.
        if let Some(own) = former.own {
            own.file.let_go();
        }
        former.copies.iter().for_each(KeptCopy::leave);
        self.tell_opened();
        Ok(())
    }

    /// Программа закрывается: файл отпускают, и другое окно сможет в него писать.
    pub fn let_go(&self) {
        self.held_files().iter().for_each(|held| held.let_go());
    }

    /// Рассказывает клиентам, что в файл не записать. Сессия узнаёт об этом сама, кроме одного раза: когда родилась позже файла.
    pub fn tell_trouble(&self, host: &Host) {
        whole(&self.0.place).tell_trouble(host);
    }

    /// Смотрит, не прошла ли беда с файлом. Не было её — диска не касается.
    pub(super) fn look_again(&self, host: &Host) -> Option<FileTrouble> {
        let own = self.own_file()?;
        own.trouble()?;
        let trouble = {
            let _turn = self.take_turn(own.real());
            own.look_again()
        };
        self.tell_trouble(host);
        trouble
    }

    /// Начинает запись: снимок, место и проект, которому они принадлежат, берутся вместе. `about` — проект, о котором просили: согласие
    /// занять место давали ему, и другой туда не пишут. `view` — как на проект смотрят; `None` — просит не окно, и в файле остаётся прежний
    /// взгляд.
    pub fn begin_save(
        &self,
        host: &Host,
        to: Destination<'_>,
        about: ProjectTurn,
        view: Option<WindowView>,
        cause: Cause,
    ) -> Result<Saving, NotBegun> {
        loop {
            let (own, copies) = {
                let place = self.place_of(about)?;
                (place.own.clone(), place.copies.clone())
            };
            // Файлы сличают без замка: диск бывает и медленным. Место за это время сменилось — сличают заново.
            let target = Target::of(own.as_ref(), &copies, to)?;
            // Физика за проектом едет уже после записи. Закроют программу раньше — о прежнем месте напомнит сам файл.
            let leaves = own
                .as_ref()
                .filter(|own| !Arc::ptr_eq(&own.file, &target.own.file));
            let leaves = leaves.filter(|own| folder_beside(&own.path).is_dir());
            let leaves = leaves.map(|own| own.path.clone());
            let mut place = self.place_of(about)?;
            if !place.is_at_home(own.as_ref()) {
                continue;
            }
            let begin = host.begin_save(target.kind, cause).ok_or(NotBegun::Busy)?;
            place.claimed = Some(target.own.file.real().to_owned());
            let view = view.unwrap_or(place.look.window);
            let mut physics_left_at = place.physics_left_at.clone();
            physics_left_at.extend(leaves);
            let what = What::Project(WholeSave::new(begin, view, physics_left_at));
            // Место ещё под замком: чей снимок взяли позже, у того и номер больше.
            return Ok(self.saving(about, target.own, target.consent, what));
        }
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
                What::Project(WholeSave::new(begin, view, place.physics_left_at.clone()))
            }
            AutosaveStart::Counter(begin) => What::Counter(begin),
        };
        Some(self.saving(place.turn, own, Consent::OwnWork, what))
    }

    fn saving(&self, turn: ProjectTurn, own: Own, consent: Consent, what: What) -> Saving {
        Saving {
            home: self.clone(),
            turn,
            number: self.0.queue.next_number(),
            path: own.path,
            file: own.file,
            consent,
            what,
        }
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
        let (mut former, mut kept) = (None, None);
        let mut moved_in = Vec::new();
        if let What::Project(own) = &saving.what {
            let begin = &own.begin;
            place.claimed = None;
            // Место занято не нами: повтор туда же ничего не изменит, и в следующий раз о месте спросят снова.
            let is_taken =
                matches!(stored, Err(StoreError::NotStored(why)) if why.is_place_taken());
            let chosen = place.chosen.take();
            // Согласие заменить то, что там лежало, было на одну попытку: пока диск чинят, туда могли положить чужое.
            place.chosen = chosen
                .filter(|_| stored.is_err() && !is_taken)
                .map(ChosenFile::once_tried);
            if stored.is_ok() {
                // Записали прямо в копию: домом она становится под тем же замком, под которым перестаёт быть копией.
                let is_home_now = |copy: &mut KeptCopy| copy.file().real() == saving.file.real();
                moved_in = place.copies.extract_if(.., is_home_now).collect();
                kept = Some((begin.at, place.copies.clone()));
                place.newest_safe.reach(saving.number);
                place.choices_in_file = begin.at.choices;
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
                place.physics_left_at.clone_from(&own.physics_left_at);
            }
        }
        match stored {
            Err(StoreError::NotStored(why))
                if place.is_in(&saving.file) && !saving.is_counter() =>
            {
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
        let Some((saved, copies)) = kept else {
            return true;
        };
        // Работа всех веток легла в свой файл. Копия, в которой за это время появилось что-то новее, остаётся.
        let is_done = |copy: &KeptCopy| self.clean_away(copy, saving.turn, saved);
        self.forget_copies(copies.into_iter().filter(is_done), saving.turn);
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

    /// Ждёт, пока файл освободят, и занимает его.
    pub(super) fn take_turn(&self, real: &Path) -> Turn<'_> {
        self.0.queue.take(real)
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
            own,
            copies,
            look: at.look,
            in_file: at.in_file,
            physics_left_at: at.physics_left_at,
            ..Self::default()
        }
    }

    fn lives_at(&self) -> Option<PathBuf> {
        let own = self.own.as_ref().map(|own| own.path.clone());
        let chosen = || Some(self.chosen.as_ref()?.path().to_owned());
        let former = || Some(self.copies.first()?.former()?.to_owned());
        own.or_else(chosen).or_else(former)
    }

    /// Копия ли это проекта `turn`. Файл, где проект живёт или куда его прямо сейчас пишут, копией не считается никогда.
    fn has_copy(&self, copy: &KeptCopy, turn: ProjectTurn) -> bool {
        let real = copy.file().real();
        let own = self.own.as_ref().map(|own| own.file.real());
        let mut homes = [own, self.claimed.as_deref()].into_iter().flatten();
        self.turn == turn
            && !homes.any(|home| home == real)
            && self.copies.iter().any(|known| known.is_same(copy))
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

    /// Там ли проект, где его видели.
    fn is_at_home(&self, seen: Option<&Own>) -> bool {
        match seen {
            Some(seen) => self.is_in(&seen.file),
            None => self.own.is_none(),
        }
    }

    fn tell_trouble(&self, host: &Host) {
        let trouble = self.own.as_ref().and_then(|own| own.file.trouble());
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
    /// `copies` — копии с работой этого проекта: записать его можно и прямо в такую.
    fn of(own: Option<&Own>, copies: &[KeptCopy], to: Destination<'_>) -> Result<Self, NotBegun> {
        let (path, consent) = match to {
            Destination::OwnFile => {
                return Ok(Self {
                    own: own.ok_or(NotBegun::NoFile)?.clone(),
                    kind: SaveTarget::OwnFile,
                    consent: Consent::OwnWork,
                });
            }
            Destination::Replacing { path, seen } => (path, Consent::Seen(seen)),
            Destination::FreeFile(path) => (path, Consent::FreePlace),
        };
        let is_same = own.filter(|own| own.file.is_at(path));
        let consent = match consent {
            // В своём файле лежит своя же работа.
            Consent::FreePlace if is_same.is_some() => Consent::OwnWork,
            other => other,
        };
        let held = is_same.map(|own| &own.file);
        let mut copies = copies.iter().map(KeptCopy::file);
        let file = held.or_else(|| copies.find(|copy| copy.is_at(path)));
        let file = file.cloned();
        let file = file.unwrap_or_else(|| Arc::new(OwnFile::at(path)));
        Ok(Self {
            // У ещё не записанного проекта любой файл — свой.
            kind: match own {
                Some(_) if is_same.is_none() => SaveTarget::OtherFile,
                _ => SaveTarget::OwnFile,
            },
            own: Own {
                path: path.to_owned(),
                file,
            },
            consent,
        })
    }
}
