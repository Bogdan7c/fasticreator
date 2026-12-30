//! Службы-подставы: каждая ведёт себя так, как настоящая ведёт себя раз в год.
use super::*;
use crate::model::{media::MediaContentKey, project::Place};
use kernel::WhileInHand;
use std::path::PathBuf;

/// Служба, которая сама не кончает никогда: слушает монтаж, пока он звучит так же.
pub struct Listening;

impl craft::Craft for Listening {
    type Input = serde_json::Map<String, Value>;
    type Errand = TrackId;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "sound.listen",
            summary: "Слушает, пока не остановят.",
            occupation: craft::Occupation::Helpers,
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
        Ok(craft::Made::Told(Default::default()))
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
        Ok(craft::Made::Told(Default::default()))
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
        Ok(craft::Made::Told(Default::default()))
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
        Ok(craft::Made::Told(Default::default()))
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
        Ok(craft::Made::Told(Default::default()))
    }
}

/// Служба, которая пишет файл. Просят о нём так: `place` — куда, `pieces` — сколько кусков (они встают по одному), `is_slow` — стоять ли у ворот и
/// на самом переезде.
pub struct Filing {
    pub ready: Gate,
    pub moves: Gate,
}

pub struct FilingErrand {
    place: PathBuf,
    pieces: u64,
    is_slow: bool,
    track: TrackId,
}

/// Черновик, который переезжает долго.
struct Slow(drafts::DraftFile, Gate);

impl drafts::Draft for Slow {
    fn publish(self: Box<Self>) -> Result<(), Refusal> {
        let Self(draft, gate) = *self;
        gate.pass();
        Box::new(draft).publish()
    }
}

impl craft::Craft for Filing {
    type Input = serde_json::Map<String, Value>;
    type Errand = FilingErrand;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "file.write",
            summary: "Пишет файлы.",
            ..Listening.described()
        }
    }

    fn order(
        &self,
        input: Self::Input,
        asking: &Asking<'_>,
    ) -> Result<craft::Ordered<FilingErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let errand = FilingErrand {
            place: input["place"].as_str().unwrap().into(),
            pieces: input.get("pieces").and_then(Value::as_u64).unwrap_or(1),
            is_slow: input.get("is_slow").is_some(),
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
        let piece = |number: u64| -> Result<Box<dyn drafts::Draft>, Refusal> {
            let mut name = errand.place.clone();
            name.set_extension(format!("{number}.dat"));
            let draft = drafts::DraftFile::beside(&name)?;
            std::fs::write(draft.path(), format!("piece {number}")).unwrap();
            Ok(if errand.is_slow {
                Box::new(Slow(draft, self.moves.clone()))
            } else {
                Box::new(draft)
            })
        };
        for number in 1..errand.pieces {
            underway.publish(vec![piece(number)?])?;
        }
        let last = piece(errand.pieces)?;
        self.ready.pass();
        Ok(craft::Made::Files(craft::Files {
            drafts: vec![last],
            told: serde_json::Map::from_iter([("pieces".to_owned(), json!(errand.pieces))]),
        }))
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
        Ok(craft::Made::Learned(craft::Answers {
            seen: errand.known.clone(),
            known: errand.known.with_heard(heard),
            told: serde_json::Map::from_iter([("files".to_owned(), json!(1))]),
        }))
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
        Ok(craft::Made::Edit(craft::Edit {
            place: Place::MAIN,
            while_in_hand: WhileInHand::Waits,
            told: Box::new(|_| Default::default()),
            last_look: Box::new(move || {
                // Сдаёт и в сотый раз тот же род занятости.
                assert_eq!(std::thread::current().name(), Some("works-helpers"));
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
}
