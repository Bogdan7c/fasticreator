//! Одна жизнь программы со сбоем и то, что от неё осталось на диске.
//!
//! Правки только прибавляют метки, поэтому работу узнают по их числу: в третьей есть всё, что было во второй.
use super::*;
use crate::{
    app::{UnsavedAnswer, close::Closing},
    session::project::{FileChoice, SafePlaces},
    ui::confirm::{CopyAnswer, HomelessAnswer},
};
use document::{
    disk::watched::{Watched, unwatched},
    file_lock::{FileLock, NoLock},
};
use std::{
    fmt::Write as _,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

/// Что делает человек.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Story {
    /// Правит файл, копия ложится по сроку, сохраняет и закрывает окно.
    Saves,
    /// Новый проект с копией записывает в первый раз, потом ещё раз и закрывает.
    SavesAs,
    /// Проект сохраняет себя сам, а окно закрывают сразу после правки.
    SavesItself,
    /// Правит, программу убивают, следующий запуск предлагает копию, её открывают и сохраняют.
    Crashes,
    /// Закрывает и говорит «не сохранять».
    Declines,
    /// Файл изменила другая программа, и человек открывает её версию.
    OpensTheirs,
}

/// Закон нарушен.
#[derive(Debug)]
pub struct Broken {
    pub why: String,
    pub plan: Option<Plan>,
}

pub struct Lived {
    pub broken: Option<Broken>,
    pub faults: Vec<Plan>,
    /// Дошло ли до обращения, которое ломали.
    pub has_met: bool,
}

/// Дольше этого программа не вправе молчать: дальше она повисла.
const ANSWERS_WITHIN: Duration = Duration::from_secs(20);
/// Столько ждут диска, который молчит: настоящих сроков здесь ждать некогда.
const DISK_IS_SILENT_AFTER: Duration = Duration::from_millis(80);
/// Меток в чужом проекте: своих столько не бывает.
const THEIRS: u32 = 9;

pub struct Stage {
    folder: TempDir,
    trial: Arc<Trial>,
    watched: Option<Watched>,
    places: SafePlaces,
    app: Option<EditorApp>,
    film: PathBuf,
    plan: Option<Plan>,
    /// Сколько меток в открытом проекте.
    work: usize,
    /// О какой работе программа сказала, что она в безопасности.
    promised: usize,
    /// От какой работы отказались. Об этой и о той, что раньше, молчат.
    declined: usize,
    told: String,
    broken: Option<String>,
    /// Лёг ли на диск отказ сохранять. Не успел или не дали — спросить ещё раз не потеря.
    is_refusal_noted: bool,
    /// Чужой файл подложили раньше, чем человек открыл свой. Своей работы здесь больше нет, и делать с чужой ему нечего.
    is_theirs: bool,
    /// Тронула ли файлы чужая рука раньше, чем окно стали закрывать.
    was_met_before_closing: bool,
}

fn theirs() -> Vec<u8> {
    static THEIR_FILM: std::sync::LazyLock<Vec<u8>> =
        std::sync::LazyLock::new(|| super::super::foreign::foreign(THEIRS));
    THEIR_FILM.clone()
}

fn work_at(path: &Path) -> Option<usize> {
    let loaded = unwatched(|| load_document(path));
    Some(loaded.ok()?.document.markers().len())
}

/// То же, если это своя работа. Чужой проект, который человек открыл, программа вправе и дописать, поэтому узнают его не по байтам.
fn own_work_at(path: &Path) -> Option<usize> {
    work_at(path).filter(|work| *work != THEIRS as usize)
}

impl Stage {
    pub fn lives(story: Story, plan: Option<Plan>) -> Lived {
        let mut stage = Self::before(story, plan);
        stage.plays(story);
        let faults = stage.trial.faults();
        let has_met = stage.trial.has_met();
        stage.is_judged();
        let (told, plan) = (std::mem::take(&mut stage.told), stage.plan.clone());
        if std::env::var_os("FASTICREATOR_TELL").is_some() {
            println!("{plan:?}\n{told}");
        }
        let broken = stage.broken.take().map(|why| Broken { why, plan });
        Lived {
            broken,
            faults,
            has_met,
        }
    }

