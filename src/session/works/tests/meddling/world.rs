//! Один случай: служба над своим монтажом, работа у ворот, перемена и то, что после неё осталось.
use super::{super::early::Customer, *};
use crate::{
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::Place,
    },
    session::works::proof::{halted::Halt, midst::Midst},
};
use document::project_file::{Changed, changed, relocate, relocated};
use media_engine::test_support::media;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

const IN_MAIN: Pursuit = Pursuit {
    variant: VariantId::MAIN,
    former: Former::Unnamed,
};

/// Столько правят без остановки, прежде чем сочтут, что работа не кончится никогда. Дольше любого срока, который назван в самой программе.
const RESTLESS_AT_MOST: Duration = Duration::from_secs(40);
/// Пауза между такими правками: меньше покоя, которого ждёт повтор.
const RESTLESS_EVERY: Duration = Duration::from_millis(20);
/// Столько ждут, не начнётся ли исполненное ещё раз.
const QUIET: Duration = Duration::from_millis(30);
/// Имя программы, которая просит.
const PROGRAM: &str = "meddled";

/// Файлы папки и что в них.
type Listing = BTreeMap<PathBuf, Vec<u8>>;

/// Мир в тот миг, когда человек кончил свою перемену: таким ему и остаться, разве что примут работу.
struct Told {
    /// Документы всех веток.
    documents: BTreeMap<VariantId, Project>,
    revision: u64,
    files: Listing,
    /// Что человек изменил в главной ветке, пока работа стояла.
    by_hand: Vec<Changed>,
}

pub(super) struct World<'a> {
    own: &'a Subject,
    bench: Bench,
    halt: Halt,
    asker: Asker,
    input: Value,
    midst: Midst,
    /// Здесь лежат копии файлов, которые читает служба: их подменяют и убирают.
    folder: TempDir,
    /// Книга черновиков: после любого конца в ней не остаётся ни одной пометки.
    book: TempDir,
    /// Сами эти файлы.
    read: Vec<PathBuf>,
}

/// Просьба, которой ждут.
enum Awaited {
    Job(JobId),
    Ticket(Ticket),
}

impl<'a> World<'a> {
    pub fn of(own: &'a Subject, moment: Moment, asker: Asker) -> Self {
        let (Trial::On(stage) | Trial::Beside(stage)) = own.service.trial() else {
            unreachable!("подставы в реестре нет");
        };
        let mut stage = *stage;
        let [folder, book] = ["meddled", "meddled-book"].map(TempDir::new);
        let midst = std::mem::take(&mut stage.midst);
        let read = match &midst.files {
            Some(Files::These(files)) => files.clone(),
            Some(Files::OfTheFilm) | None => lends(&mut stage, &folder),
            Some(Files::None(_)) => Vec::new(),
        };
        let halt = Halt::at(moment);
        let input = stage.input.clone();
        let service = (own.halted)(&halt);
        let (_, media, track) = spoken_film();
        let ground = Ground {
            limits: ClientSettings::default(),
            film: (stage.film, media, track),
            served: vec![service],
            chosen: stage.settings,
        };
        let mut tools = stage.tools;
        tools.drafts = DraftBook::at(book.path().to_owned());
        Self {
            own,
            bench: Bench::on(ground, |own| *own = tools),
            halt,
            asker,
            input,
            midst,
            folder,
            book,
            read,
        }
    }

