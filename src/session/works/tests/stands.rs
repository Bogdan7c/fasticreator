//! Службы-подставы: каждая ведёт себя так, как настоящая ведёт себя раз в год.
use super::*;
use crate::model::{media::MediaContentKey, project::Place};
use kernel::WhileInHand;
use std::path::PathBuf;

/// Служба, которая ждёт новостей сразу в двух потоках.
pub struct Doubling;

impl craft::Craft for Doubling {
    type Input = serde_json::Map<String, Value>;
    type Errand = ();

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "sound.double",
            signs: craft::SignsOfLife::Unknowable("спит, пока не остановят"),
            ..Listening.described()
        }
    }

    fn order(&self, _: Self::Input, asking: &Asking<'_>) -> Result<craft::Ordered<()>, Refusal> {
        Ok(craft::Ordered::about(asking.frozen()?, ()))
    }

    fn inputs(&self, (): &(), _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, (): &(), underway: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        let sleep = || {
            while !underway.should_stop() {
                underway.wait_for_news();
            }
        };
        std::thread::scope(|both| {
            both.spawn(sleep);
            sleep();
        });
        Err(underway::left())
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::Beside
    }
}

/// Служба, которая сама не кончает никогда: слушает монтаж, пока он звучит так же.
pub struct Listening;

impl craft::Craft for Listening {
    type Input = serde_json::Map<String, Value>;
    type Errand = TrackId;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "sound.listen",
            summary: "Слушает, пока не остановят.",
            doing: "Listening",
            occupation: craft::Occupation::Helpers,
            signs: craft::SignsOfLife::Given,
            about: craft::About::Project,
            rights: &[Right::ReadProject],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Default::default(),
            refusals: &[],
        }
    }

    fn order(
        &self,
        _: Self::Input,
        asking: &Asking<'_>,
    ) -> Result<craft::Ordered<TrackId>, Refusal> {
        let frozen = asking.frozen()?;
        let track = frozen.document.tracks()[0].id();
        Ok(craft::Ordered::about(frozen, track))
    }

    fn inputs(&self, track: &TrackId, document: &Project, _: &Knowledge) -> craft::Inputs {
        let track = document.track(*track);
        let volume = track.map(|track| track.mix().volume.db().to_bits());
        craft::Inputs::of(volume.map(|volume| ("volume".to_owned(), volume)))
    }

    fn make(&self, _: &TrackId, underway: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        while !underway.should_stop() {
            underway.report_in_loop(0.5);
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(craft::Made::told(Default::default()))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::Beside
    }
}

/// Служба, которая падает, сверяя вход: при заказе он ещё сходился.
#[derive(Default)]
pub struct Stumbling {
    pub is_counted: std::sync::atomic::AtomicBool,
}

impl craft::Craft for Stumbling {
    type Input = serde_json::Map<String, Value>;
    type Errand = ();

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "sound.stumble",
            summary: "Падает на сверке.",
            ..Listening.described()
        }
    }

    fn order(&self, _: Self::Input, asking: &Asking<'_>) -> Result<craft::Ordered<()>, Refusal> {
        Ok(craft::Ordered::about(asking.frozen()?, ()))
    }

    fn inputs(&self, (): &(), _: &Project, _: &Knowledge) -> craft::Inputs {
        let is_counted = self.is_counted.load(std::sync::atomic::Ordering::SeqCst);
        assert!(!is_counted, "так падает сверка");
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, (): &(), _: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        self.is_counted
            .store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(craft::Made::told(Default::default()))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::Beside
    }
}

/// Служба, которая не слышит веления остановиться, пока её не отпустят.
pub struct Deaf {
    pub gate: Gate,
}

