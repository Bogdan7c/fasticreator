//! Жизнь файла проекта наугад: человек, чужая программа, система и диск делают что угодно и в любом порядке, а работа не пропадает.
//!
//! Отдельные проверки помнят случаи, которые кто-то уже придумал. Здесь случаи придумывает кость, а судит простая модель ([`Ledger`]): какая
//! работа где лежит. Утверждений три:
//!
//! - ни одна подтверждённая правка не исчезла из всех мест сразу;
//! - следующий запуск предложит всё, что не сохранили и от чего не отказались, первой — последнюю работу, и ничего лишнего;
//! - вышел срок страховочной копии — работа на диске, если на нём есть хоть одно место, куда её положить. Поэтому убитая программа теряет не больше,
//!   чем наработано с последнего срока.
//!
//! Окон бывает и два: человек пересаживается из одного в другое, а диск, папки и файлы у них общие.
//!
//! Последовательность задаёт номер, поэтому найденная ошибка повторяется. Больше прогонов:
//! `FASTICREATOR_RANDOM_FILES=2000 cargo test any_life`, один номер — `FASTICREATOR_RANDOM_FILES_FROM=17 FASTICREATOR_RANDOM_FILES=1`.
mod acts;
mod copies_disk;
mod days;
mod ledger;
mod seats;
mod slow;

use super::{foreign::last_event, *};
use crate::{
    app::{
        Farewell, UnsavedAnswer, random_edits_tests::Dice, variant_panel_tests::neighbour_within,
    },
    model::project::Project,
    project_file::{FilePrint, FileTrouble, OwnFile, WriteError},
    session::project::SafePlaces,
    ui::confirm::CopyAnswer,
};
use acts::{ACTS, WHILE_ASKED, person_edits, system_ends};
use copies_disk::CopiesDisk;
use days::Clock;
use kernel::{Link, ProjectTurn, Session};
use ledger::{Found, Late, Ledger, Line, Work};
use protocol::{Action, OperationId, Refusal, Request, RequestId, ServerMessage, Value};
use serde_json::json;
use std::{
    collections::BTreeSet,
    os::unix::fs::PermissionsExt as _,
    path::Path,
    sync::{Arc, Condvar, Mutex},
    time::Instant,
};

/// Столько жизней проживают, если не просили больше.
const LIVES: u64 = 25;
const STEPS: usize = 40;
/// Столько раз ждут, пока диск занят чужими сборками, прежде чем решить, что дело не кончится никогда.
const SETTLES_IN: usize = 20;
/// Дольше этого запись не держат: проверка обязана упасть, а не зависнуть.
const HELD_AT_MOST: Duration = Duration::from_secs(60);
/// Столько просьба программы ждёт зависшего диска: за это время в окне проходят десятки кадров.
const PROGRAM_IS_HELD_FOR: Duration = Duration::from_millis(30);

/// Диск под файлом проекта: его ломают и заставляют ждать.
#[derive(Clone, Default)]
struct Disk(Arc<(Mutex<State>, Condvar)>);

#[derive(Clone, Copy, Default)]
struct State {
    is_broken: bool,
    is_held: bool,
}

impl Disk {
    fn now(&self) -> State {
        *self.0.0.lock().unwrap()
    }

    fn becomes(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.0.0.lock().unwrap());
        self.0.1.notify_all();
    }
}

impl ProjectWriter for Disk {
    fn write(&self, path: &Path, bytes: &[u8], over: Over) -> Result<SystemTime, WriteError> {
        let (state, changed) = &*self.0;
        let waited =
            changed.wait_timeout_while(state.lock().unwrap(), HELD_AT_MOST, |now| now.is_held);
        let is_broken = waited.unwrap().0.is_broken;
        if is_broken {
            return Err(WriteError::Write {
                path: path.to_owned(),
                kind: std::io::ErrorKind::StorageFull,
            });
        }
        AtomicProjectWriter::new().write(path, bytes, over)
    }
}

/// Что человек выберет в следующем диалоге.
#[derive(Clone, Default)]
struct Hand(Arc<Mutex<Option<PathBuf>>>);