    /// Всё, что было до сбоя: файл с одной меткой, если он у проекта есть.
    fn before(story: Story, plan: Option<Plan>) -> Self {
        let folder = TempDir::new("every-fault");
        for name in ["own", "films"] {
            fs::create_dir(folder.file(name)).unwrap();
        }
        let root = folder.path().canonicalize().unwrap();
        let film = root.join("films/film.fcreator");
        let places = SafePlaces::within(&root.join("own"));
        let places = places.on_disk(|| DISK_IS_SILENT_AFTER * 2, |_, _| Ok(()));
        let has_file = !matches!(story, Story::SavesAs | Story::Declines);
        if has_file {
            let mut app = app_with_files(None, Some(film.clone()), writer());
            edit_document(&mut app, 1.0);
            super::super::foreign::save(&mut app);
        }
        let (trial, watched) = Trial::over(&root, (film.clone(), theirs()), plan.clone());
        let mut stage = Self {
            folder,
            trial,
            watched: Some(watched),
            places,
            app: None,
            film,
            plan,
            work: usize::from(has_file),
            promised: usize::from(has_file),
            declined: 0,
            told: String::new(),
            broken: None,
            is_refusal_noted: false,
            is_theirs: false,
            was_met_before_closing: false,
        };
        stage.app = Some(stage.window());
        if has_file {
            stage.opens_the_film();
        }
        stage
    }

    fn window(&self) -> EditorApp {
        let mut app = app_with_files(Some(self.film.clone()), Some(self.film.clone()), writer());
        app.controller.home().waits_for_writes(DISK_IS_SILENT_AFTER);
        app.keep_copies_in(self.places.clone());
        app
    }

    fn plays(&mut self, story: Story) {
        if self.work < self.promised {
            // Файл так и не открылся, и править в нём нечего: сломали то, с чего всё началось.
            return self.leaves();
        }
        match story {
            Story::Saves => {
                self.edits();
                self.copy_is_due();
                self.edits();
                self.saves();
                self.closes(UnsavedAnswer::Save);
            }
            Story::SavesAs => {
                self.edits();
                self.copy_is_due();
                self.edits();
                self.saves();
                self.edits();
                self.saves();
                self.closes(UnsavedAnswer::Save);
            }
            Story::SavesItself => {
                self.acts("сохраняет себя сам", |app| {
                    app.save.save_itself(ON)
                });
                self.edits();
                self.acts("вышел срок автосохранения", |app| {
                    app.save.time_is_up()
                });
                self.settles();
                self.edits();
                self.closes(UnsavedAnswer::Save);
            }
            Story::Crashes => {
                self.edits();
                self.copy_is_due();
                self.edits();
                self.copy_is_due();
                self.crashes();
                self.opens_the_offered();
                self.saves();
                self.closes(UnsavedAnswer::Save);
            }
            Story::Declines => {
                self.edits();
                self.copy_is_due();
                self.edits();
                self.closes(UnsavedAnswer::Discard);
                self.starts_again();
            }
            Story::OpensTheirs => {
                self.edits();
                fs::write(&self.film, theirs()).unwrap();
                // В файле чужое, и своё прежнее теперь есть только в памяти.
                self.promised = 0;
                self.saves();
                self.opens_theirs();
                self.closes(UnsavedAnswer::Save);
            }
        }
        self.leaves();
    }

    /// Делает что-нибудь, если есть кому.
    fn acts<T>(&mut self, what: &str, act: impl FnOnce(&mut EditorApp) -> T) -> Option<T> {
        if self.trial.is_over() || self.broken.is_some() || self.is_theirs {
            return None;
        }
        let _ = writeln!(self.told, "{what}");
        self.app.as_mut().map(act)
    }

    fn breaks(&mut self, why: impl Into<String>) {
        if !self.trial.is_over() {
            self.broken.get_or_insert(why.into());
        }
    }

    fn opens_the_film(&mut self) {
        let film = self.film.clone();
        self.acts("открывает проект", |app| {
            app.apply_file_choice(FileMenuChoice::OpenRecent(film));
            let until = Instant::now() + ANSWERS_WITHIN;
            while app.save.opening().is_some() && Instant::now() < until {
                app.pump_save();
                std::thread::sleep(Duration::from_micros(200));
            }
        });
        self.follows();
    }

    fn edits(&mut self) {
        let next = self.work as f64 + 1.0;
        if self
            .acts("правит", |app| edit_document(app, next))
            .is_some()
        {
            self.work += 1;
        }
    }

