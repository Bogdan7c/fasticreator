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

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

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
        proof::Trial::StandIn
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

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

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
        proof::Trial::StandIn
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

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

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
        proof::Trial::StandIn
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

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

    fn inputs(&self, (): &(), _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, (): &(), _: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        self.gate.pass();
        Ok(craft::Made::told(Default::default()))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::StandIn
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

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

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
        proof::Trial::StandIn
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

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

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
        proof::Trial::StandIn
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
struct Lazy(drafts::Ready, Duration);

impl drafts::Draft for Lazy {
    fn place(&self) -> Option<&std::path::Path> {
        self.0.place()
    }

    fn publish(
        self: Box<Self>,
        last_word: &drafts::LastWord<'_>,
    ) -> Result<drafts::Placed, kernel::NotPublished> {
        std::thread::sleep(self.1);
        self.0.publish(last_word)
    }
}

/// Готовое, которое переезжает долго: стоит оно уже после последнего слова.
struct Slow(drafts::Ready, Gate);

impl drafts::Draft for Slow {
    fn place(&self) -> Option<&std::path::Path> {
        self.0.place()
    }

    fn publish(
        self: Box<Self>,
        last_word: &drafts::LastWord<'_>,
    ) -> Result<drafts::Placed, kernel::NotPublished> {
        let Self(draft, gate) = *self;
        draft.publish(&|| {
            last_word()?;
            gate.pass();
            Ok(())
        })
    }
}

impl Filing {
    fn piece(
        &self,
        errand: &FilingErrand,
        number: u64,
        underway: &underway::Underway<'_>,
    ) -> Result<drafts::Ready, Refusal> {
        let mut place = errand.place.clone();
        place.set_extension(format!("{number}.dat"));
        let place = if errand.by_content {
            drafts::Place::ByContent {
                folder: place.parent().unwrap().to_owned(),
                extension: "dat".to_owned(),
                part: u32::try_from(number).unwrap(),
            }
        } else {
            drafts::Place::Exactly(place)
        };
        if let Some(made) = underway.made_before(&place) {
            return Ok(made);
        }
        let draft = underway.draft(place)?;
        self.written.fetch_add(1, Ordering::SeqCst);
        std::fs::write(draft.path(), format!("piece {number}")).unwrap();
        let draft = draft.seal()?;
        Ok(if errand.is_slow {
            drafts::Ready::of(Slow(draft, self.moves.clone()))
        } else {
            drafts::Ready::of(Lazy(draft, errand.takes))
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

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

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
        proof::Trial::StandIn
    }
}

/// Служба, которая узнаёт о файле новое: услышала в нём тишину.
pub struct Teaching {
    pub gate: Gate,
}

/// Её имя.
pub const TEACHING: &str = "sound.teach";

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
            id: TEACHING,
            summary: "Слышит в файле тишину.",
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

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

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
        proof::Trial::StandIn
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

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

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
        proof::Trial::StandIn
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

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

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
        proof::Trial::StandIn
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

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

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
        proof::Trial::StandIn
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
    /// Эти дела называет первыми, и начатое ради них бросают.
    pub overtaking: Mutex<Vec<&'static str>>,
    /// Начатое стоит, пока не отпустят или не велят остановиться.
    pub holds: AtomicBool,
    /// Упадёт, решая, чего ей не хватает.
    pub is_cursed: AtomicBool,
    /// Кладёт в ключ ревизию: так делать нельзя.
    pub is_fickle: AtomicBool,
    /// Дело зовётся номером клипа, а не тем, что названо входом.
    pub is_deaf: AtomicBool,
    /// Заготавливает только для дорожек, которые слышно, хотя входом этого не называет: на заготовку это не влияет.
    pub is_for_audible: AtomicBool,
    /// Другая служба того же рода.
    pub is_second: AtomicBool,
    /// Берётся за дело для самой новой ветки, а не для главной.
    pub is_for_newest: AtomicBool,
    pub asked: AtomicUsize,
    /// Через сколько просит спросить её снова, ничего не дожидаясь. Просит один раз.
    pub looks_again_in: Mutex<Option<Duration>>,
    /// Пока ворота закрыты, поток служб стоит у неё и до следующего круга не доходит.
    pub stalls: Mutex<Option<Gate>>,
    /// Сколько кругов дошло до неё. Готовые кадры впрок (`cache.prepare`) спрашивают в круге раньше.
    pub rounds: AtomicUsize,
    /// О какой версии документа её спрашивали в последний раз.
    pub seen: AtomicU64,
    /// За что бралась, по порядку.
    pub begun: Mutex<Vec<String>>,
    /// И для какой ветки.
    pub customers: Mutex<Vec<VariantId>>,
    /// Что бросила на полпути.
    pub left: Mutex<Vec<String>>,
}

pub struct StockErrand {
    name: String,
    variant: VariantId,
    clip: crate::model::ids::ClipId,
}

pub const STOCK: &str = "film.stock";
/// Её соседка.
pub const SECOND_STOCK: &str = "film.stock.second";

impl craft::Craft for Stocking {
    type Input = serde_json::Map<String, Value>;
    type Errand = StockErrand;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: if self.0.is_second.load(Ordering::SeqCst) {
                SECOND_STOCK
            } else {
                STOCK
            },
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
        let stalls = stock.stalls.lock().unwrap().clone();
        if let Some(gate) = stalls {
            gate.pass();
        }
        stock.rounds.fetch_add(1, Ordering::SeqCst);
        if !stock.is_open.load(Ordering::SeqCst) {
            return Vec::new();
        }
        let films = &now.open.documents;
        let film = if stock.is_for_newest.load(Ordering::SeqCst) {
            &films[films.len() - 1]
        } else {
            &films[0]
        };
        if let Some(pause) = stock.looks_again_in.lock().unwrap().take() {
            now.memory.attention.looks_again_in(pause);
        }
        stock.asked.fetch_add(1, Ordering::SeqCst);
        stock.seen.store(film.revision.0, Ordering::SeqCst);
        assert!(!stock.is_cursed.load(Ordering::SeqCst), "так падает служба");
        let urgent = stock.urgent.lock().unwrap().clone();
        let overtaking = stock.overtaking.lock().unwrap().clone();
        let is_for_audible = stock.is_for_audible.load(Ordering::SeqCst);
        let tracks = film.document.tracks().iter();
        let tracks = tracks.filter(|own| !is_for_audible || !own.muted());
        let clips = tracks.flat_map(|own| own.clips());
        let clips = clips.filter(|clip| urgent.is_empty() || urgent.contains(&clip.name()));
        let wanted = clips.map(|clip| {
            let mut key = clip.name().to_owned();
            if stock.is_fickle.load(Ordering::SeqCst) {
                key = format!("{key}@{}", film.revision.0);
            }
            if stock.is_deaf.load(Ordering::SeqCst) {
                key = clip.id().value().to_string();
            }
            let wanted = craft::Wanted::new(key, || {
                let errand = StockErrand {
                    name: clip.name().to_owned(),
                    variant: film.variant,
                    clip: clip.id(),
                };
                craft::Ordered::ahead(film.clone(), errand)
            });
            if overtaking.contains(&clip.name()) {
                wanted.overtaking()
            } else {
                wanted
            }
        });
        let mut wanted: Vec<_> = wanted.collect();
        wanted.sort_by_key(|own| !own.overtakes);
        wanted
    }

    /// Она подставная: о ней никто не спрашивает.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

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
        stock.customers.lock().unwrap().push(errand.variant);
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
        proof::Trial::StandIn
    }
}