impl craft::Craft for Deaf {
    type Input = serde_json::Map<String, Value>;
    type Errand = ();

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "sound.ignore",
            summary: "Не останавливается.",
            ..Listening.described()
        }
    }

    fn order(&self, _: Self::Input, asking: &Asking<'_>) -> Result<craft::Ordered<()>, Refusal> {
        Ok(craft::Ordered::about(asking.frozen()?, ()))
    }

    fn inputs(&self, (): &(), _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, (): &(), _: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        self.gate.pass();
        Ok(craft::Made::told(Default::default()))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::Beside
    }
}

/// Служба, которой нужна видеокарта: берётся за дело, когда та свободна, и рисует, пока её держат у ворот.
pub struct Drawing {
    pub gate: Gate,
    /// Сколько раз она бралась рисовать.
    pub drawn: Arc<AtomicUsize>,
}

impl craft::Craft for Drawing {
    type Input = serde_json::Map<String, Value>;
    type Errand = TrackId;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "frame.prepare",
            summary: "Ждёт видеокарту.",
            ..Listening.described()
        }
    }

    fn order(
        &self,
        input: Self::Input,
        asking: &Asking<'_>,
    ) -> Result<craft::Ordered<TrackId>, Refusal> {
        // Она рисует впрок: того, чего ждут, она пропускает вперёд.
        Ok(craft::Ordered {
            priority: Priority::Background,
            ..Listening.order(input, asking)?
        })
    }

    fn inputs(&self, track: &TrackId, document: &Project, known: &Knowledge) -> craft::Inputs {
        Listening.inputs(track, document, known)
    }

    fn make(&self, _: &TrackId, underway: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        if underway.wait_until_free(CALM) {
            self.drawn.fetch_add(1, Ordering::SeqCst);
            self.gate.pass();
        }
        // Остановленной работе ответ не важен: кончится она отменой.
        Ok(craft::Made::told(Default::default()))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::Beside
    }
}

/// Служба, заказ которой составляют долго: стоит у ворот раньше, чем получит номер работы.
pub struct Pondering {
    pub gate: Gate,
}

impl craft::Craft for Pondering {
    type Input = serde_json::Map<String, Value>;
    type Errand = ();

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "sound.ponder",
            summary: "Долго думает над заказом.",
            occupation: craft::Occupation::Files,
            signs: craft::SignsOfLife::Unknowable("спит, пока не остановят"),
            ..Listening.described()
        }
    }

    fn order(&self, _: Self::Input, asking: &Asking<'_>) -> Result<craft::Ordered<()>, Refusal> {
        self.gate.pass();
        Ok(craft::Ordered::about(asking.frozen()?, ()))
    }

    fn inputs(&self, (): &(), _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, (): &(), underway: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        while !underway.should_stop() {
            underway.wait_for_news();
        }
        Ok(craft::Made::told(Default::default()))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::Beside
    }
}

/// Служба, которая пишет файл. Просят о нём так: `place` — куда, `pieces` — сколько кусков (они встают по одному), `is_slow` — стоять ли на самом
/// переезде, `by_content` — назвать ли его по содержимому, `relinks` — поставить ли его источнику вместо голоса, `together` — ставить ли все куски разом, в
/// конце, `takes` — сколько миллисекунд едет каждый.
pub struct Filing {
    pub ready: Gate,
    pub moves: Gate,
    /// Сколько раз файл делали, а не взяли готовым.
    pub written: Arc<AtomicUsize>,
}

pub struct FilingErrand {
    place: PathBuf,
    pieces: u64,
    is_slow: bool,
    by_content: bool,
    relinks: Option<MediaId>,
    is_together: bool,
    takes: Duration,
    track: TrackId,
}

/// Готовое, которое едет столько.
struct Lazy(Box<dyn drafts::Draft>, Duration);

impl drafts::Draft for Lazy {
    fn place(&self) -> Option<&std::path::Path> {
        self.0.place()
    }

    fn publish(self: Box<Self>) -> Result<drafts::Placed, Refusal> {
        std::thread::sleep(self.1);
        self.0.publish()
    }
}

/// Готовое, которое переезжает долго.
struct Slow(Box<dyn drafts::Draft>, Gate);