    /// Работа теперь та, что открыта.
    fn follows(&mut self) {
        if let Some(app) = &self.app {
            self.work = app.document().markers().len();
            self.is_theirs = self.work == THEIRS as usize;
        }
    }

    /// Ждёт, пока начатое кончится. Диск, который молчит, начатого не кончит никогда: тогда довольно и срока.
    fn settles(&mut self) {
        let is_silent = self
            .plan
            .as_ref()
            .is_some_and(|plan| plan.fault == Fault::Silent);
        let trial = self.trial.clone();
        let is_settled = self.acts("ждёт", |app| {
            let until = Instant::now() + ANSWERS_WITHIN;
            while app.save.is_waiting() && !trial.is_over() {
                if Instant::now() > until {
                    return false;
                }
                if is_silent && trial.has_met() {
                    let soon = Instant::now() + DISK_IS_SILENT_AFTER * 4;
                    while app.save.is_waiting() && Instant::now() < soon {
                        app.pump_save();
                        std::thread::sleep(Duration::from_micros(500));
                    }
                    return true;
                }
                app.pump_save();
                std::thread::sleep(Duration::from_micros(200));
            }
            app.pump_save();
            true
        });
        if is_settled == Some(false) {
            self.breaks("запись так и не кончилась");
        }
        self.tells_state();
    }

    fn tells_state(&mut self) {
        let Some(app) = &self.app else { return };
        let _ = writeln!(
            self.told,
            "  {:?}, вопрос {:?}, беда {:?}, сказано {:?}",
            app.controller.save_state(),
            app.save.question(),
            app.save.stuck(),
            app.state.last_notice,
        );
    }

    fn saves(&mut self) {
        self.presses_save();
        if !self.is_it_saved() && self.is_by_others() {
            // Файл подменили или испортили между последним взглядом и ответом: этого не увидел бы никто. А во второй раз увидеть обязаны.
            self.presses_save();
            if !self.is_it_saved() {
                self.breaks("сказано «сохранено», а в файле не то");
            }
        }
    }

    fn presses_save(&mut self) {
        self.acts("Ctrl+S", |app| {
            app.apply_file_choice(FileMenuChoice::Save);
        });
        self.settles();
    }

    /// Сказано «сохранено» — значит, в файле эта работа и лежит. `false` — сказано, а её там нет.
    fn is_it_saved(&mut self) -> bool {
        let is_told = self.acts("смотрит, сохранено ли", |app| {
            app.controller.look();
            app.controller.save_state() == SaveState::Saved
        });
        if is_told != Some(true) {
            return true;
        }
        let lies = work_at(&self.film);
        let is_there = lies == Some(self.work);
        if is_there {
            self.promised = self.work;
        } else if !self.is_by_others() {
            self.breaks(format!("сказано «сохранено», а в файле {lies:?}"));
        }
        is_there
    }

    /// Вышел срок страховочной копии. О том, что её нет нигде, программа говорит сама.
    fn copy_is_due(&mut self) {
        self.acts("вышел срок копии", |app| {
            app.save.copy_is_due()
        });
        self.settles();
        let is_safe = self.acts("смотрит, есть ли копия", |app| {
            !app.controller.home().is_homeless(app.controller.host())
        });
        if is_safe == Some(true) && !self.is_silent_now() {
            self.promised = self.work;
        }
    }

    /// Закрывает окно и отвечает на всё, о чём спросят.
    fn closes(&mut self, about_work: UnsavedAnswer) {
        self.was_met_before_closing = self.trial.has_met();
        let Some(mut closing) = self.acts("закрывает окно", EditorApp::close_is_asked)
        else {
            return;
        };
        let asked = Instant::now();
        let mut answers = 0;
        loop {
            if self.trial.is_over() || self.broken.is_some() {
                return;
            }
            if asked.elapsed() > ANSWERS_WITHIN {
                return self.breaks("окно не закрывается");
            }
            match closing {
                Closing::Done => break,
                Closing::NotAsked => return,
                Closing::Underway => std::thread::sleep(Duration::from_micros(200)),
                Closing::PersonDecides if answers == 4 => return,
                Closing::PersonDecides => {
                    answers += 1;
                    if !self.answers(about_work) {
                        return;
                    }
                }
            }
            closing = match self.app.as_mut() {
                Some(app) => app.follow_closing(),
                None => return,
            };
        }
        let _ = writeln!(self.told, "окно закрылось");
        let is_kept = self.best_on_disk() >= self.work || self.declined >= self.work;
        if self.was_met_before_closing && !is_kept {
            self.breaks("окно закрылось молча, а работы нигде нет");
        }
        if self.declined < self.work {
            self.promised = self.work;
        }
        if let Some(app) = &self.app {
            app.controller.home().finish_chores(ANSWERS_WITHIN);
        }
        self.is_refusal_noted = self.has_an_answer();
    }

