//! `speech.transcribe`: речь монтажа текстом. `speech.stop`: слушать новое больше не надо.
//!
//! Просьба включает желание, и дальше текст догоняет правки сам: служба видит, что в монтаже появилось неуслышанное, и берётся за него снова. Работа при этом одна и короткая: она
//! кончается, когда всё нужное известно. Что именно нужно, решает она сама, а не [`Craft::wanted`]: для этого собирают план монтажа, а он дорог.
//!
//! Моделей нет — работа отказывает и говорит, что скачать: сама она в сеть не ходит.
mod known;
mod words;

pub use known::Speech;

use crate::session::works::asker::{Asker, Whose};
use crate::{
    engine::{
        automation::SoundAutomation,
        cache_care::CacheKind,
        plan::PlaybackPlan,
        ports::input,
        speech::{ListeningMeans, SpeechListening, SpeechMaterial, SpokenMontage},
    },
    model::{
        ids::MediaId,
        knowledge::Knowledge,
        project::{Project, SequenceId},
        time::Time,
    },
    session::{
        services::models::absent,
        works::{
            KnownModels,
            craft::{
                About, Asking, Craft, Described, Inputs, Made, Occupation, Ordered, SignsOfLife,
                Telling, Wanted,
            },
            standing::Situation,
            tools::{Chosen, Memory},
            underway::{Underway, left},
        },
    },
};
use kernel::{Frozen, Reading, ReadingAsked, Warrant, reasons};
use known::{Asked, InHands, Settled, SpeechOrder, Talk, View};
use media_engine::{
    Neural, SeenFile,
    error::EngineError,
    transcript::{Listener, ListeningTurn, Sign, SpeechProgress},
};
use model_store::{Catalogue, Model, Presence};
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Map;
use std::{
    cell::OnceCell,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

pub const TRANSCRIBE: &str = "speech.transcribe";
pub const STOP: &str = "speech.stop";

/// Модель из настроек. Нет такой или не выбирали — берётся первая в каталоге, самая точная.
pub fn chosen_model<'a>(catalogue: &'a Catalogue, name: Option<&str>) -> &'a Model {
    let known = name.and_then(|name| catalogue.speech.iter().find(|model| model.id == name));
    known.unwrap_or(&catalogue.speech[0])
}

/// Чем слушать при этих настройках. Слова ищут, только когда есть чем.
fn listener(models: &KnownModels, settings: &Chosen, shelf: PathBuf) -> Listener {
    let catalogue = models.catalogue();
    let model = chosen_model(catalogue, settings.media.speech_model.as_deref());
    let has_words = models.presence(&catalogue.words) == Presence::Ready;
    Listener {
        model: model.id.clone(),
        files: models.folder(model),
        words: has_words.then(|| models.folder(&catalogue.words)),
        shelf,
    }
}