impl FilePicker for Hand {
    fn pick_project_to_open(&self) -> Option<PathBuf> {
        None
    }
    fn pick_project_to_save(&self, _: &Path) -> Option<PathBuf> {
        self.0.lock().unwrap().clone()
    }
    fn pick_media_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn pick_lut_file(&self) -> Option<PathBuf> {
        None
    }
    fn pick_font_file(&self) -> Option<PathBuf> {
        None
    }
    fn pick_video_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
    fn pick_subtitles_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
}

/// Временная папка, общая для всех программ.
const SHARED: &str = "shared";

const FILES: [&str; 3] = [
    "one/film.fcreator",
    "one/trip.fcreator",
    "two/film.fcreator",
];

/// Почему работу больше не надо предлагать.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Settled {
    Saved,
    Discarded,
}

struct Life {
    dice: Dice,
    has_more_places: bool,
    folder: TempDir,
    disk: Disk,
    hand: Hand,
    app: EditorApp,
    neighbour: (Session, Link),
    context: Context,
    ledger: Ledger,
    /// Работа, которая сейчас открыта.
    open: Work,
    turn: ProjectTurn,
    /// Куда человек просил записать, если проект ещё не там.
    aimed: Option<PathBuf>,
    /// Человек велел записать и сделать дальше: согласие на всё, что выйдет до тех пор.
    is_saving_everything: bool,
    line: Line,
    /// Диск под копиями этого окна и места, куда они ложатся.
    copies: CopiesDisk,
    places: SafePlaces,
    /// Работа, которую класть пробовали, а диск не ответил. Проснётся он — она может и лечь.
    late: Vec<Late>,
    /// Файл проекта, каким он был в прошлый раз: поменялся — значит, записали.
    written: Option<FilePrint>,
    /// Второе окно. Пока за ним не сидят, оно живёт, но не делает ничего.
    other: Option<Box<seats::Seat>>,
    /// Проект, который держит открытым другой редактор.
    elsewhere: Option<OwnFile>,
    /// Часы всех окон.
    clock: Clock,
    /// Сколько раз редактор запускали с тех пор, как часы перевели. Первый такой запуск ничего убирать не вправе: возможно, они врут.
    launches_since_the_change: u32,
    /// Копии, поверх которых человек сохранил проект: теперь это его файлы.
    saved_over: BTreeSet<PathBuf>,
    /// Правки ставят то, чего раньше не было.
    unique: u32,
    told: Vec<String>,
}

fn work_of(document: &Project) -> Work {
    let marks = document.markers().iter();
    Work {
        width: document.settings().frame_size().width(),
        marks: marks.map(|marker| marker.at().ticks()).collect(),
    }
}

/// Можно ли в эту папку писать. Её ещё нет — заведут.
fn is_open(folder: &Path) -> bool {
    fs::metadata(folder).map_or(true, |known| known.permissions().mode() & 0o200 != 0)
}

/// Работа, которая открыта. Увиденное окном отстаёт от подтверждённого, а беречь надо подтверждённое.
fn open_in(app: &EditorApp) -> Work {
    work_of(app.controller.stored_document())
}

fn window(folder: &TempDir, places: &SafePlaces, disk: &Disk, hand: &Hand) -> EditorApp {
    let mut app = app_with_files(None, None, Box::new(disk.clone()));
    app.save.use_picker(Box::new(hand.clone()));
    // Все эти проекты среди недавних: рядом с ними и ищут.
    for name in FILES {
        app.workspace.remember_project(&folder.file(name));
    }
    app.keep_copies_in(places.clone());
    app
}