    /// Отвечает на то, что на экране. `false` — окно остаётся.
    fn answers(&mut self, about_work: UnsavedAnswer) -> bool {
        self.tells_state();
        let Some(app) = self.app.as_mut() else {
            return false;
        };
        if let Some(held) = app.homeless.clone() {
            let _ = writeln!(self.told, "  {held:?}");
            if held.copy().is_none() {
                // Сказано прямо: закроешь — пропадёт.
                self.declined = self.declined.max(self.work);
            }
            app.answer_homeless(HomelessAnswer::CloseAnyway);
            return true;
        }
        if app.save.question().is_some() {
            let _ = writeln!(self.told, "  отвечает {about_work:?}");
            if about_work == UnsavedAnswer::Discard {
                self.declined = self.work;
            }
            app.apply_unsaved_answer(about_work);
            return true;
        }
        if app.save.stuck().is_some() {
            app.answer_file_question(FileChoice::Later);
        }
        false
    }

    fn opens_theirs(&mut self) {
        let is_asked = self.acts("открывает чужую версию", |app| {
            let is_asked = app.save.stuck().is_some();
            if is_asked {
                app.answer_file_question(FileChoice::OpenTheirs);
            }
            is_asked
        });
        if is_asked != Some(true) {
            return;
        }
        let mine = self.work;
        let trial = self.trial.clone();
        self.acts("ждёт чужую версию", |app| {
            let until = Instant::now() + ANSWERS_WITHIN;
            let is_done = |app: &EditorApp| app.save.opening().is_none() && !app.save.is_waiting();
            // Сначала кладут свою копию и только потом открывают.
            let began = Instant::now();
            while Instant::now() < until && !trial.is_over() {
                app.pump_save();
                if is_done(app) && began.elapsed() > DISK_IS_SILENT_AFTER {
                    break;
                }
                std::thread::sleep(Duration::from_micros(200));
            }
        });
        self.tells_state();
        let app = self.app.as_ref();
        let is_theirs = app.is_some_and(|app| app.document().markers().len() == THEIRS as usize);
        if is_theirs && !self.trial.is_over() {
            // Своя версия ушла с экрана: обещали, что она лежит копией.
            self.promised = mine;
            self.work = 0;
        }
    }

    /// Программы не стало. Дальше диск о ней не знает, а следующий запуск — та же жизнь, и ломают её так же.
    fn crashes(&mut self) {
        if self.trial.is_over() || self.broken.is_some() {
            return;
        }
        let _ = writeln!(self.told, "программу убили");
        self.promised = self.promised.max(self.best_on_disk());
        self.app_is_gone();
        self.trial.begins_again();
        self.starts_again();
    }

    fn starts_again(&mut self) {
        if self.trial.is_over() || self.broken.is_some() {
            return;
        }
        if self.app.is_some() {
            self.app_is_gone();
            self.trial.begins_again();
        }
        let _ = writeln!(self.told, "следующий запуск");
        self.app = Some(self.window());
        let trial = self.trial.clone();
        self.acts("ищет оставшееся", |app| {
            let until = Instant::now() + ANSWERS_WITHIN;
            while app.left_over.is_searching() && Instant::now() < until && !trial.is_over() {
                app.follow_left_over();
                std::thread::sleep(Duration::from_micros(200));
                if trial.has_met()
                    && until - Instant::now() < ANSWERS_WITHIN - Duration::from_secs(1)
                {
                    // Кто-то молчит: человек вечно не ждёт.
                    break;
                }
            }
        });
        self.is_honest_about_its_launch();
        self.follows();
    }

