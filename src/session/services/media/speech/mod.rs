//! `speech.transcribe`: речь монтажа текстом. `speech.stop`: слушать новое больше не надо.
//!
//! Просьба включает желание, и дальше текст догоняет правки сам: служба видит, что в монтаже появилось неуслышанное, и берётся за него снова. Работа при этом одна и короткая: она
//! кончается, когда всё нужное известно. Что именно нужно, решает она сама, а не [`Craft::wanted`]: для этого собирают план монтажа, а он дорог.
//!
//! Моделей нет — работа отказывает и говорит, что скачать: сама она в сеть не ходит.
mod known;
mod words;

pub use known::Speech;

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
        media::MediaSource,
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
use kernel::{Frozen, ProjectTurn, Reading, ReadingAsked, Requester, reasons};
use known::{Asked, Asker, InHands, Run, Settled, View, Whose};
use media_engine::{
    Neural,
    error::EngineError,
    transcript::{Listener, Sign, SpeechProgress},
};
use model_store::{Catalogue, Model, Presence};
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Map;
use std::{
    cell::OnceCell,
    collections::HashSet,
    path::{Path, PathBuf},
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
    project: ProjectTurn,
    cause: Cause,
}

enum Cause {
    /// Попросили. Здесь каждая ветка в миг просьбы.
    Asked(Vec<Frozen>),
    /// Служба взялась сама, и чего хотят, она уже запомнила.
    Ahead(Run),
}

pub(super) struct Transcribe;