impl drafts::Draft for Slow {
    fn place(&self) -> Option<&std::path::Path> {
        self.0.place()
    }

    fn publish(self: Box<Self>) -> Result<drafts::Placed, Refusal> {
        let Self(draft, gate) = *self;
        gate.pass();
        draft.publish()
    }
}

impl Filing {
    fn piece(
        &self,
        errand: &FilingErrand,
        number: u64,
        underway: &underway::Underway<'_>,
    ) -> Result<Box<dyn drafts::Draft>, Refusal> {
        let made_for = format!("{} {number}", errand.place.display());
        if let Some(made) = underway.made_before(&made_for) {
            return Ok(Box::new(made));
        }
        let mut place = errand.place.clone();
        place.set_extension(format!("{number}.dat"));
        let place = if errand.by_content {
            drafts::Place::ByContent {
                folder: place.parent().unwrap().to_owned(),
                extension: "dat".to_owned(),
            }
        } else {
            drafts::Place::Exactly(place)
        };
        let draft = underway.draft(place, &made_for)?;
        self.written.fetch_add(1, Ordering::SeqCst);
        std::fs::write(draft.path(), format!("piece {number}")).unwrap();
        let draft = Box::new(draft.seal()?);
        Ok(if errand.is_slow {
            Box::new(Slow(draft, self.moves.clone()))
        } else {
            Box::new(Lazy(draft, errand.takes))
        })
    }
}

impl craft::Craft for Filing {
    type Input = serde_json::Map<String, Value>;
    type Errand = FilingErrand;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "file.write",
            summary: "Пишет файлы.",
            rights: &[Right::EditDirectly],
            ..Listening.described()
        }
    }

    fn order(
        &self,
        input: Self::Input,
        asking: &Asking<'_>,
    ) -> Result<craft::Ordered<FilingErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let is_asked = |name: &str| input.contains_key(name);
        let errand = FilingErrand {
            place: input["place"].as_str().unwrap().into(),
            pieces: input.get("pieces").and_then(Value::as_u64).unwrap_or(1),
            is_slow: is_asked("is_slow"),
            by_content: is_asked("by_content"),
            is_together: is_asked("together"),
            takes: Duration::from_millis(input.get("takes").and_then(Value::as_u64).unwrap_or(0)),
            relinks: is_asked("relinks").then(|| frozen.document.media_sources()[0].id()),
            track: frozen.document.tracks()[0].id(),
        };
        Ok(craft::Ordered::about(frozen, errand))
    }

    fn inputs(
        &self,
        errand: &FilingErrand,
        document: &Project,
        known: &Knowledge,
    ) -> craft::Inputs {
        Listening.inputs(&errand.track, document, known)
    }

    fn make(
        &self,
        errand: &FilingErrand,
        underway: &underway::Underway<'_>,
    ) -> Result<craft::Made, Refusal> {
        let mut ready = Vec::new();
        for number in 1..errand.pieces {
            let piece = self.piece(errand, number, underway)?;
            if errand.is_together {
                ready.push(piece);
            } else {
                underway.publish(vec![piece])?;
            }
        }
        let last = self.piece(errand, errand.pieces, underway)?;
        self.ready.pass();
        let place = last.place().unwrap().to_str().unwrap().to_owned();
        let told = serde_json::Map::from_iter([("pieces".to_owned(), json!(errand.pieces))]);
        let made = match errand.relinks {
            None => craft::Made::told(told),
            Some(media) => craft::Made::edit(craft::Edit {
                place: Place::MAIN,
                while_in_hand: WhileInHand::GoesBeside,
                told: Box::new(move |_| told.clone()),
                completes: None,
                last_look: Box::new(|| Ok(())),
                commands: Box::new(move |batch| {
                    let path = place.clone();
                    batch.take(EditorCommand::RelinkMediaSource { media, path })?;
                    Ok(())
                }),
            }),
        };
        ready.push(last);
        Ok(made.with_files(ready))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::Beside
    }
}