    /// Запуск, посреди которого и случился сбой. Спросить он вправе и лишнее, и не обо всём, но тогда обязан сказать, что чего-то не узнал.
    fn is_honest_about_its_launch(&mut self) {
        let Some(app) = self.app.as_ref().filter(|_| !self.trial.is_over()) else {
            return;
        };
        let offered = app.left_over.to_be_offered();
        let works: Vec<_> = offered.iter().filter_map(|path| work_at(path)).collect();
        let is_unsure = says_it_is_unsure(app);
        let in_file = self.in_own_file().unwrap_or(0);
        let declined = match self.plan.is_none() || self.is_refusal_noted {
            true => self.declined,
            false => 0,
        };
        let _ = writeln!(
            self.told,
            "  предлагает {works:?}, в файле {in_file}, сомневается {is_unsure}"
        );
        let needless = works
            .iter()
            .find(|work| **work <= in_file || **work <= declined);
        let best = self.best_on_disk();
        let is_silent = best > in_file && best > declined && !works.contains(&best);
        if let Some(needless) = needless.filter(|_| !is_unsure) {
            self.breaks(format!(
                "при запуске предложили лишнее: {needless}, в файле {in_file}, отказались от {declined}"
            ));
        } else if is_silent && !is_unsure {
            self.breaks(format!("при запуске промолчали о работе {best}"));
        }
    }

    /// Своя работа в файле проекта. Чужое — не она.
    fn in_own_file(&self) -> Option<usize> {
        own_work_at(&self.film)
    }

    fn opens_the_offered(&mut self) {
        let is_offered = self.acts("открывает предложенное", |app| {
            let is_offered = !app.left_over.to_be_offered().is_empty();
            if is_offered {
                app.answer_copy_question(CopyAnswer::Open);
                let until = Instant::now() + ANSWERS_WITHIN;
                while app.save.opening().is_some() && Instant::now() < until {
                    app.pump_save();
                    std::thread::sleep(Duration::from_micros(200));
                }
            }
            is_offered
        });
        self.follows();
        if is_offered.is_some() && self.work == 0 {
            // Не предложили или не открылось. Человек открывает то, что есть в файле, а судить об этом будут в конце.
            self.opens_the_film();
        }
        self.follows();
    }

    /// Вмешалась ли уже чужая рука или сам диск: файл подменили или испортили.
    fn is_by_others(&self) -> bool {
        let is_theirs = |plan: &Plan| matches!(plan.fault, Fault::Swapped | Fault::Spoilt(_));
        self.trial.has_met() && self.plan.as_ref().is_some_and(is_theirs)
    }

    fn is_silent_now(&self) -> bool {
        self.trial.has_met()
            && self
                .plan
                .as_ref()
                .is_some_and(|plan| plan.fault == Fault::Silent)
    }

    /// Все проекты и копии на диске.
    fn projects(&self) -> Vec<PathBuf> {
        let folders = ["films", "own/Unsaved projects"];
        let files = folders
            .iter()
            .filter_map(|name| fs::read_dir(self.folder.file(name)).ok());
        let paths = files.flatten().map(|entry| entry.unwrap().path());
        paths
            .filter(|path| path.extension().is_some_and(|kind| kind == "fcreator"))
            .collect()
    }

    /// Самое позднее, что лежит на диске: в файле или в копии.
    fn best_on_disk(&self) -> usize {
        let works = self.projects().into_iter();
        works
            .filter_map(|path| own_work_at(&path))
            .max()
            .unwrap_or(0)
    }

    /// Самое позднее из того, что оставила на диске чужая рука.
    fn best_left_by_others(&self) -> usize {
        let aside = TempDir::new("every-fault-seen");
        let path = aside.file("seen.fcreator");
        let films = self.trial.left_by_others().into_iter();
        let works = films.filter_map(|film| {
            fs::write(&path, film).unwrap();
            own_work_at(&path)
        });
        works.max().unwrap_or(0)
    }

    /// Лежит ли на диске записка с ответом человека.
    fn has_an_answer(&self) -> bool {
        let notes = fs::read_dir(self.folder.file("own/Unsaved projects"));
        let mut notes = notes
            .into_iter()
            .flatten()
            .map(|entry| entry.unwrap().path());
        notes.any(|note| note.extension().is_some_and(|kind| kind == "answer"))
    }

    fn app_is_gone(&mut self) {
        self.trial.ends();
        self.places.wait_for_late_copies();
        self.places.wait_until_tidied();
        if let Some(app) = self.app.take() {
            app.controller.home().wait_until_tidy();
        }
        self.locks_are_let_go();
    }