impl Life {
    fn born(number: u64) -> Self {
        let folder = TempDir::new("any-life");
        for inside in ["one", "two", "own", SHARED] {
            fs::create_dir(folder.file(inside)).unwrap();
        }
        let mut dice = Dice::of(number + 7_300_000);
        let has_more_places = dice.roll(2) == 0;
        let (disk, hand) = (Disk::default(), Hand::default());
        let clock = Clock::default();
        let (copies, places) = CopiesDisk::under(&folder, has_more_places, &clock);
        let mut app = window(&folder, &places, &disk, &hand);
        let neighbour = neighbour_within(&mut app, &[folder.path()]);
        let open = open_in(&app);
        let mut ledger = Ledger::default();
        let mut life = Self {
            line: ledger.line_of(None),
            copies,
            places,
            late: Vec::new(),
            written: None,
            other: None,
            dice,
            has_more_places,
            folder,
            disk,
            hand,
            turn: app.controller.project_turn(),
            app,
            neighbour,
            context: Context::default(),
            ledger,
            open,
            aimed: None,
            is_saving_everything: false,
            elsewhere: None,
            clock,
            launches_since_the_change: 0,
            saved_over: BTreeSet::new(),
            unique: 0,
            told: Vec::new(),
        };
        life.ledger.is_blank(life.open.clone());
        life
    }

    fn file(&mut self) -> PathBuf {
        let name = self.dice.pick(&FILES);
        self.folder.file(name)
    }

    /// Папки, где кроме копий ничего не держат.
    fn folders_of_copies(&self) -> Vec<PathBuf> {
        let shared = fs::read_dir(self.folder.file(SHARED)).unwrap();
        let shared = shared.map(|ours| ours.unwrap().path().join("Unsaved projects"));
        let own = self.folder.file("own/Unsaved projects");
        std::iter::once(own).chain(shared).collect()
    }

    fn found(&self) -> Vec<Found> {
        let folders = ["one", "two"].map(|name| (self.folder.file(name), false));
        let copies = self.folders_of_copies().into_iter();
        let folders = folders
            .into_iter()
            .chain(copies.map(|folder| (folder, true)));
        let mut found = Vec::new();
        for (folder, is_kept_here) in folders {
            let Ok(entries) = fs::read_dir(folder) else {
                continue;
            };
            for path in entries.map(|entry| entry.unwrap().path()) {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if name.starts_with('.') || !name.ends_with(".fcreator") {
                    continue;
                }
                let Ok(loaded) = load_document(&path) else {
                    continue;
                };
                found.push(Found {
                    is_copy: (is_kept_here || name.contains("(unsaved copy)"))
                        && !self.saved_over.contains(&path),
                    work: work_of(&loaded.document),
                    path,
                });
            }
        }
        found
    }

    fn work_at(&self, path: &Path) -> Option<Work> {
        let loaded = load_document(path).ok()?;
        Some(work_of(&loaded.document))
    }

    /// То, что лежит здесь, разрешили заменить или заменили без нас.
    fn gives_up(&mut self, path: &Path) {
        if let Some(work) = self.work_at(path) {
            self.ledger.is_given_up(&work);
        }
    }

    /// Заменить согласились то, о чём спросили, и только там, где проект живёт или куда его записывают. Переехал — прежнее место уже не его.
    fn agrees_to_replace(&mut self) {
        let Some((FileTrouble::ChangedOutside { found }, _)) = self.app.save.stuck() else {
            return;
        };
        let own = self.app.controller.home().path();
        let places: Vec<_> = own.into_iter().chain(self.aimed.clone()).collect();
        for path in places {
            if FilePrint::on_disk(&path).ok().flatten() == Some(found) {
                self.gives_up(&path);
            }
        }
    }

    /// Дожидается, пока всё начатое кончится. Диск держат — ждать нечего, и делают то, что можно без него.
    fn settle(&mut self) {
        // Настоящее окно о перемене слышит от ядра, а здесь о том, что программа уже записала, надо посмотреть.
        self.app.controller.look();
        if self.disk.now().is_held {
            (0..3).for_each(|_| self.app.pump_save());
        } else {
            // Диск отвечает всем сразу: и окну, за которым сейчас не сидят.
            let other = self.other.as_mut().map(|other| &mut other.app);
            let mut apps = std::iter::once(&mut self.app).chain(other);
            let is_over = apps.all(|app| {
                let is_over = (0..SETTLES_IN).any(|_| settles(app));
                app.controller.home().wait_until_tidy();
                is_over
            });
            if !is_over {
                let sight = self.sight();
                panic!(
                    "дело не кончается: {sight}\nчто было:\n{}",
                    self.told.join("\n")
                );
            }
        }
        self.app.controller.home().wait_until_tidy();
    }