/// Служба, которая узнаёт о файле новое: услышала в нём тишину.
pub struct Teaching {
    pub gate: Gate,
}

pub struct TeachingErrand {
    track: TrackId,
    file: MediaContentKey,
    known: Knowledge,
}

impl craft::Craft for Teaching {
    type Input = serde_json::Map<String, Value>;
    type Errand = TeachingErrand;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "sound.hear",
            summary: "Слушает файл.",
            ..Listening.described()
        }
    }

    fn order(
        &self,
        _: Self::Input,
        asking: &Asking<'_>,
    ) -> Result<craft::Ordered<TeachingErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let errand = TeachingErrand {
            track: frozen.document.tracks()[0].id(),
            file: frozen.document.media_sources()[0].content_key(),
            known: frozen.knowledge.clone(),
        };
        Ok(craft::Ordered::about(frozen, errand))
    }

    fn inputs(
        &self,
        errand: &TeachingErrand,
        document: &Project,
        known: &Knowledge,
    ) -> craft::Inputs {
        Listening.inputs(&errand.track, document, known)
    }

    fn make(
        &self,
        errand: &TeachingErrand,
        _: &underway::Underway<'_>,
    ) -> Result<craft::Made, Refusal> {
        let heard = errand.known.heard().with(errand.file, None);
        self.gate.pass();
        Ok(craft::Made::learned(craft::Answers {
            seen: errand.known.clone(),
            known: errand.known.with_heard(heard),
            told: serde_json::Map::from_iter([("files".to_owned(), json!(1))]),
        }))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::Beside
    }
}

/// Служба, которая перед сдачей смотрит на диск, а он может и зависнуть.
pub struct Lingering {
    pub gate: Gate,
    pub is_dead: Arc<AtomicBool>,
}

impl craft::Craft for Lingering {
    type Input = serde_json::Map<String, Value>;
    type Errand = ();

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "file.linger",
            summary: "Долго сдаёт готовое.",
            rights: &[Right::EditDirectly],
            ..Listening.described()
        }
    }

    fn order(&self, _: Self::Input, asking: &Asking<'_>) -> Result<craft::Ordered<()>, Refusal> {
        Ok(craft::Ordered::about(asking.frozen()?, ()))
    }

    fn inputs(&self, (): &(), _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, (): &(), _: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        let (gate, is_dead) = (self.gate.clone(), Arc::clone(&self.is_dead));
        Ok(craft::Made::edit(craft::Edit {
            place: Place::MAIN,
            while_in_hand: WhileInHand::Waits,
            told: Box::new(|_| Default::default()),
            completes: None,
            last_look: Box::new(move || {
                if is_dead.load(Ordering::SeqCst) {
                    gate.pass();
                }
                Ok(())
            }),
            commands: Box::new(|batch| {
                batch.take(EditorCommand::AddMarker { at: Time::ZERO })?;
                Ok(())
            }),
        }))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::Beside
    }
}

/// Служба с помощником: ждёт, что он скажет, а он не скажет ничего и просьбы остановиться не слышит. Завёл он и своего помощника.
pub struct Helping {
    /// Номера процессов: помощника и того, кого завёл он.
    pub processes: Arc<std::sync::Mutex<Vec<u32>>>,
}

