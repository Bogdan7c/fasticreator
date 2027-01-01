//! Жизнь файла проекта наугад: человек, чужая программа, система и диск делают что угодно и в любом порядке, а работа не пропадает.
//!
//! Отдельные проверки помнят случаи, которые кто-то уже придумал. Здесь случаи придумывает кость, а судит простая модель ([`Ledger`]): какая
//! работа где лежит. Утверждение одно: ни одна подтверждённая правка не исчезла из всех мест сразу.
//!
//! Последовательность задаёт номер, поэтому найденная ошибка повторяется. Больше прогонов:
//! `FASTICREATOR_RANDOM_FILES=2000 cargo test any_life`, один номер — `FASTICREATOR_RANDOM_FILES_FROM=17 FASTICREATOR_RANDOM_FILES=1`.
mod acts;
mod ledger;

use super::{foreign::last_event, *};
use crate::{
    app::{Farewell, UnsavedAnswer, random_edits_tests::Dice, variant_panel_tests::neighbour_of},
    model::project::Project,
    project_file::{FilePrint, FileTrouble, OwnFile, WriteError},
    session::project::SafePlaces,
    ui::confirm::CopyAnswer,
};
use acts::{ACTS, WHILE_ASKED, person_edits, system_ends};
use kernel::{Link, ProjectTurn, Session};
use ledger::{Found, Ledger, Work};
use protocol::{Action, OperationId, Refusal, Request, RequestId, ServerMessage, Value};
use serde_json::json;
use std::{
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

const FILES: [&str; 3] = [
    "one/film.fcreator",
    "one/trip.fcreator",
    "two/film.fcreator",
];

struct Life {
    dice: Dice,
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
    /// Проект, который держит открытым другой редактор.
    elsewhere: Option<OwnFile>,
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

/// Работа, которая открыта. Увиденное окном отстаёт от подтверждённого, а беречь надо подтверждённое.
fn open_in(app: &EditorApp) -> Work {
    work_of(app.controller.stored_document())
}

fn places(folder: &TempDir) -> SafePlaces {
    SafePlaces::within(&folder.file("own"))
}

fn window(folder: &TempDir, disk: &Disk, hand: &Hand) -> EditorApp {
    let mut app = app_with_files(None, None, Box::new(disk.clone()));
    app.save.use_picker(Box::new(hand.clone()));
    app.keep_copies_in(places(folder));
    app
}

impl Life {
    fn born(number: u64) -> Self {
        let folder = TempDir::new("any-life");
        for inside in ["one", "two", "own"] {
            fs::create_dir(folder.file(inside)).unwrap();
        }
        let (disk, hand) = (Disk::default(), Hand::default());
        let mut app = window(&folder, &disk, &hand);
        let neighbour = neighbour_of(&mut app);
        let open = open_in(&app);
        let mut life = Self {
            dice: Dice::of(number + 7_300_000),
            folder,
            disk,
            hand,
            turn: app.controller.project_turn(),
            app,
            neighbour,
            context: Context::default(),
            ledger: Ledger::default(),
            open,
            aimed: None,
            is_saving_everything: false,
            elsewhere: None,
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

    fn found(&self) -> Vec<Found> {
        let folders = [
            ("one", false),
            ("two", false),
            ("own/Unsaved projects", true),
        ];
        let mut found = Vec::new();
        for (name, is_kept_here) in folders {
            let Ok(entries) = fs::read_dir(self.folder.file(name)) else {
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
                    is_copy: is_kept_here || name.contains("(unsaved copy)"),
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
        } else if !(0..SETTLES_IN).any(|_| settles(&mut self.app)) {
            let sight = self.sight();
            panic!(
                "дело не кончается: {sight}\nчто было:\n{}",
                self.told.join("\n")
            );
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

    fn check(&mut self) {
        self.settle();
        self.app.controller.look();
        let turn = self.app.controller.project_turn();
        self.follow_consents();
        let disk = self.found();
        let mut verdict = Ok(());
        if turn != self.turn {
            verdict = self.ledger.check_parted(&self.open, &disk);
            self.turn = turn;
            self.open = open_in(&self.app);
            let is_rescued = |found: &Found| found.is_copy && found.work == self.open;
            if self.app.controller.home().rescued_from().is_some() && disk.iter().any(is_rescued) {
                self.ledger.is_rescued(&self.open);
            }
            self.aimed = None;
            self.is_saving_everything = false;
        } else if open_in(&self.app) != self.open {
            verdict = Err("открытая работа изменилась сама".to_owned());
        }
        // Файл меняют одним движением: смотреть на него можно и посреди записи.
        verdict = verdict.and_then(|()| self.ledger.check_disk(&disk));
        if !self.disk.now().is_held {
            self.ledger.forget_consents();
            self.is_saving_everything &= self.app.save.is_waiting();
        }
        if let Err(why) = verdict {
            panic!(
                "{why}\nна диске: {disk:#?}\nчто было:\n{}",
                self.told.join("\n")
            );
        }
        if self.aimed == self.app.controller.home().path() {
            self.aimed = None;
        }
    }

    fn follow_consents(&mut self) {
        if self.is_saving_everything || self.app.save.autosave_enabled() {
            self.ledger.is_asked_to_save(&self.open);
        }
    }

    /// Окно закрыто: работа, с которой оно ушло, цела или отпущена. Человек запускает редактор снова.
    fn begins_again(&mut self) {
        let disk = self.found();
        if let Err(why) = self.ledger.check_parted(&self.open, &disk) {
            panic!(
                "{why}\nна диске: {disk:#?}\nчто было:\n{}",
                self.told.join("\n")
            );
        }
        self.app = window(&self.folder, &self.disk, &self.hand);
        self.neighbour = neighbour_of(&mut self.app);
        self.context = Context::default();
        self.open = open_in(&self.app);
        self.turn = self.app.controller.project_turn();
        self.aimed = None;
        self.is_saving_everything = false;
        if self.dice.roll(3) > 0 {
            self.app.answer_copy_question(CopyAnswer::Open);
            self.told.push("  открывает найденную копию".to_owned());
        }
    }

    /// Прошлый запуск оставил копию, и нынешний начинают с неё.
    fn begins_with_rescued_work(&mut self) {
        self.told.push("работу спасли в прошлый раз".to_owned());
        person_edits(self);
        system_ends(self);
        self.app.answer_copy_question(CopyAnswer::Open);
        self.check();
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
            self.begins_again();
        }
        self.check();
    }

    fn sight(&self) -> String {
        let state = self.disk.now();
        format!(
            "{:?}, файл {:?}, вопрос {:?}, беда {:?}, диск {}{}, автосохранение {}",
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
            self.told.push("  а человек правит".to_owned());
            person_edits(self);
            if is_asked {
                self.ledger.is_asked_to_save(&self.open);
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
        if self.program(action, input).is_ok() {
            match unsaved {
                "discard" => self.ledger.is_given_up(&self.open),
                "keep_copy" => self.ledger.is_set_aside(&self.open),
                _ => {}
            }
        }
    }
}

impl Drop for Life {
    fn drop(&mut self) {
        // Кто ещё пишет, должен дописать, а папку надо убрать.
        self.disk.becomes(|now| *now = State::default());
        for name in ["own", "own/Unsaved projects"] {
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