    /// Ведёт случай от просьбы до конца и сверяет всё, что обещано каждому.
    pub fn meets(self, change: Change, case: usize) {
        if change == Change::Undone {
            self.edits_what_it_will_undo();
        }
        let (link, awaited) = self.asks();
        self.halt.wait_for_work();
        let before = self.document_of(VariantId::MAIN);
        let other = self.changes((change, case), link, &awaited);
        let told = self.looks(&before);
        self.halt.open();
        let restless = match change {
            Change::Restless => self.edits_until_over(&awaited),
            _ => 0,
        };
        let end = self.end(&awaited);
        let (id, asker) = (&self.own.capability.id, self.asker);
        println!("{change:?} {case}: {id}, {asker:?}: {end:?}");
        self.expects(change, &end);
        self.is_kept(change, &told, &end, restless);
        self.is_undone_at_once(change, &told, &end, link);
        if let Some(other) = other {
            assert!(
                changed(&other, &self.document_of(VariantId::MAIN))
                    .unwrap()
                    .is_empty(),
                "тронули другой проект"
            );
        }
        self.is_made_once(change, &end);
    }

    fn document_of(&self, variant: VariantId) -> Project {
        let all = self.bench.host.everywhere().documents;
        let own = all.into_iter().find(|own| own.variant == variant);
        own.expect("ветка на месте").document
    }

    fn documents(&self) -> BTreeMap<VariantId, Project> {
        let all = self.bench.host.everywhere().documents;
        all.into_iter()
            .map(|own| (own.variant, own.document))
            .collect()
    }

    /// Правит человек. Отказ — ошибка самой проверки.
    fn edits(&self, place: Place, command: EditorCommand) {
        let session = self.bench.host.session();
        let done = session.apply(self.bench.owner, place, command.clone());
        assert!(done.is_ok(), "правку не взяли: {command:?}: {done:?}");
    }

    /// Правка, которая до работы не касается никак: ещё одна метка на линейке.
    fn marks(&self, number: u32) {
        let step = crate::model::time::TICKS_PER_SECOND / 5;
        let at = Time::from_ticks(step * (i64::from(number) + 1));
        self.edits(Place::MAIN, EditorCommand::AddMarker { at });
    }

    /// Последняя правка перед просьбой: её и отменят.
    fn edits_what_it_will_undo(&self) {
        match self.midst.by_hand.first().cloned() {
            Some((place, edit)) => self.edits(place, edit),
            None => self.nudges(0),
        }
    }

    fn asks(&self) -> (Link, Awaited) {
        let action = self.own.capability.id.as_str();
        let bench = &self.bench;
        match self.asker {
            Asker::Program => {
                let rights = &self.own.capability.rights;
                // Просьбу, которую помнит сама программа, снимает только тот, кто её оставил: хозяин.
                let link = match rights.is_empty() {
                    true => bench.owner,
                    false => bench.guest(PROGRAM, rights),
                };
                let told = bench.acts(link, action, self.input.clone());
                let told = told.unwrap_or_else(|refusal| panic!("просьбу не взяли: {refusal:?}"));
                let job = told.get("job").or_else(|| told["jobs"].get(0));
                let job = job.and_then(Value::as_u64).expect("в ответе номер работы");
                (link, Awaited::Job(JobId(job)))
            }
            Asker::Window => {
                let window = Customer::of(bench);
                let action = window.action(action, "meddled", self.input.clone());
                let ticket = window.clerk.pursue(action, IN_MAIN);
                (bench.owner, Awaited::Ticket(ticket))
            }
        }
    }

    fn state(&self, awaited: &Awaited) -> JobState {
        match awaited {
            Awaited::Job(job) => self.bench.job(*job).state,
            // Просьба о нескольких файлах — это заказ, и сам он «готов», чем бы его работы ни кончились. Здесь работа одна.
            Awaited::Ticket(ticket) => {
                ticket.look_at_nth(&self.bench.host.session(), self.bench.owner, 0)
            }
        }
    }