    /// Правка или отмена: открытая работа стала другой.
    fn has_edited(&mut self) {
        let now = open_in(&self.app);
        if now != self.open {
            self.ledger.grows(&self.open, &now);
            self.open = now;
        }
    }

    fn fails(&self, why: &str, disk: &[Found]) -> ! {
        panic!(
            "{why}\nна диске: {disk:#?}\nчто было:\n{}",
            self.told.join("\n")
        )
    }

    fn check(&mut self) {
        self.saved_over.retain(|path| path.exists());
        self.settle();
        self.app.controller.look();
        let turn = self.app.controller.project_turn();
        self.follow_consents();
        let disk = self.found();
        let mut verdict = Ok(());
        if turn != self.turn {
            verdict = self.follow_the_project(&disk);
        } else if open_in(&self.app) != self.open {
            verdict = Err("открытая работа изменилась сама".to_owned());
        }
        // Файл меняют одним движением: смотреть на него можно и посреди записи.
        let other = self.other.as_ref().map(|other| &other.open);
        let open: Vec<_> = std::iter::once(&self.open).chain(other).collect();
        verdict = verdict.and_then(|()| {
            let may_expire = self.launches_since_the_change > 1;
            self.ledger.check_disk(&disk, &open, may_expire)
        });
        if !self.disk.now().is_held {
            self.follow_the_file();
            // Соседнее окно с проектом уже рассталось, а проверят это, когда за него сядут.
            if !self.other.as_ref().is_some_and(|other| other.has_parted()) {
                self.ledger.forget_consents();
            }
            self.is_saving_everything &= self.app.save.is_waiting();
        }
        if let Err(why) = verdict {
            self.fails(&why, &disk);
        }
        if self.aimed == self.app.controller.home().path() {
            self.aimed = None;
        }
    }

    /// Проект сменили.
    fn follow_the_project(&mut self, disk: &[Found]) -> Result<(), String> {
        let verdict = self.ledger.check_parted(&self.open, disk);
        self.has_parted();
        self.turn = self.app.controller.project_turn();
        self.has_opened(disk);
        verdict
    }

    /// С проектом расстались. Отложили его копией — её должны предложить, а иначе он в файле или человек от него отказался.
    fn has_parted(&mut self) {
        if !self.app.controller.home().was_put_aside() {
            self.is_settled(Settled::Discarded);
            return;
        }
        self.ledger.owes(self.line, &self.open);
        let found = self.found();
        let mut files = found.iter().filter(|found| !found.is_copy);
        if files.any(|file| file.work == self.open) {
            // Пока её откладывали, диск ответил и дописал файл. Вся она и там: спросить о копии могут, а обязаны уже не её.
            self.ledger.may_be_asked_again(self.line);
            self.ledger.is_settled(self.line);
        }
    }

    fn has_opened(&mut self, disk: &[Found]) {
        self.open = open_in(&self.app);
        self.ledger.is_open(&self.open);
        let is_rescued = self.app.controller.home().rescued_from().is_some();
        self.line = self.ledger.line_of(is_rescued.then_some(&self.open));
        if is_rescued {
            // Копию открыли, но проект так и не сохранили: она по-прежнему последнее, что есть.
            self.ledger.owes(self.line, &self.open);
            let is_it = |found: &&Found| found.is_copy && found.work == self.open;
            if let Some(copy) = disk.iter().find(is_it) {
                self.ledger.is_rescued(copy);
            }
        }
        self.aimed = None;
        self.is_saving_everything = false;
        self.written = self.own_print();
    }

