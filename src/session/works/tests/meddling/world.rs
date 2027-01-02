//! Один случай: служба над своим монтажом, работа у ворот, перемена и то, что после неё осталось.
use super::{
    super::early::Customer,
    verdict::{Ended, Listing, Told},
    *,
};
use crate::{
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::Place,
    },
    session::works::{
        proof::{halted::Halt, midst::Midst},
        tools::Tools,
    },
};
use document::project_file::{changed, relocate, relocated};
use media_engine::test_support::media;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

/// Столько правят без остановки: дольше срока, который повтор ждёт покоя.
const RESTLESS_FOR: Duration = Duration::from_secs(4);
/// Пауза между такими правками: меньше покоя, которого ждёт повтор.
const RESTLESS_EVERY: Duration = Duration::from_millis(20);
/// Столько ждут, не попросят ли снятое ещё раз: дольше покоя, после которого повторяют.
const NOT_ASKED_AGAIN: Duration = Duration::from_millis(400);
/// Имя программы, которая просит.
const PROGRAM: &str = "meddled";

pub(super) struct World<'a> {
    pub own: &'a Subject,
    pub bench: Bench,
    pub halt: Halt,
    pub asker: Asker,
    input: Value,
    pub midst: Midst,
    /// Здесь лежат копии файлов, которые читает служба: их подменяют и убирают.
    folder: TempDir,
    /// Книга черновиков: после любого конца в ней не остаётся ни одной пометки.
    book: TempDir,
    /// Сами эти файлы.
    pub read: Vec<PathBuf>,
    /// Память служб этого мира.
    pub tools: Tools,
}

/// Кто ещё служит в этом мире.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Company {
    /// Никого: остальным до перемены дела нет.
    Alone,
    /// Все. Сами они за дело не берутся, но на чтения отвечают: об одной работе рассказывает иногда и соседняя служба.
    Everyone,
}

/// Как идёт работа, которой никто не мешает.
#[derive(Clone, Copy, Debug)]
pub(super) struct Calm {
    /// Сколько раз служба обратилась к своей работе.
    pub steps: usize,
    /// Сколько раз прозвучало последнее слово.
    pub last_words: usize,
    /// Отдают ли готовое ядру. Заменивший файл рассказывает о сделанном, и отвергнуть этого уже нельзя.
    pub is_handed_in: bool,
}

/// Просьба, которой ждут.
pub(super) enum Awaited<'a> {
    Job(JobId),
    Ticket {
        ticket: Ticket,
        /// Тот, кто за неё держится: он и повторяет её, пока жив.
        _window: Customer<'a>,
    },
}