    fn end(&self, awaited: &Awaited) -> JobState {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let state = self.state(awaited);
            if state.is_over() {
                return state;
            }
            assert!(Instant::now() < deadline, "работа не кончилась: {state:?}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Случается перемена. Ответ — документ другого проекта, если его открыли.
    fn changes(
        &self,
        (change, case): (Change, usize),
        link: Link,
        awaited: &Awaited,
    ) -> Option<Project> {
        let bench = &self.bench;
        match change {
            Change::ByHand => {
                let (place, edit) = self.midst.by_hand[case].clone();
                self.edits(place, edit);
            }
            Change::Beside => self.marks(0),
            Change::Undone => bench.undoes(),
            Change::Variant => {
                let input = json!({ "name": "Try", "parent": 1 });
                let made = bench.acts(bench.owner, "variant.make", input).unwrap();
                bench.goes_to(VariantId(made["id"].as_u64().unwrap()));
                self.marks(0);
            }
            Change::Project => {
                let other = spoken_film().0;
                drop(bench.host.open(Opened::new(other)).unwrap());
                self.marks(0);
                return Some(self.document_of(VariantId::MAIN));
            }
            Change::Swapped => {
                for file in &self.read {
                    // Переездом, а не записью поверх: так файлы меняет всякий редактор.
                    let beside = file.with_added_extension("new");
                    std::fs::write(&beside, "человек положил сюда другое").unwrap();
                    std::fs::rename(beside, file).unwrap();
                }
            }
            Change::Removed => {
                // Уже отданного работе файла на прежнем месте может и не быть.
                let here = self.read.iter().filter(|file| file.exists());
                here.for_each(|file| std::fs::remove_file(file).unwrap());
            }
            Change::Held => {
                for file in &self.read {
                    let streams = MediaStreams::only(MediaKind::Audio);
                    let spec = MediaSourceSpec::new("Voice 1", streams, Time::from_ticks(1));
                    let spec = spec.with_path(file.to_str().unwrap());
                    self.edits(Place::MAIN, EditorCommand::AddMediaSource { spec });
                }
            }
            Change::Right => bench.gives(PROGRAM, &[]),
            Change::Stopped => match awaited {
                Awaited::Job(job) => bench.host.session().cancel_job(link, *job).unwrap(),
                Awaited::Ticket(ticket) => ticket.give_up(&bench.host.session(), link),
            },
            Change::Restless => self.nudges(0),
        }
        None
    }

    fn nudges(&self, number: u32) {
        match &self.own.facts.nudge {
            Some(nudge) => {
                let (place, edit) = nudge(number);
                self.edits(place, edit);
            }
            None => self.marks(number),
        }
    }

    /// Правит без остановки, пока работа не кончится. Ответ — сколько раз.
    fn edits_until_over(&self, awaited: &Awaited) -> u64 {
        let deadline = Instant::now() + RESTLESS_AT_MOST;
        let mut number = 0;
        while !self.state(awaited).is_over() {
            assert!(
                Instant::now() < deadline,
                "пока человек правит, работа не кончается никогда"
            );
            number += 1;
            self.nudges(number);
            std::thread::sleep(RESTLESS_EVERY);
        }
        u64::from(number)
    }

    /// Запоминает мир таким, каким его оставил человек.
    fn looks(&self, before: &Project) -> Told {
        let documents = self.documents();
        Told {
            by_hand: changed(before, &documents[&VariantId::MAIN]).unwrap(),
            documents,
            revision: self.bench.host.revision().0,
            files: self.files(),
        }
    }

    /// Всё, что лежит в папках службы.
    fn files(&self) -> Listing {
        let mut all = Listing::new();
        gather(self.folder.path(), &mut all);
        for folder in &self.midst.watched {
            gather(folder, &mut all);
        }
        all
    }

    /// Исход назван, и это тот исход, который здесь возможен.
    fn expects(&self, change: Change, end: &JobState) {
        let is_about_project = self.own.is_about_project();
        if let JobState::Failed { refusal } = end {
            let why = refusal.reason.as_deref();
            let why = why.or_else(|| refusal.missing_right.map(|_| "нет права"));
            assert!(why.is_some(), "отказ без причины: {refusal:?}");
            assert_ne!(why, Some(reasons::CRASHED), "служба упала: {refusal:?}");
        }
        let is_done = matches!(end, JobState::Done { .. });
        match change {
            // Отказались или сделали остальное — решает служба, а решённое рукой сверят ниже.
            Change::ByHand => assert_ne!(*end, JobState::Cancelled, "просьбу никто не снимал"),
            Change::Beside | Change::Variant => {
                assert!(is_done, "постороннее помешало: {end:?}");
            }
            Change::Project if is_about_project => {
                assert!(!is_done, "работа о прежнем проекте удалась: {end:?}");
            }
            Change::Right => assert!(!is_done, "без права удалась: {end:?}"),
            Change::Stopped => assert_eq!(*end, JobState::Cancelled),
            // Чем именно кончится, решает служба: важно, что исход назван и мир цел.
            Change::Project
            | Change::Undone
            | Change::Swapped
            | Change::Removed
            | Change::Held
            | Change::Restless => {}
        }
        if self.asker == Asker::Window {
            assert_ne!(*end, JobState::Outdated, "окно такого ответа не понимает");
        }
    }

    /// Решённое человеком цело, лишнего нет.
    fn is_kept(&self, change: Change, told: &Told, end: &JobState, restless: u64) {
        let is_done = matches!(end, JobState::Done { .. });
        let now = self.documents();
        let other = told.documents.keys().filter(|own| **own != VariantId::MAIN);
        for variant in other {
            let told = &told.documents[variant];
            let touched = changed(told, &now[variant]).unwrap();
            assert!(touched.is_empty(), "тронули чужую ветку: {touched:?}");
        }
        let edits = self.bench.host.revision().0 - told.revision - restless;
        let allowed = u64::from(is_done);
        assert!(edits <= allowed, "правок вышло {edits}, а исход {end:?}");
        let touched = changed(&told.documents[&VariantId::MAIN], &now[&VariantId::MAIN]).unwrap();
        if !is_done && restless == 0 {
            assert!(
                touched.is_empty(),
                "работы не приняли, а в монтаже {touched:?}"
            );
        }
        for own in &told.by_hand {
            let lost = touched
                .iter()
                .find(|now| is_same_place(&now.field, &own.field));
            assert!(
                restless > 0 || lost.is_none(),
                "решённое рукой переписали: {own:?} стало {lost:?}"
            );
        }
        self.leaves_no_trace(change, told, is_done);
    }

    /// Пометки о черновиках стирают в стороне, поэтому следов ждут, пока их не станет.
    fn leaves_no_trace(&self, change: Change, told: &Told, is_done: bool) {
        let extra = || -> Vec<PathBuf> {
            let now = self.files();
            let all: BTreeSet<&PathBuf> = now.keys().chain(told.files.keys()).collect();
            let is_left = |path: &&PathBuf| match is_draft(path) {
                true => now.contains_key(*path),
                // Готовому место есть. А не приняли работу — всё лежит так, как лежало.
                false => !is_done && now.get(*path) != told.files.get(*path),
            };
            let mut left: Vec<_> = all.into_iter().filter(is_left).cloned().collect();
            let mut noted = Listing::new();
            gather(self.book.path(), &mut noted);
            // Замок книги живёт вместе с программой.
            left.extend(noted.into_keys().filter(|path| !path.ends_with("lock")));
            left
        };
        let deadline = Instant::now() + PATIENCE;
        while !extra().is_empty() {
            assert!(Instant::now() < deadline, "остались следы: {:?}", extra());
            std::thread::sleep(Duration::from_millis(1));
        }
        if matches!(change, Change::Swapped | Change::Held) {
            let now = self.files();
            for file in &self.read {
                let (now, told) = (now.get(file), told.files.get(file));
                assert!(now == told, "тронули файл человека: {}", file.display());
            }
        }
    }

    /// Итог лёг одной записью: одна отмена возвращает ровно то, что было до него.
    fn is_undone_at_once(&self, change: Change, told: &Told, end: &JobState, link: Link) {
        let is_step = self.own.capability.history == HistoryEffect::OneStep;
        let is_edited = self.bench.host.revision().0 > told.revision;
        let is_done = matches!(end, JobState::Done { .. });
        let is_there = !matches!(change, Change::Restless | Change::Project | Change::Variant);
        if !(is_step && is_edited && is_done && is_there) {
            return;
        }
        self.bench.undoes_of(link);
        let now = self.document_of(VariantId::MAIN);
        let left = changed(&told.documents[&VariantId::MAIN], &now).unwrap();
        assert!(left.is_empty(), "одна отмена вернула не всё: {left:?}");
    }

    /// Ни одну работу не взяли дважды, и повторяли её, только когда есть что повторять.
    fn is_made_once(&self, change: Change, end: &JobState) {
        std::thread::sleep(QUIET);
        let made = self.halt.made();
        let distinct: BTreeSet<u64> = made.iter().map(|job| job.0).collect();
        assert_eq!(
            distinct.len(),
            made.len(),
            "работу исполнили дважды: {made:?}"
        );
        let is_about_it = matches!(change, Change::ByHand | Change::Undone | Change::Restless);
        let may_repeat = self.asker == Asker::Window && is_about_it;
        assert!(
            may_repeat || made.len() == 1,
            "одна просьба, а работ {}: {end:?}",
            made.len()
        );
        let left = self.bench.host.unfinished_jobs(&[&self.own.capability.id]);
        let left: Vec<_> = left.iter().filter(|job| job.owner.is_some()).collect();
        assert!(left.is_empty(), "после конца что-то ещё идёт: {left:?}");
    }
}

/// Кладёт в `folder` копии файлов, которые читает служба, и ведёт к ним и монтаж, и просьбу. Сами файлы общие у всех проверок: менять их нельзя.
fn lends(stage: &mut crate::session::works::proof::Stage, folder: &TempDir) -> Vec<PathBuf> {
    let sources = stage.film.media_sources().iter();
    let mut named: BTreeSet<String> = sources
        .filter_map(|source| source.asset_path().map(str::to_owned))
        .collect();
    paths_in(&stage.input, &mut named);
    let mut moved = BTreeMap::new();
    for (number, path) in named.into_iter().enumerate() {
        let name = PathBuf::from(&path);
        let name = name.file_name().unwrap_or_default().to_string_lossy();
        let own = folder.file(&format!("{number}-{name}"));
        let real = match Path::new(&path).is_file() {
            true => PathBuf::from(&path),
            // Выдуманный файл ни прочесть, ни подменить: на его место встаёт настоящее видео.
            false => filmed(),
        };
        std::fs::copy(real, &own).unwrap();
        moved.insert(path, own.to_string_lossy().into_owned());
    }
    stage.film = relocated(&stage.film, &moved).unwrap();
    relocate(&mut stage.input, &moved);
    moved.into_values().map(PathBuf::from).collect()
}

/// Двадцать секунд видео: столько длится и ролик, которого на диске нет.
fn filmed() -> PathBuf {
    media(
        "works-filmed.mp4",
        "-f lavfi -i color=gray:s=1920x1080:r=30:d=20 -c:v mpeg4 -q:v 31",
    )
}

/// Полные пути среди значений просьбы.
fn paths_in(value: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::String(text) if text.starts_with('/') => {
            found.insert(text.clone());
        }
        Value::Array(items) => items.iter().for_each(|item| paths_in(item, found)),
        Value::Object(fields) => fields.values().for_each(|item| paths_in(item, found)),
        _ => {}
    }
}

/// Недописанный файл: такое имя ему даёт книга черновиков или тот, кто пишет сам.
fn is_draft(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.starts_with(".fasticreator-draft-") || name.ends_with(".part")
}

fn gather(folder: &Path, all: &mut Listing) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            gather(&path, all);
        } else if let Ok(content) = std::fs::read(&path) {
            all.insert(path, content);
        }
    }
}