    /// Предлагать эту работу больше незачем: она в файле, или от неё отказались. Личная папка закрыта — копию не убрать и записку о ней не переписать.
    /// От работы отказались — об этом помнят в другом месте, если оно есть. А сохранили — копия молчит, пока в файле и правда эта работа: сотрут её
    /// оттуда другие, и копия снова последнее, что есть.
    fn is_settled(&mut self, how: Settled) {
        let is_remembered = match how {
            Settled::Saved => self.is_own_open(),
            Settled::Discarded => self.is_own_open() || self.has_more_places,
        };
        if !is_remembered {
            self.ledger.may_be_asked_again(self.line);
        }
        if how == Settled::Discarded {
            self.ledger.is_declined(self.line);
        }
        self.ledger.is_settled(self.line);
    }

    fn is_own_open(&self) -> bool {
        let own = ["own", "own/Unsaved projects"];
        own.iter().all(|name| is_open(&self.folder.file(name)))
    }

    fn own_print(&self) -> Option<FilePrint> {
        let own = self.app.controller.home().path()?;
        FilePrint::on_disk(&own).ok().flatten()
    }

    /// Записали ли проект в его файл. Записали — копии этой работы больше не нужны никому.
    fn follow_the_file(&mut self) {
        let now = self.own_print();
        let own = self.app.controller.home().path();
        let has_work = self
            .app
            .controller
            .home()
            .has_work(self.app.controller.host());
        let saved = own.and_then(|own| self.work_at(&own));
        let is_it = saved.as_ref() == Some(&self.open) && !has_work;
        if now != self.written
            && let Some(saved) = saved
        {
            match self.ledger.is_in_the_file(self.line, &saved) {
                Some(true) => self.is_settled(Settled::Saved),
                Some(false) if is_it => self.is_settled(Settled::Saved),
                Some(false) => {}
                None => {
                    self.ledger.may_be_asked_again(self.line);
                    self.ledger.is_settled(self.line);
                }
            }
        }
        self.written = now;
    }

    fn follow_consents(&mut self) {
        if self.is_saving_everything || self.app.save.autosave_enabled() {
            self.ledger.is_asked_to_save(&self.open);
        }
    }

    /// Окно закрыто: работа, с которой оно ушло, цела или отпущена. Человек запускает редактор снова.
    fn begins_again(&mut self) {
        // Вместе с программой кончаются и те её потоки, которые ещё ждали диска.
        self.copies.dies();
        self.places.wait_for_late_copies();
        self.late.clear();
        let disk = self.found();
        if let Err(why) = self.ledger.check_parted(&self.open, &disk) {
            self.fails(&why, &disk);
        }
        // Ушедшая программа не держит ничего.
        self.app.controller.home().wait_until_tidy();
        self.app.controller.home().let_go();
        self.app.controller.home().wait_until_tidy();
        self.launches();
    }

    /// Запускает редактор и смотрит, что он предлагает.
    fn launches(&mut self) {
        (self.copies, self.places) =
            CopiesDisk::under(&self.folder, self.has_more_places, &self.clock);
        match self.dice.roll(4) {
            0 => self.launches_beside_a_sleeping_folder(),
            _ => self.app = window(&self.folder, &self.places, &self.disk, &self.hand),
        }
        self.launches_since_the_change += 1;
        self.neighbour = neighbour_within(&mut self.app, &[self.folder.path()]);
        self.context = Context::default();
        self.open = open_in(&self.app);
        self.ledger.is_open(&self.open);
        self.turn = self.app.controller.project_turn();
        self.line = self.ledger.line_of(None);
        self.written = None;
        self.aimed = None;
        self.is_saving_everything = false;
        assert!(!self.app.left_over.is_searching(), "места молчат");
        let offered = self.app.left_over.to_be_offered();
        let works: Vec<_> = offered
            .iter()
            .map(|copy| self.work_at(copy).unwrap())
            .collect();
        let held = self.other.as_ref().map(|other| other.line);
        if let Some(held) = held
            && !self.is_own_open()
        {
            // В закрытой папке нет и замков: о том, что с копией сидят в соседнем окне, узнать не от кого.
            self.ledger.may_be_asked_again(held);
        }
        if let Err(why) = self.ledger.check_offered(&works, held) {
            self.fails(&format!("{why}\nпредложили {offered:?}"), &self.found());
        }
        if self.dice.roll(3) > 0 {
            self.app.answer_copy_question(CopyAnswer::Open);
            self.told.push("  открывает найденную копию".to_owned());
        }
    }

