//! Жизнь файла проекта наугад: человек, чужая программа, система и диск делают что угодно и в любом порядке, а работа не пропадает.
//!
//! Отдельные проверки помнят случаи, которые кто-то уже придумал. Здесь случаи придумывает кость, а судит простая модель ([`Ledger`]): какая
//! работа где лежит. Утверждение одно: ни одна подтверждённая правка не исчезла из всех мест сразу.
//!
//! Последовательность задаёт номер, поэтому найденная ошибка повторяется. Больше прогонов:
//! `FASTICREATOR_RANDOM_FILES=2000 cargo test any_life`, один номер — `FASTICREATOR_RANDOM_FILES_FROM=17 FASTICREATOR_RANDOM_FILES=1`.
mod ledger;

use super::{foreign::last_event, *};
use crate::{
    app::{Farewell, UnsavedAnswer, random_edits_tests::Dice, variant_panel_tests::neighbour_of},
    model::{
        project::Project,
        settings::{FrameSize, SettingsEdit},
    },
    project_file::{FilePrint, FileTrouble, Locks, OwnFile, WriteError, encode},
    session::project::SafePlaces,
    ui::confirm::{CopyAnswer, HomelessAnswer},
};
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

type Act = (&'static str, fn(&mut Life));

/// Что бывает. Повторённое бывает чаще.
const ACTS: [Act; 39] = [
    ("правит человек", person_edits),
    ("правит человек", person_edits),
    ("правит человек", person_edits),
    ("правит программа", program_edits),
    ("меняет размер кадра", person_resizes),
    ("отменяет", person_undoes),
    ("отменяет", person_undoes),
    ("правит и отменяет", person_edits_in_vain),
    ("правит и отменяет", person_edits_in_vain),
    ("Ctrl+S", person_saves),
    ("Ctrl+S", person_saves),
    ("Save As", person_saves_as),
    ("открывает файл", person_opens),
    ("открывает файл и передумывает", person_changes_their_mind),
    ("открывает файл, а потом другой", person_asks_twice),
    ("новый проект", person_starts_anew),
    ("закрывает окно", person_closes),
    ("закрывает окно", person_closes),
    ("отвечает о правках", person_answers),
    ("отвечает о правках", person_answers),
    ("отвечает о правках", person_answers),
    ("отвечает о файле", person_answers_about_file),
    ("отвечает о файле", person_answers_about_file),
    ("вышел срок автосохранения", time_comes),
    ("сеанс кончается", system_ends),
    ("сеанс кончается", system_ends),
    ("редактор убили", crash),
    ("чужая запись", someone_writes),
    ("файл удалили", someone_deletes),
    (
        "файл открыли или закрыли в другом редакторе",
        another_editor,
    ),
    ("чужая запись прежней версии", someone_writes_as_before),
    ("переключает автосохранение", person_toggles_autosave),
    ("диск ломается или чинится", disk_breaks),
    ("диск зависает или отвечает", disk_hangs),
    ("диск зависает или отвечает", disk_hangs),
    ("личную папку закрыли или открыли", own_folder_closes),
    ("программа сохраняет", program_saves),
    ("программа открывает", program_opens),
    ("программа начинает новый", program_starts_anew),
];

/// Что бывает, пока человека спрашивают: чаще всего он отвечает, но мир вокруг его не ждёт.
const WHILE_ASKED: [Act; 11] = [
    ("отвечает о правках", person_answers),
    ("отвечает о правках", person_answers),
    ("отвечает о файле", person_answers_about_file),
    ("отвечает о файле", person_answers_about_file),
    ("правит человек", person_edits),
    ("программа сохраняет", program_saves),
    (
        "программа сохраняет, а человек уже нажимает",
        answers_come_late,
    ),
    (
        "программа сохраняет, а человек уже нажимает",
        answers_come_late,
    ),
    (
        "программа сохраняет, а человек уже нажимает",
        answers_come_late,
    ),
    ("чужая запись", someone_writes),
    ("диск зависает или отвечает", disk_hangs),
];

/// Человек целится в кнопку вопроса, а программа в этот миг записывает проект, может быть и в другой файл.
fn answers_come_late(life: &mut Life) {
    program_saves(life);
    match life.app.save.stuck() {
        Some(_) => person_answers_about_file(life),
        None => person_answers(life),
    }
}

/// Терять нечего, а номер занят: его ещё допишут в файл.
fn person_edits_in_vain(life: &mut Life) {
    person_edits(life);
    person_undoes(life);
}

fn person_edits(life: &mut Life) {
    life.unique += 1;
    edit_document(&mut life.app, f64::from(life.unique));
    life.has_edited();
}

fn program_edits(life: &mut Life) {
    life.unique += 1;
    let at = Time::try_from_secs_f64(f64::from(life.unique)).unwrap();
    let (session, link) = &life.neighbour;
    let marker = EditorCommand::AddMarker { at };
    // Проект сменился, или человек с ним расстаётся: это тоже ответ.
    let done = session.apply(*link, Default::default(), marker);
    life.told.push(format!("  принято: {}", done.is_ok()));
    life.app.controller.look();
    life.has_edited();
}

fn person_resizes(life: &mut Life) {
    life.unique += 1;
    let size = FrameSize::new(1000 + life.unique * 2, 500).unwrap();
    let edits = vec![SettingsEdit::FrameSize(size)];
    life.app
        .apply_command(EditorCommand::EditProjectSettings { edits });
    life.has_edited();
}

fn person_undoes(life: &mut Life) {
    // Отменять может быть и нечего.
    let _ = life.app.controller.undo();
    life.has_edited();
}

/// Человек сохраняет, и если места у проекта ещё нет, называет его тут же. О занятом имени системный диалог спрашивает сам.
fn names_a_place(life: &mut Life) {
    let path = life.file();
    life.gives_up(&path);
    *life.hand.0.lock().unwrap() = Some(path.clone());
    life.aimed = Some(path);
}

fn person_saves(life: &mut Life) {
    life.ledger.is_asked_to_save(&life.open);
    if life.app.save.location().is_none() {
        names_a_place(life);
    }
    life.app.apply_file_choice(FileMenuChoice::Save);
}

fn person_saves_as(life: &mut Life) {
    life.ledger.is_asked_to_save(&life.open);
    names_a_place(life);
    life.app.apply_file_choice(FileMenuChoice::SaveAs);
}

fn person_opens(life: &mut Life) {
    let path = life.file();
    life.told.push(format!("  {}", path.display()));
    life.app.apply_file_choice(FileMenuChoice::OpenRecent(path));
}

/// Пока файл читают, выходит ещё одна правка, и человек остаётся с тем, что было.
fn person_changes_their_mind(life: &mut Life) {
    person_opens(life);
    if life.dice.roll(2) == 0 {
        person_edits(life);
    }
    let app = &mut life.app;
    app.save.stop_opening(&mut app.save_events);
    app.flush_save_events();
}

/// Вторая просьба, пока первую ещё не исполнили.
fn person_asks_twice(life: &mut Life) {
    person_opens(life);
    match life.dice.roll(3) {
        0 => person_starts_anew(life),
        1 => person_closes(life),
        _ => person_opens(life),
    }
}

fn person_starts_anew(life: &mut Life) {
    life.app.apply_file_choice(FileMenuChoice::New);
}

fn person_closes(life: &mut Life) {
    life.app.request_close();
}

fn person_answers(life: &mut Life) {
    if life.app.save.question().is_none() {
        return;
    }
    let answer = life.dice.pick(&[
        UnsavedAnswer::Save,
        UnsavedAnswer::Discard,
        UnsavedAnswer::Cancel,
    ]);
    life.told.push(format!("  {answer:?}"));
    match answer {
        UnsavedAnswer::Save => {
            life.is_saving_everything = true;
            life.ledger.is_asked_to_save(&life.open);
            if life.app.save.location().is_none() {
                names_a_place(life);
            }
        }
        UnsavedAnswer::Discard => life.ledger.is_given_up(&life.open),
        UnsavedAnswer::Cancel => {}
    }
    life.app.apply_unsaved_answer(answer);
}

fn person_answers_about_file(life: &mut Life) {
    if life.app.save.stuck().is_none() {
        return;
    }
    let choice = life.dice.pick(&[
        FileChoice::SaveAs,
        FileChoice::Replace,
        FileChoice::OpenTheirs,
        FileChoice::Later,
    ]);
    life.told.push(format!("  {choice:?}"));
    match choice {
        FileChoice::SaveAs => {
            life.ledger.is_asked_to_save(&life.open);
            names_a_place(life);
        }
        FileChoice::Replace => {
            life.ledger.is_asked_to_save(&life.open);
            life.agrees_to_replace();
        }
        FileChoice::OpenTheirs => life.ledger.is_set_aside(&life.open),
        FileChoice::Later => {}
    }
    life.app.answer_file_question(choice);
}

fn time_comes(life: &mut Life) {
    // Пока диск держит прежнюю запись, до срока дело не доходит, а без автосохранения срока и нет.
    if !life.disk.now().is_held && life.app.save.autosave_enabled() {
        life.app.save.time_is_up();
    }
}

fn system_ends(life: &mut Life) {
    if life.disk.now().is_held {
        return;
    }
    let farewell = life.app.end_by_system();
    life.told.push(format!("  {farewell:?}"));
    if farewell == Farewell::Done {
        life.ledger.is_set_aside(&life.open);
        life.begins_again();
        return;
    }
    let answer = life.dice.pick(&[
        HomelessAnswer::Stay,
        HomelessAnswer::CloseAnyway,
        HomelessAnswer::SaveAs,
    ]);
    life.told.push(format!("  {answer:?}"));
    match answer {
        HomelessAnswer::Stay => {}
        HomelessAnswer::CloseAnyway => life.ledger.is_given_up(&life.open),
        HomelessAnswer::SaveAs => {
            life.is_saving_everything = true;
            life.ledger.is_asked_to_save(&life.open);
            names_a_place(life);
        }
    }
    life.app.answer_homeless(answer);
}

/// Всё, что было только в памяти, пропало вместе с программой, и винить в этом её нельзя.
fn crash(life: &mut Life) {
    if life.disk.now().is_held {
        return;
    }
    life.ledger.is_given_up(&life.open);
    life.begins_again();
}

fn someone_writes(life: &mut Life) {
    let theirs = encode(&new_work(life)).unwrap();
    is_written_over(life, &theirs);
}

/// Файл записал редактор постарше: формат у него прежний.
fn someone_writes_as_before(life: &mut Life) {
    let theirs = encode(&new_work(life)).unwrap();
    let mut theirs: Value = serde_json::from_slice(&theirs).unwrap();
    theirs["version"] = json!(theirs["version"].as_u64().unwrap() - 1);
    is_written_over(life, &serde_json::to_vec(&theirs).unwrap());
}

fn new_work(life: &mut Life) -> Project {
    life.unique += 1;
    let mut theirs = Project::new(Default::default());
    let at = Time::try_from_secs_f64(f64::from(life.unique)).unwrap();
    theirs.add_marker(at).unwrap();
    theirs
}

fn is_written_over(life: &mut Life, theirs: &[u8]) {
    let path = life.file();
    life.told.push(format!("  {}", path.display()));
    is_robbed(life, &path);
    fs::write(&path, theirs).unwrap();
}

fn another_editor(life: &mut Life) {
    if life.elsewhere.take().is_some() {
        life.told.push("  закрыли".to_owned());
        return;
    }
    let path = life.file();
    let opened = OwnFile::read(&path, &Locks::default());
    life.told
        .push(format!("  {}: {}", path.display(), opened.is_ok()));
    life.elsewhere = opened.ok().map(|(_, file)| file);
}

fn someone_deletes(life: &mut Life) {
    let path = life.file();
    is_robbed(life, &path);
    life.told.push(format!("  {}", path.display()));
    // Файла могло и не быть.
    let _ = fs::remove_file(path);
}

/// Работу из файла убрал кто-то посторонний. Открыта она и сейчас, и сохранена — о том, что файла не стало, редактор узнать не мог.
fn is_robbed(life: &mut Life, path: &Path) {
    if let Some(work) = life.work_at(path) {
        life.ledger.is_taken_by_others(&work);
    }
}

fn person_toggles_autosave(life: &mut Life) {
    life.app.apply_file_choice(FileMenuChoice::ToggleAutosave);
}

fn disk_breaks(life: &mut Life) {
    life.disk.becomes(|now| now.is_broken = !now.is_broken);
}

fn disk_hangs(life: &mut Life) {
    life.disk.becomes(|now| now.is_held = !now.is_held);
}

fn own_folder_closes(life: &mut Life) {
    for name in ["own", "own/Unsaved projects"] {
        let folder = life.folder.file(name);
        if let Ok(known) = fs::metadata(&folder) {
            let mode = (known.permissions().mode() ^ 0o200) & 0o777;
            fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
        }
    }
}

fn program_saves(life: &mut Life) {
    life.ledger.is_asked_to_save(&life.open);
    if life.dice.roll(2) == 0 {
        let _ = life.program("project.save", Value::Null);
        return;
    }
    let path = life.file();
    life.gives_up(&path);
    let input = json!({ "path": path, "if_exists": "replace" });
    let _ = life.program("project.save_as", input);
}

fn program_opens(life: &mut Life) {
    let path = life.file();
    let input = match life.dice.roll(3) {
        0 => json!({ "copy": "newest" }),
        _ if path.exists() => json!({ "path": path }),
        _ => return,
    };
    life.program_replaces("project.open", input);
}

fn program_starts_anew(life: &mut Life) {
    life.program_replaces("project.new", json!({}));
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