/// Показанная ветка первой: её текст нужнее.
fn shown_first(mut documents: Vec<Frozen>, shown: Option<VariantId>) -> Vec<Frozen> {
    documents.sort_by_key(|frozen| Some(frozen.variant) != shown);
    documents
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
// Полей нет, и схема обязана сказать это прямо: список полей клиенты читают не проверяя.
#[schemars(extend("properties" = {}))]
pub struct TranscribeInput {}

pub struct ListenErrand {
    talk: Talk,
    cause: Cause,
}

enum Cause {
    /// Попросили. Здесь каждая ветка в миг просьбы.
    Asked(Vec<Frozen>),
    /// Служба взялась сама, и чего хотят, она уже запомнила. Здесь — на чьём праве.
    Ahead(Option<Warrant>),
}

pub(super) struct Transcribe;

impl Transcribe {
    /// Просьба: включает желание. Моделям положено быть на месте, а были ли они там минуту назад, не важно — на диск идут сейчас.
    fn begin<'a>(
        talk: Talk,
        documents: Vec<Frozen>,
        underway: &'a Underway<'_>,
    ) -> Result<InHands<'a>, Unheard> {
        let tools = underway.tools();
        let catalogue = tools.models.known().catalogue();
        let settings = underway.settings();
        let model = chosen_model(catalogue, settings.media.speech_model.as_deref());
        let needed = [model, &catalogue.words];
        let are_here = needed.map(|model| tools.models.look_at(model) == Presence::Ready);
        let known = tools.models.known();
        if are_here != [true; 2] {
            let refusal = absent(reasons::SPEECH_MODEL_MISSING, needed, known);
            return Err(Unheard::Failed(refusal));
        }
        // Права программы уже нет, пока просьба ждала очереди: слушать не за кого.
        let asker = Asker::of(underway).ok_or(Unheard::Stopped)?;
        let speech = &tools.media.memory.speech;
        let project = documents.first().map(|frozen| frozen.project);
        let heard = project.map_or(0, |project| tools.heard.in_project(project).version());
        let view = View::new(documents, heard, listener(known, settings, speech.shelf()));
        speech.begin(talk, view, asker).ok_or(Unheard::CalledOff)
    }

    /// Собирает монтаж каждой ветки и говорит, какие места каких файлов слушать. Заказа не взяли — слово не в силе или дело у другого, и на этом всё кончено.
    fn order_needs(
        own: (Talk, ListeningTurn),
        asked: &Asked,
        underway: &Underway<'_>,
    ) -> Result<(), Unheard> {
        let tools = underway.tools();
        let speech = &tools.media.memory.speech;
        let near = tools.attention.looked_at().moment;
        let mut order = SpeechOrder {
            needs: Vec::new(),
            files: Vec::new(),
            material: SpeechMaterial::Absent,
            lost: HashMap::new(),
        };
        for (at, frozen) in asked.view.documents.iter().enumerate() {
            let is_shown = at == 0;
            let (here, lost) = look_at_files(&frozen.document, speech.ear());
            order.files.extend(here);
            let document = frozen.knowledge.hear(&frozen.document);
            let hearing = tools.heard.in_project(frozen.project);
            // Открытая графика может и не стоять в главном монтаже, а читают сейчас её.
            let opened = document.open_sequence();
            let places = [
                Some(opened),
                (opened != SequenceId::Root).then_some(SequenceId::Root),
            ];
            for (at, place) in places.into_iter().flatten().enumerate() {
                let montage = document.opened_at(place);
                let montage = montage.map_err(|_| Refusal::new(RefusalCode::NotFound))?;
                let plan = plan_of(&montage)?;
                let automation = SoundAutomation::of(&plan, &hearing);
                let spoken = SpokenMontage::new(&plan, &automation, &lost, document.speech_fixes());
                let is_read = is_shown && at == 0;
                let own = spoken.needs(if is_read { near } else { Time::ZERO });
                if is_read {
                    order.material = SpeechMaterial::of(&spoken, &own);
                }
                order.needs.extend(own);
            }
            order.lost.insert(frozen.variant, Arc::new(lost));
        }
        let is_taken = speech.orders(own, asked, order);
        is_taken.then_some(()).ok_or(Unheard::CalledOff)
    }

    /// Слушает, пока не станет известно всё, чего хотят, и пока это слово в силе.
    fn listen(talk: Talk, underway: &Underway<'_>) -> Result<(), Unheard> {
        let tools = underway.tools();
        let speech = &tools.media.memory.speech;
        let neural = OnceCell::new();
        let network = || {
            if let Some(neural) = neural.get() {
                return Ok(Neural::clone(neural));
            }
            let kit = underway.kit();
            // Видеокарты нет — слушать нечем: для человека это то же, что и сеть, которая не пошла.
            let kit = kit.map_err(|why| EngineError::Neural(format!("{:?}", why.reason).into()))?;
            Ok(neural.get_or_init(|| kit.neural).clone())
        };
        let steps = underway.steps();
        // Очистка обычно коротка, но и она может зависнуть на диске. Работу уже бросают — ждать полку незачем: расслышанное запишет следующий, кто сядет слушать.
        let is_left = || steps.should_stop() || !speech.is_in_force(talk);
        let on_shelf = |write: &mut dyn FnMut()| {
            let writing = tools.media.cache.write(CacheKind::Transcripts, &is_left);
            if writing.is_some() {
                write();
            }
            writing.is_some()
        };
        let means = ListeningMeans {
            network: &network,
            on_shelf: &on_shelf,
        };
        // Пока работа ждала очереди, хотеть могли и перестать.
        let mut asked = speech.news(talk, None).ok_or(Unheard::CalledOff)?;
        // С этого мига дело у нас, и пока оно у нас, другого слушателя нет.
        let turn = speech.takes_over(talk).ok_or(Unheard::CalledOff)?;
        Self::order_needs((talk, turn), &asked, underway)?;
        loop {
            let mut trouble = None;
            let mut watch = |sign: Sign| {
                if sign.is_alive {
                    underway.step();
                    underway.report_in_loop(sign.share);
                }
                // Правка посреди дела ничего не бросает: дослушивают начатое, а берутся дальше уже за нужное теперь.
                if let Some(news) = speech.news(talk, Some(&asked)) {
                    trouble = Self::order_needs((talk, turn), &news, underway).err();
                    asked = news;
                }
                trouble.is_none() && !is_left()
            };
            let is_ours = speech.ear().listen(turn, &means, &mut watch);
            if let Some(why) = trouble {
                return Err(why);
            }
            if underway.should_stop() {
                return Err(Unheard::Stopped);
            }
            if !is_ours || !speech.is_in_force(talk) {
                return Err(Unheard::CalledOff);
            }
            let why = match speech.progress() {
                Some(SpeechProgress::Failed(error)) => Some(Self::refusal(&error, &asked)),
                _ => None,
            };
            match speech.settle(talk, &asked, why) {
                Settled::ThereIsNews => {}
                Settled::CalledOff => return Err(Unheard::CalledOff),
                Settled::Done => return Ok(()),
                Settled::Failed(refusal) => return Err(Unheard::Failed(refusal)),
            }
        }
    }

    /// Почему не вышло. В отказе ни слов, ни путей: только который файл.
    fn refusal(error: &EngineError, asked: &Asked) -> Refusal {
        eprintln!("Речь не расслышана: {error}");
        match error {
            EngineError::Neural(_) => {
                Refusal::new(RefusalCode::Failed).because(reasons::SPEECH_NOT_RUN)
            }
            error => {
                let shown = asked.view.documents.first();
                shown.map_or_else(
                    || input::engine_failed(error),
                    |frozen| input::engine_failed_in(&frozen.document, error),
                )
            }
        }
    }
}