    /// Лежит ли вся работа там, где ей место. Тогда копии прибраны; а нет у проекта файла — то, что уже лежало, лежит.
    fn needs_no_copies(&mut self) -> bool {
        let home = self.app.controller.home();
        let has_work = home.has_work(self.app.controller.host());
        if let Some(own) = home.path().filter(|_| !has_work) {
            if self.work_at(&own).as_ref() != Some(&self.open) {
                // В файле уже чужое, и копия — последнее, что есть: о ней спросят.
                self.ledger.may_be_asked_again(self.line);
            }
            self.is_settled(Settled::Saved);
        }
        !has_work
    }

    /// Сберегли ли открытую работу, как обещали: место для неё было, а значит, она на диске.
    fn is_kept_aside(&mut self, when: &str) {
        if self.needs_no_copies() {
            return;
        }
        let disk = self.found();
        let is_there = disk
            .iter()
            .any(|found| found.is_copy && found.work == self.open);
        match is_there {
            true => self.ledger.owes(self.line, &self.open),
            false if self.has_room_for_copies() => {
                self.fails(&format!("{when}, место есть, а копии нет"), &disk);
            }
            false => self.told.push("  положить некуда".to_owned()),
        }
        if self.copies.is_held() {
            self.late.push(self.ledger.is_late(self.line, &self.open));
        }
    }

    /// Есть ли куда положить копию: личная папка или папка самого проекта.
    fn has_room_for_copies(&self) -> bool {
        let in_own = self.is_own_open();
        let former = self.app.controller.home().lives_at();
        let beside = former
            .as_deref()
            .and_then(Path::parent)
            .is_some_and(is_open);
        in_own && !self.copies.is_held() || beside || self.has_more_places
    }

    /// Прошлый запуск оставил копию, и нынешний начинают с неё.
    fn begins_with_rescued_work(&mut self) {
        self.told.push("работу спасли в прошлый раз".to_owned());
        person_edits(self);
        system_ends(self);
        self.app.answer_copy_question(CopyAnswer::Open);
        self.check();
        if self.dice.roll(2) == 0 {
            // Спасённую ещё не трогали, и она одна такая: медленная запись опаснее всего здесь.
            slow::edits_while_saving(self);
            self.check();
        }
    }

    fn step(&mut self) {
        let is_asked = self.app.save.question().is_some() || self.app.save.stuck().is_some();
        let act = match is_asked && self.dice.roll(3) > 0 {
            true => self.dice.pick(&WHILE_ASKED),
            false => self.dice.pick(&ACTS),
        };
        self.told.push(format!("{} — при {}", act.0, self.sight()));
        (act.1)(self);
        self.follow_consents();
        self.app.pump_save();
        if self.app.follow_close_approval(&self.context) {
            self.told.push("  окно закрылось".to_owned());
            if self.app.controller.project_turn() != self.turn {
                // Закрылось оно уже с другим проектом: прежний сменили в этот же миг.
                let disk = self.found();
                if let Err(why) = self.follow_the_project(&disk) {
                    self.fails(&why, &disk);
                }
            }
            // Сохранил человек или отказался — предлагать больше нечего.
            self.is_settled(Settled::Discarded);
            self.begins_again();
        }
        self.check();
    }

    fn sight(&self) -> String {
        let state = self.disk.now();
        format!(
            "{:?} {:?}, файл {:?}, вопрос {:?}, беда {:?}, диск {}{}{}, автосохранение {}",
            self.line,
            self.app.controller.save_state(),
            self.app.save.location().and_then(Path::file_name),
            self.app.save.question(),
            self.app.save.stuck().map(|(trouble, _)| trouble),
            if state.is_held { "ждёт " } else { "" },
            if state.is_broken {
                "сломан"
            } else {
                "цел"
            },
            if self.copies.is_held() {
                ", под копиями завис"
            } else {
                ""
            },
            self.app.save.autosave_enabled(),
        )
    }