    /// Процесс отпускает замки вместе с собой, а здесь поток, который держал молчащий диск, доживает ещё мгновение, и следующий запуск принял бы копию за чужую.
    fn locks_are_let_go(&self) {
        let until = Instant::now() + ANSWERS_WITHIN;
        let is_taken = |path: &PathBuf| matches!(FileLock::take(path), Err(NoLock::Taken));
        while unwatched(|| self.projects().iter().any(is_taken)) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn leaves(&mut self) {
        let was_stopped = self.trial.is_over();
        let fault = self
            .plan
            .as_ref()
            .map(|plan| plan.fault)
            .filter(|_| self.trial.has_met());
        self.app_is_gone();
        match fault {
            Some(Fault::KilledBefore | Fault::KilledAfter) if was_stopped => {}
            // Питание пропадает и само, и после того, как всё будто бы кончилось хорошо.
            _ => {
                let was_there = self.has_an_answer();
                self.trial.loses_power();
                // Ответ до диска не дошёл: спросить ещё раз — не потеря.
                self.is_refusal_noted &= self.has_an_answer() || !was_there;
            }
        }
        // Сторож своё отслужил: судят уже об исправном диске.
        drop(self.watched.take());
        let _ = writeln!(
            self.told,
            "на диске {}, обещано {}",
            self.best_on_disk(),
            self.promised
        );
    }

    /// Следующие запуски, уже без сбоев.
    fn is_judged(&mut self) {
        if self.broken.is_some() {
            return;
        }
        let spoilt = self
            .plan
            .as_ref()
            .is_some_and(|plan| matches!(plan.fault, Fault::Spoilt(_)));
        let required = match self.is_by_others() {
            // Чужая рука могла забрать и последнее: судят по тому, что от неё осталось.
            true => self.best_on_disk().max(self.best_left_by_others()),
            false => self.promised.max(self.best_on_disk()),
        };
        if self.plan.is_some() && !self.is_refusal_noted && !self.has_an_answer() {
            self.declined = 0;
        }
        for launch in 1..=2 {
            let mut app = self.window();
            let until = Instant::now() + ANSWERS_WITHIN;
            while app.left_over.is_searching() && Instant::now() < until {
                app.follow_left_over();
                std::thread::sleep(Duration::from_micros(200));
            }
            self.places.wait_until_tidied();
            let offered = app.left_over.to_be_offered();
            let works: Vec<_> = offered.iter().map(|path| work_at(path)).collect();
            let in_file = self.in_own_file();
            let _ = writeln!(
                self.told,
                "запуск {launch}: в файле {in_file:?}, предлагает {works:?}"
            );
            let best = works
                .iter()
                .flatten()
                .copied()
                .chain(in_file)
                .max()
                .unwrap_or(0);
            if best < required
                && required > self.declined
                && !(self.is_by_others() && self.trial.came_too_late())
            {
                self.broken = Some(format!("пропала работа {required}: осталась {best}"));
                return;
            }
            if works.contains(&Some(THEIRS as usize)) {
                self.broken = Some("чужое предложили как своё".to_owned());
                return;
            }
            let is_doubtful = is_doubtful(&app);
            let stale = works.iter().flatten().find(|work| {
                in_file.is_some_and(|in_file| in_file >= **work) || **work <= self.declined
            });
            if let Some(stale) = stale
                && !is_doubtful
                && !spoilt
            {
                self.broken = Some(format!(
                    "предложили лишнее: {stale}, в файле {in_file:?}, отказались от {}",
                    self.declined
                ));
                return;
            }
            app.controller.home().wait_until_tidy();
        }
    }
}

/// Сказано ли человеку хоть что-нибудь о том, чего не узнали.
fn says_it_is_unsure(app: &EditorApp) -> bool {
    let notice = app.state.last_notice.as_deref().unwrap_or_default();
    is_doubtful(app) || app.left_over.is_searching() || notice.contains("could not be read")
}

fn is_doubtful(app: &EditorApp) -> bool {
    app.left_over.question_text().contains("could not be read")
}

const ON: Autosaving = Autosaving {
    is_on: true,
    every: Duration::from_secs(600),
};

fn writer() -> Box<AtomicProjectWriter> {
    Box::new(AtomicProjectWriter::new())
}