impl Craft for Transcribe {
    type Input = TranscribeInput;
    type Errand = ListenErrand;

    fn described(&self) -> Described {
        Described {
            id: TRANSCRIBE,
            summary: "Переводит речь монтажа в текст, от плейхеда к краям, и дальше догоняет правки сам: до `speech.stop`, до другого проекта или до другой модели в настройках. Кончается, \
                      когда расслышано всё, что есть сейчас. Музыку не слушает. Слова отдаёт чтение `speech.words`, ход — `speech.status`. Модели не скачаны — отказ называет готовый \
                      вход для `models.fetch`.",
            doing: "Transcribing speech",
            occupation: Occupation::Ahead("speech"),
            signs: SignsOfLife::Given,
            about: About::Project,
            // Расчёт для проекта, а его итог — слова монтажа.
            rights: &[Right::EditDirectly, Right::ReadContent],
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                reasons::SPEECH_MODEL_MISSING,
                reasons::SPEECH_NOT_RUN,
                reasons::SPEECH_STOPPED,
            ],
        }
    }

    fn order(
        &self,
        _: TranscribeInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<ListenErrand>, Refusal> {
        let errand = ListenErrand {
            talk: Talk::of(asking.asked.project, asking.number),
            cause: Cause::Asked(asking.everywhere().to_vec()),
        };
        Ok(Ordered::about(asking.frozen()?, errand))
    }

    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, ListenErrand>> {
        let speech = &now.memory.media.speech;
        let documents = shown_first(now.open.documents.clone(), Some(now.open.shown));
        let Some(shown) = documents.first().cloned() else {
            return Vec::new();
        };
        let (project, media) = (now.open.project, &now.settings.media);
        let models = &now.memory.models;
        let heard = now.memory.heard.in_project(project).version();
        let listener = listener(models, now.settings, speech.shelf());
        let model = chosen_model(models.catalogue(), media.speech_model.as_deref());
        let can_listen = models.presence(model) == Presence::Ready;
        let view = View::new(documents, heard, listener);
        let run = speech.follow(project, view, (can_listen, media.gaps));
        let wanted = run.map(|run| {
            let (talk, on_behalf) = (run.talk, run.on_behalf);
            let cause = Cause::Ahead(on_behalf.clone());
            let order = move || Ordered::ahead(shown, ListenErrand { talk, cause });
            Wanted::new(key_of(talk), order).on_behalf(on_behalf)
        });
        wanted.into_iter().collect()
    }

    /// Заход мог упасть и ничего не сказать, а о ходе речи спрашивают всегда.
    fn will_not_retry(&self, key: &str, memory: &Memory, why: &Refusal) {
        let is_own = |talk: Talk| key_of(talk) == key;
        memory.media.speech.is_given_up(is_own, why);
    }

    fn inputs(&self, _: &ListenErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("за монтажом работа следит сама, а итог ничего о нём не говорит")
    }

    fn make(&self, errand: &ListenErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let speech = &underway.tools().media.memory.speech;
        let talk = errand.talk;
        let heard = match &errand.cause {
            Cause::Asked(documents) => {
                Self::begin(talk, documents.clone(), underway).and_then(|in_hands| {
                    let heard = Self::listen(talk, underway);
                    match &heard {
                        Err(Unheard::Stopped) => in_hands.gives_way(),
                        Err(Unheard::Failed(why)) => in_hands.has_failed(why),
                        Ok(()) | Err(Unheard::CalledOff) => {}
                    }
                    heard
                })
            }
            Cause::Ahead(on_behalf) => {
                let heard = Self::listen(talk, underway);
                match &heard {
                    Err(Unheard::Failed(why)) => {
                        speech.gives_up(talk, on_behalf.as_ref(), Some(why));
                    }
                    Err(Unheard::Stopped) => speech.gives_up(talk, on_behalf.as_ref(), None),
                    Ok(()) | Err(Unheard::CalledOff) => {}
                }
                heard
            }
        };
        heard.map_err(|why| match why {
            Unheard::Stopped => left(),
            Unheard::CalledOff => stopped(),
            Unheard::Failed(why) => why,
        })?;
        Ok(Made::told(Map::new()))
    }

    fn readings(&self) -> Vec<Telling> {
        words::readings()
    }

    fn read(&self, asked: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        words::read(asked, memory)
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::fake::trial_of_speech()
    }
}