    /// Просьба чужой программы. Пока она ждёт, окно живёт своей жизнью, а человек иногда ещё и правит. Ответ — исполнили ли её.
    fn program(&mut self, action: &str, input: Value) -> Result<Value, Refusal> {
        self.unique += 1;
        self.told.push(format!("  {action} {input}"));
        let (session, link) = (self.neighbour.0.clone(), self.neighbour.1);
        let request = Request::Act(Action {
            operation: OperationId::new(format!("life-{}", self.unique)).unwrap(),
            seen: Some(last_event((&session, link))),
            action: action.to_owned(),
            input,
        });
        let asking = std::thread::spawn(move || session.handle(link, RequestId(1), request));
        if self.dice.roll(3) == 0 {
            // Просили о работе, какой она будет, когда до неё дойдут: правка вошла и в просьбу.
            let is_asked = self.ledger.was_asked_to_save(&self.open);
            let is_aside = self.ledger.was_set_aside(&self.open);
            self.told.push("  а человек правит".to_owned());
            person_edits(self);
            if is_asked {
                self.ledger.is_asked_to_save(&self.open);
            }
            if is_aside {
                self.ledger.is_set_aside(&self.open);
            }
        }
        let since = Instant::now();
        while !asking.is_finished() {
            if self.disk.now().is_held && since.elapsed() > PROGRAM_IS_HELD_FOR {
                // Программа ждёт диска, а мы — её: дольше держать незачем.
                self.told.push("  диск ответил".to_owned());
                self.disk.becomes(|now| now.is_held = false);
            }
            self.app.pump_save();
            self.app.follow_door(&self.context);
            std::thread::sleep(Duration::from_micros(200));
        }
        let answer = asking.join().unwrap();
        match answer {
            ServerMessage::Done { output, .. } => Ok(output),
            ServerMessage::Refused { refusal, .. } => {
                self.told.push(format!("  отказ {:?}", refusal.reason));
                Err(refusal)
            }
            other => panic!("ответ не о действии: {other:?}"),
        }
    }

    fn work_seen(&self) -> Value {
        json!(self.app.controller.host().work_version())
    }

    /// Программа меняет проект и отвечает о несохранённом. С этой минуты у него другая судьба, только если просьбу исполнили.
    fn program_replaces(&mut self, action: &str, mut input: Value) {
        let unsaved = self.dice.pick(&["refuse", "discard", "save", "keep_copy"]);
        input["unsaved"] = json!(unsaved);
        if unsaved == "discard" {
            input["work"] = self.work_seen();
        }
        if unsaved == "save" {
            self.ledger.is_asked_to_save(&self.open);
        }
        // Отложенная копия остаётся и тогда, когда в просьбе отказали: прежние свои она заменяет.
        if unsaved == "keep_copy" {
            self.ledger.is_set_aside(&self.open);
        }
        let done = self.program(action, input);
        match done {
            Ok(_) if unsaved == "discard" => self.ledger.is_given_up(&self.open),
            Ok(_) => {}
            Err(refusal) => {
                if refusal.details.contains_key("kept_copy") {
                    self.ledger.owes(self.line, &self.open);
                }
            }
        }
    }
}

impl Drop for Life {
    fn drop(&mut self) {
        // Кто ещё пишет, должен дописать, а папку надо убрать.
        self.disk.becomes(|now| *now = State::default());
        self.copies.dies();
        if let Some(other) = &self.other {
            other.copies.dies();
        }
        for name in ["own", "own/Unsaved projects", "one", "two"] {
            let _ = fs::set_permissions(self.folder.file(name), fs::Permissions::from_mode(0o700));
        }
    }
}

fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

#[test]
fn no_confirmed_work_ever_vanishes() {
    let first = number("FASTICREATOR_RANDOM_FILES_FROM").unwrap_or(0);
    let lives = number("FASTICREATOR_RANDOM_FILES").unwrap_or(LIVES);
    for number in first..first + lives {
        let mut life = Life::born(number);
        life.told.push(format!("жизнь {number}"));
        if life.dice.roll(3) == 0 {
            life.begins_with_rescued_work();
        }
        for _ in 0..STEPS {
            life.step();
        }
    }
}