impl Transcribe {
    /// Просьба: включает желание. Моделям положено быть на месте, а были ли они там минуту назад, не важно — на диск идут сейчас.
    fn begin<'a>(
        project: ProjectTurn,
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
        let asker = match underway.customer() {
            Some((_, Requester::Program)) => {
                Asker::Program(underway.warrant().ok_or(Unheard::Stopped)?)
            }
            Some((_, Requester::Owner)) | None => Asker::Owner,
        };
        let speech = &tools.media.memory.speech;
        let heard = tools.heard.in_project(project).version();
        let view = View::new(documents, heard, listener(known, settings, speech.shelf()));
        Ok(speech.begin(project, view, asker))
    }

    /// Собирает монтаж каждой ветки и говорит, какие места каких файлов слушать.
    fn order_needs(asked: &Asked, underway: &Underway<'_>) -> Result<(), Refusal> {
        let tools = underway.tools();
        let speech = &tools.media.memory.speech;
        let near = tools.attention.looked_at().moment;
        let mut needs = Vec::new();
        for (at, frozen) in asked.view.documents.iter().enumerate() {
            let is_shown = at == 0;
            let lost = lost_in(&frozen.document, speech.ear());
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
                    speech.learns(SpeechMaterial::of(&spoken, &own), lost.clone());
                }
                needs.extend(own);
            }
        }
        let listener = asked.view.listener.clone();
        speech.ear().want(listener, needs, asked.reach);
        Ok(())
    }

    /// Слушает, пока не станет известно всё, чего хотят. `is_called_off` — велели ли перестать именно этой просьбе.
    fn listen(is_called_off: &dyn Fn() -> bool, underway: &Underway<'_>) -> Result<(), Unheard> {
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
        let on_shelf = |write: &mut dyn FnMut()| {
            // Очистка коротка, а расслышанное пропасть не должно: бросать запись не из-за чего.
            let _writing = tools.media.cache.write(CacheKind::Transcripts, &|| false);
            write();
        };
        let means = ListeningMeans {
            network: &network,
            on_shelf: &on_shelf,
        };
        // Пока работа ждала очереди, хотеть могли и перестать.
        let mut asked = speech.news(None).ok_or(Unheard::CalledOff)?;
        Self::order_needs(&asked, underway).map_err(Unheard::Failed)?;
        loop {
            let mut trouble = None;
            let mut watch = |sign: Sign| {
                if sign.is_alive {
                    underway.step();
                    underway.report_in_loop(sign.share);
                }
                // Правка посреди дела ничего не бросает: дослушивают начатое, а берутся дальше уже за нужное теперь.
                if let Some(news) = speech.news(Some(&asked)) {
                    trouble = Self::order_needs(&news, underway).err();
                    asked = news;
                }
                trouble.is_none() && !underway.should_stop() && !is_called_off()
            };
            speech.ear().listen(&means, &mut watch);
            if let Some(why) = trouble {
                return Err(Unheard::Failed(why));
            }
            if underway.should_stop() {
                return Err(Unheard::Stopped);
            }
            if is_called_off() {
                return Err(Unheard::CalledOff);
            }
            let why = match speech.progress() {
                Some(SpeechProgress::Failed(error)) => Some(Self::refusal(&error, &asked)),
                _ => None,
            };
            match speech.settle(&asked, why) {
                Settled::ThereIsNews => {}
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
            project: asking.asked.project,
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
            let key = format!("{project:?}/{}", run.number);
            let on_behalf = run.on_behalf.clone();
            let cause = Cause::Ahead(run);
            let order = move || Ordered::ahead(shown, ListenErrand { project, cause });
            Wanted::new(key, order).on_behalf(on_behalf)
        });
        wanted.into_iter().collect()
    }

    fn inputs(&self, _: &ListenErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("за монтажом работа следит сама, а итог ничего о нём не говорит")
    }

    fn make(&self, errand: &ListenErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let speech = &underway.tools().media.memory.speech;
        let project = errand.project;
        let heard = match &errand.cause {
            Cause::Asked(documents) => {
                Self::begin(project, documents.clone(), underway).and_then(|in_hands| {
                    let heard = Self::listen(&|| in_hands.is_called_off(), underway);
                    match &heard {
                        Err(Unheard::Stopped) => in_hands.gives_way(),
                        Err(Unheard::Failed(why)) => in_hands.has_failed(why),
                        Ok(()) | Err(Unheard::CalledOff) => {}
                    }
                    heard
                })
            }
            Cause::Ahead(run) => {
                let heard = Self::listen(&|| false, underway);
                match &heard {
                    Err(Unheard::Failed(why)) => speech.gives_up(project, run, Some(why)),
                    Err(Unheard::Stopped | Unheard::CalledOff) => {
                        speech.gives_up(project, run, None);
                    }
                    Ok(()) => {}
                }
                heard
            }
        };
        heard.map_err(|why| match why {
            Unheard::Stopped => left(),
            Unheard::CalledOff => {
                Refusal::new(RefusalCode::NotAllowedHere).because(reasons::SPEECH_STOPPED)
            }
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

/// Источники, файлов которых нет на месте.
fn lost_in(document: &Project, ear: &dyn SpeechListening) -> HashSet<MediaId> {
    let sources = document.media_sources().iter();
    let lost = sources.filter(|source| {
        let path = source.asset_path().map(Path::new);
        path.is_none_or(|path| !ear.is_here(path))
    });
    lost.map(MediaSource::id).collect()
}

/// План монтажа. Не собрался — сказать о речи в нём нечего.
fn plan_of(montage: &Project) -> Result<PlaybackPlan, Refusal> {
    PlaybackPlan::snapshot(montage).map_err(|error| {
        eprintln!("Монтаж не собран, и речи в нём не найти: {error:?}");
        Refusal::new(RefusalCode::Failed).because(reasons::ENGINE_FAILED)
    })
}

/// Почему расслышано не всё.
enum Unheard {
    /// Работу остановили.
    Stopped,
    /// Работа жива, но слушать велели перестать.
    CalledOff,
    Failed(Refusal),
}

pub(super) struct StopListening;

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("properties" = {}))]
pub struct StopInput {}

impl Craft for StopListening {
    type Input = StopInput;
    type Errand = ProjectTurn;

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

    fn order(&self, _: StopInput, asking: &Asking<'_>) -> Result<Ordered<ProjectTurn>, Refusal> {
        Ok(Ordered::about(asking.frozen()?, asking.asked.project))
    }

    fn inputs(&self, _: &ProjectTurn, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("монтажа она не касается")
    }

    fn make(&self, project: &ProjectTurn, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let whose = match underway.customer() {
            Some((client, Requester::Program)) => Whose::Client(client),
            Some((_, Requester::Owner)) | None => Whose::Everyone,
        };
        underway.tools().media.memory.speech.stop(*project, whose);
        Ok(Made::told(Map::new()))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::fake::trial_of_stop()
    }
}