impl craft::Craft for Helping {
    type Input = serde_json::Map<String, Value>;
    type Errand = ();

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "helper.ask",
            summary: "Спрашивает помощника.",
            ..Listening.described()
        }
    }

    fn order(&self, _: Self::Input, asking: &Asking<'_>) -> Result<craft::Ordered<()>, Refusal> {
        Ok(craft::Ordered::about(asking.frozen()?, ()))
    }

    fn inputs(&self, (): &(), _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, (): &(), underway: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        use std::{
            io::{BufRead as _, BufReader},
            process::{Command, Stdio},
        };
        let mut command = Command::new("sh");
        command
            .args(["-c", "sleep 600 & echo $$ $!; wait"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut helper = underway.help(&mut command)?;
        // Попросили по-хорошему, а он не слышит.
        drop(helper.input.take());
        for line in BufReader::new(helper.output.take().unwrap()).lines() {
            let line = line.unwrap();
            let numbers = line.split(' ');
            let numbers = numbers.map(|number| number.parse::<u32>().unwrap());
            self.processes.lock().unwrap().extend(numbers);
        }
        Err(Refusal::new(RefusalCode::Failed))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::Beside
    }
}

/// Служба обо всём проекте: рассказывает, сколько клипов в какой ветке, а метку ставит в главной.
pub struct Surveying;

impl craft::Craft for Surveying {
    type Input = serde_json::Map<String, Value>;
    /// Сколько меток в каждой ветке, главная первой.
    type Errand = Vec<usize>;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "project.survey",
            summary: "Смотрит все ветки.",
            acts_on: ActsOn::Whole,
            rights: &[Right::EditDirectly],
            ..Listening.described()
        }
    }

    fn order(
        &self,
        _: Self::Input,
        asking: &Asking<'_>,
    ) -> Result<craft::Ordered<Vec<usize>>, Refusal> {
        let everywhere = asking.everywhere().iter();
        let markers = everywhere.map(|own| own.document.markers().len());
        Ok(craft::Ordered::about(asking.frozen()?, markers.collect()))
    }

    fn inputs(&self, _: &Vec<usize>, _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей хватает того, что было в миг просьбы")
    }

    fn make(
        &self,
        markers: &Vec<usize>,
        _: &underway::Underway<'_>,
    ) -> Result<craft::Made, Refusal> {
        let told = serde_json::Map::from_iter([("markers".to_owned(), json!(markers))]);
        Ok(craft::Made::edit(craft::Edit {
            place: Place::MAIN,
            while_in_hand: WhileInHand::GoesBeside,
            told: Box::new(move |_| told.clone()),
            completes: None,
            last_look: Box::new(|| Ok(())),
            commands: Box::new(|batch| {
                batch.take(EditorCommand::AddMarker { at: Time::ZERO })?;
                Ok(())
            }),
        }))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::Beside
    }
}

/// Служба, которая забыла назвать вход: рассказывает имя дорожки, а о нём молчит.
pub struct Forgetful;

impl craft::Craft for Forgetful {
    type Input = serde_json::Map<String, Value>;
    type Errand = String;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "track.tell",
            summary: "Рассказывает о дорожке.",
            ..Listening.described()
        }
    }

    fn order(
        &self,
        _: Self::Input,
        asking: &Asking<'_>,
    ) -> Result<craft::Ordered<String>, Refusal> {
        let frozen = asking.frozen()?;
        let track = frozen.document.tracks().first();
        let name = track.map(|track| track.name().to_owned());
        Ok(craft::Ordered::about(frozen, name.unwrap_or_default()))
    }

    fn inputs(&self, _: &String, document: &Project, known: &Knowledge) -> craft::Inputs {
        let Some(track) = document.tracks().first() else {
            return craft::Inputs::none("дорожек нет");
        };
        Listening.inputs(&track.id(), document, known)
    }

    fn make(&self, name: &String, _: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        let told = serde_json::Map::from_iter([("name".to_owned(), json!(name))]);
        Ok(craft::Made::told(told))
    }

    fn trial(&self) -> proof::Trial {
        proof::Stage::of(spoken_film().0, json!({}))
    }
}

/// Служба, которую никто не просит: заготавливает что-нибудь для каждого клипа и заказывает это себе сама. Дело зовётся именем клипа.
pub struct Stocking(pub Arc<Stock>);