/// Имя захода: у каждого слова свой.
fn key_of(talk: Talk) -> String {
    format!("{talk:?}")
}

/// Смотрит на файлы источников: какими они лежат на месте сейчас и каких там нет.
fn look_at_files(
    document: &Project,
    ear: &dyn SpeechListening,
) -> (Vec<SeenFile>, HashSet<MediaId>) {
    let (mut here, mut lost) = (Vec::new(), HashSet::new());
    for source in document.media_sources() {
        let path = source.asset_path().map(Path::new);
        match path.and_then(|path| ear.look_at(path)) {
            Some(file) => here.push(file),
            None => {
                lost.insert(source.id());
            }
        }
    }
    (here, lost)
}

/// План монтажа. Не собрался — сказать о речи в нём нечего.
fn plan_of(montage: &Project) -> Result<PlaybackPlan, Refusal> {
    PlaybackPlan::snapshot(montage).map_err(|error| {
        eprintln!("Монтаж не собран, и речи в нём не найти: {error:?}");
        Refusal::new(RefusalCode::Failed).because(reasons::ENGINE_FAILED)
    })
}

/// Слушать велели перестать.
fn stopped() -> Refusal {
    Refusal::new(RefusalCode::NotAllowedHere).because(reasons::SPEECH_STOPPED)
}

/// Почему расслышано не всё.
enum Unheard {
    /// Работу остановили.
    Stopped,
    /// Работа жива, но слушать велели перестать.
    CalledOff,
    Failed(Refusal),
}

impl From<Refusal> for Unheard {
    fn from(why: Refusal) -> Self {
        Self::Failed(why)
    }
}

pub(super) struct StopListening;

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("properties" = {}))]
pub struct StopInput {}

impl Craft for StopListening {
    type Input = StopInput;
    type Errand = Talk;

    fn described(&self) -> Described {
        Described {
            id: STOP,
            summary: "Слушать новое больше не надо: `speech.transcribe` бросают на полуслове, и правок текст не догоняет. Программа прекращает только то, что просила сама, хозяин окна — всё. Расслышанное и скачанное остаётся.",
            doing: "Stopping the transcription",
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::Project,
            // Остановить своё вправе всякий, кто это просил: прав для этого не нужно, как и для `job.cancel`.
            rights: &[],
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[],
        }
    }

    fn order(&self, _: StopInput, asking: &Asking<'_>) -> Result<Ordered<Talk>, Refusal> {
        let talk = Talk::of(asking.asked.project, asking.number);
        Ok(Ordered::about(asking.frozen()?, talk))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    fn inputs(&self, _: &Talk, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("монтажа она не касается")
    }

    fn make(&self, talk: &Talk, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let speech = &underway.tools().media.memory.speech;
        speech.stop(*talk, Whose::stopped_by(underway));
        Ok(Made::told(Map::new()))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::fake::trial_of_stop()
    }
}