impl<'a> World<'a> {
    pub fn of(own: &'a Subject, moment: Moment, asker: Asker, company: Company) -> Self {
        let served = own.served();
        let (Trial::On(stage) | Trial::Beside(stage)) = served.own.trial() else {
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
        let mut served = vec![(served.halted)(&halt)];
        if company == Company::Everyone {
            let idle = Halt::at(Moment::Nowhere);
            let others = services::all().into_iter();
            let others = others.filter(|other| other.own.capability().id != own.capability.id);
            served.extend(others.map(|other| (other.halted)(&idle)));
        }
        let (_, media, track) = spoken_film();
        let ground = Ground {
            limits: ClientSettings::default(),
            film: (stage.film, media, track),
            served,
            chosen: stage.settings,
        };
        let mut tools = stage.tools;
        tools.drafts = DraftBook::at(book.path().to_owned());
        Self {
            own,
            tools: tools.clone(),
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

    /// Ведёт работу, которой никто не мешает. Своих файлов служба при этом не тронет, не спросив последнего слова: без него просьбу, снятую под самый конец, не услышал бы никто.
    pub fn is_left_in_peace(self) -> Calm {
        let before = self.files();
        let (_, awaited) = self.asks();
        let state = self.end(&awaited);
        assert!(
            matches!(state, JobState::Done { .. }),
            "ей никто не мешал, а она {state:?}"
        );
        let now = self.files();
        let mut touched = before.iter();
        let touched = touched.find(|(path, content)| now.get(*path) != Some(*content));
        let last_words = self.halt.last_words();
        if let Some((path, _)) = touched {
            assert!(
                last_words > 0,
                "{path:?} уже не тот, а последнего слова перед этим не спросили"
            );
        }
        Calm {
            steps: self.halt.steps(),
            last_words,
            is_handed_in: self.halt.is_handed_in(),
        }
    }

    /// Ждёт, пока работа встанет у ворот. `false` — кончилась раньше: сколько раз она обратится к своему делу, зависит и от часов.
    fn stands_at_the_gate(&self, awaited: &Awaited<'_>) -> bool {
        let deadline = Instant::now() + PATIENCE;
        while !self.halt.is_reached() {
            if self.state(awaited).is_over() {
                return self.halt.is_reached();
            }
            assert!(Instant::now() < deadline, "до ворот работа не дошла");
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }

    /// Ведёт случай от просьбы до конца и сверяет всё, что обещано каждому. Ответ — дошла ли работа до названного места: иначе проверено не было ничего.
    pub fn meets(self, moment: Moment, change: Change, case: usize) -> bool {
        if change == Change::Undone {
            self.edits_what_it_will_undo();
        }
        let files_before = self.files();
        let is_about_readings = change == Change::Fallen;
        let silent = is_about_readings.then(|| self.readings());
        let (link, awaited) = self.asks();
        if !self.stands_at_the_gate(&awaited) {
            return false;
        }
        let busy = is_about_readings.then(|| self.readings());
        let before = self.document_of(VariantId::MAIN);
        let other = self.changes((change, case), link, &awaited);
        let told = self.looks(&before, files_before);
        self.halt.open();
        let edits = match change {
            Change::Restless | Change::RestlessGivenUp => self.edits_without_a_pause(&awaited),
            _ => 0,
        };
        if change == Change::RestlessGivenUp {
            self.gives_up_for_good(&awaited);
        }
        let state = self.end(&awaited);
        let (id, asker) = (&self.own.capability.id, self.asker);
        println!("{change:?} {case}: {id}, {asker:?}: {state:?}");
        let ended = Ended {
            change,
            moment,
            state,
            link,
            edits,
        };
        self.judges(&told, &ended);
        if let (Some(silent), Some(mut busy)) = (silent, busy) {
            let done = self.own.said_when_done();
            busy.retain(|said| !silent.contains(said) && !done.contains(said));
            // За брошенное просьбой служба в программе берётся и сама. Здесь ей этого не давали, чтобы не смешать счёт правок.
            self.halt.lets_it_begin();
            self.bench.engine.attention().stir();
            self.says_no_longer(&busy);
        }
        if let Some(other) = other {
            let touched = changed(&other, &self.document_of(VariantId::MAIN)).unwrap();
            assert!(touched.is_empty(), "тронули другой проект: {touched:?}");
        }
        true
    }

    pub fn revision(&self) -> u64 {
        self.bench.host.revision().0
    }

    pub fn document_of(&self, variant: VariantId) -> Project {
        let all = self.bench.host.everywhere().documents;
        let own = all.into_iter().find(|own| own.variant == variant);
        own.expect("ветка на месте").document
    }

    pub fn documents(&self) -> BTreeMap<VariantId, Project> {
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

    pub fn asks(&self) -> (Link, Awaited<'_>) {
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
                let ticket = window.clerk.pursue(action, self.pursuit());
                (
                    bench.owner,
                    Awaited::Ticket {
                        ticket,
                        _window: window,
                    },
                )
            }
        }
    }

    /// Как окно повторяет такую просьбу. Служба, которой важно, что её просят снова, принимает во входе имя прежней просьбы.
    fn pursuit(&self) -> Pursuit {
        const REPEATS: &str = "repeats";
        let fields = &self.own.capability.input["properties"];
        Pursuit {
            variant: VariantId::MAIN,
            former: match fields.get(REPEATS) {
                Some(_) => Former::NamedIn(REPEATS),
                None => Former::Unnamed,
            },
        }
    }

    fn state(&self, awaited: &Awaited<'_>) -> JobState {
        match awaited {
            Awaited::Job(job) => self.bench.job(*job).state,
            // Просьба о нескольких файлах — это заказ, и сам он «готов», чем бы его работы ни кончились. Здесь работа одна.
            Awaited::Ticket { ticket, .. } => {
                ticket.look_at_nth(&self.bench.host.session(), self.bench.owner, 0)
            }
        }
    }

    pub fn end(&self, awaited: &Awaited<'_>) -> JobState {
        self.comes_to_end(|| self.state(awaited))
    }

    pub fn comes_to_end(&self, state: impl Fn() -> JobState) -> JobState {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let state = state();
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
        awaited: &Awaited<'_>,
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
                    // Такой же с виду и того же размера, но другой: совсем непохожий отсеяла бы любая проверка. И переездом, а не записью поверх: так файлы меняет всякий редактор.
                    let mut content = std::fs::read(file).unwrap_or_else(|_| b"other".to_vec());
                    *content.last_mut().unwrap() ^= 1;
                    let beside = file.with_added_extension("new");
                    std::fs::write(&beside, content).unwrap();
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
                Awaited::Ticket { ticket, .. } => ticket.give_up(&bench.host.session(), link),
            },
            Change::Restless | Change::RestlessGivenUp => self.nudges(0),
            Change::Fallen => self.halt.breaks(),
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

    /// Правит без остановки, пока работа не кончится. Просьбе окна кончиться не обязательно, пока правят: она в силе. Ответ — сколько раз.
    fn edits_without_a_pause(&self, awaited: &Awaited<'_>) -> u64 {
        let at_most = match self.asker {
            Asker::Program => PATIENCE,
            Asker::Window => RESTLESS_FOR,
        };
        let began = Instant::now();
        let mut number = 0;
        while !self.state(awaited).is_over() && began.elapsed() < at_most {
            number += 1;
            self.nudges(number);
            std::thread::sleep(RESTLESS_EVERY);
        }
        u64::from(number)
    }

    /// Снимает просьбу, пока она ждёт покоя или повторяется. Кончается она в тот же миг и больше не повторяется. Иная успела кончиться и сама.
    fn gives_up_for_good(&self, awaited: &Awaited<'_>) {
        let Awaited::Ticket { ticket, .. } = awaited else {
            unreachable!("так снимает только окно");
        };
        if self.state(awaited).is_over() {
            return;
        }
        ticket.give_up(&self.bench.host.session(), self.bench.owner);
        let state = self.end(awaited);
        // Последняя попытка могла кончиться и сама, пока её снимали.
        let is_named = match &state {
            JobState::Failed { refusal } => {
                refusal.reason.as_deref() == Some(reasons::DOCUMENT_MOVES_ON)
            }
            JobState::Done { .. } | JobState::Cancelled => true,
            _ => false,
        };
        assert!(is_named, "сняли, а она {state:?}");
        let made = self.halt.made().len();
        std::thread::sleep(NOT_ASKED_AGAIN);
        assert_eq!(self.halt.made().len(), made, "снятое попросили снова");
    }

    /// Запоминает мир таким, каким его оставил человек.
    fn looks(&self, before: &Project, files_before: Listing) -> Told {
        let documents = self.documents();
        let now = &documents[&VariantId::MAIN];
        Told {
            by_hand: changed(before, now).unwrap(),
            former: changed(now, before).unwrap(),
            documents,
            revision: self.revision(),
            files: self.files(),
            files_before,
        }
    }

    /// Пометки в книге черновиков. Замок книги живёт вместе с программой.
    pub fn noted_drafts(&self) -> impl Iterator<Item = PathBuf> + use<> {
        let mut noted = Listing::new();
        gather(self.book.path(), &mut noted);
        noted.into_keys().filter(|path| !path.ends_with("lock"))
    }

    /// Всё, что лежит в папках службы.
    pub fn files(&self) -> Listing {
        let mut all = Listing::new();
        gather(self.folder.path(), &mut all);
        for folder in &self.midst.watched {
            gather(folder, &mut all);
        }
        all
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