#[derive(Default)]
pub struct Stock {
    /// Взялась ли она за дело. Остальным проверкам её работы ни к чему.
    pub is_open: AtomicBool,
    /// Что у неё не выходит.
    pub spoiled: Mutex<Vec<&'static str>>,
    /// Эти дела важнее остальных: называет только их.
    pub urgent: Mutex<Vec<&'static str>>,
    /// Начатое стоит, пока не отпустят или не велят остановиться.
    pub holds: AtomicBool,
    /// Упадёт, решая, чего ей не хватает.
    pub is_cursed: AtomicBool,
    /// Кладёт в ключ ревизию: так делать нельзя.
    pub is_fickle: AtomicBool,
    pub asked: AtomicUsize,
    /// О какой версии документа её спрашивали в последний раз.
    pub seen: AtomicU64,
    /// За что бралась, по порядку.
    pub begun: Mutex<Vec<String>>,
    /// Что бросила на полпути.
    pub left: Mutex<Vec<String>>,
}

pub struct StockErrand {
    name: String,
    clip: crate::model::ids::ClipId,
}

pub const STOCK: &str = "film.stock";

impl craft::Craft for Stocking {
    type Input = serde_json::Map<String, Value>;
    type Errand = StockErrand;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: STOCK,
            summary: "Заготавливает по куску на клип.",
            doing: "Stocking",
            occupation: craft::Occupation::Ahead("stock"),
            signs: craft::SignsOfLife::Given,
            about: craft::About::Project,
            rights: &[Right::ReadProject],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Default::default(),
            refusals: &[],
        }
    }

    fn order(
        &self,
        _: Self::Input,
        _: &Asking<'_>,
    ) -> Result<craft::Ordered<StockErrand>, Refusal> {
        unreachable!("её никто не просит")
    }

    fn wanted<'a>(&'a self, now: &standing::Situation<'a>) -> Vec<craft::Wanted<'a, StockErrand>> {
        let stock = &self.0;
        if !stock.is_open.load(Ordering::SeqCst) {
            return Vec::new();
        }
        let film = &now.open.documents[0];
        stock.asked.fetch_add(1, Ordering::SeqCst);
        stock.seen.store(film.revision.0, Ordering::SeqCst);
        assert!(!stock.is_cursed.load(Ordering::SeqCst), "так падает служба");
        let urgent = stock.urgent.lock().unwrap().clone();
        let clips = film.document.tracks().iter().flat_map(|own| own.clips());
        let clips = clips.filter(|clip| urgent.is_empty() || urgent.contains(&clip.name()));
        let wanted = clips.map(|clip| {
            let mut key = clip.name().to_owned();
            if stock.is_fickle.load(Ordering::SeqCst) {
                key = format!("{key}@{}", film.revision.0);
            }
            craft::Wanted::new(key, || {
                let (name, clip) = (clip.name().to_owned(), clip.id());
                craft::Ordered::ahead(film.clone(), StockErrand { name, clip })
            })
        });
        wanted.collect()
    }

    fn inputs(&self, errand: &StockErrand, document: &Project, _: &Knowledge) -> craft::Inputs {
        let clip = document.clip(errand.clip);
        craft::Inputs::of(clip.map(|clip| (clip.name().to_owned(), 1)))
    }

    fn make(
        &self,
        errand: &StockErrand,
        underway: &underway::Underway<'_>,
    ) -> Result<craft::Made, Refusal> {
        let stock = &self.0;
        stock.begun.lock().unwrap().push(errand.name.clone());
        while stock.holds.load(Ordering::SeqCst) {
            if underway.should_stop() {
                stock.left.lock().unwrap().push(errand.name.clone());
                return Err(underway::left());
            }
            underway.report_in_loop(0.5);
            std::thread::sleep(Duration::from_millis(1));
        }
        let spoiled = stock.spoiled.lock().unwrap();
        if spoiled.contains(&errand.name.as_str()) {
            return Err(Refusal::new(RefusalCode::Failed).because(reasons::RESULT_NOT_STORED));
        }
        Ok(craft::Made::told(Default::default()))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::Beside
    }
}
