//! Незаконченные записи голоса: `voice.find_unfinished` находит их, `voice.restore` делает обычными, `voice.discard` убирает в корзину, а `voice.set_aside`
//! снова считает незаконченной ту, которую вернули, а в проект не взяли.
//!
//! Такой файл остаётся, когда программа упала, систему выключили или диск не дал дописать. Сказанное в нём цело. В проект он сам не ложится: вернуть его или нет, решает человек, а
//! возвращённый ввозят, как любой файл.
//!
//! Имя у файла бывает и постоянное: его дописали, а в сохранённый проект дубль не попал. Об этом говорит отметка рядом. Стоит он в файле того проекта, для которого записывали, — отметку убирают
//! молча: прошлый запуск просто не успел.
//!
//! Под рабочим именем файл мог попасть и на монтаж: имя ему сменить не дали. Такой уже не потерян: его не предлагают, не переименовывают и не убирают, пока его держит открытый проект.
use crate::{
    model::{knowledge::Knowledge, project::Project},
    session::project::{PLACE_ANSWERS_WITHIN, is_in_project_file},
    session::works::{
        craft::{About, Asking, Craft, Described, Inputs, Made, Occupation, Ordered, SignsOfLife},
        tools::Memory,
        underway::{Underway, left},
    },
};
use kernel::reasons;
use media_engine::{
    error::EngineError,
    recording::{
        Discarded, KnownRecording, LastWord, RecordingSign, Renamed, Unfinished, discard,
        is_recording_name, is_same_file, is_settled, is_unfinished_name, look_for_unfinished,
        project_of, restore, set_aside,
    },
};
use operations::reasons::MEDIA_IN_USE;
use protocol::{ActsOn, HistoryEffect, Priority, Refusal, RefusalCode, Right, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

pub const FIND: &str = "voice.find_unfinished";
pub const RESTORE: &str = "voice.restore";
pub const DISCARD: &str = "voice.discard";
pub const SET_ASIDE: &str = "voice.set_aside";

const FOLDERS: &str = "folders";
const FILE: &str = "file";
const SIGN: &str = "sign";
const FOUND: &str = "found";
const LOOK_AGAIN_IN: &str = "look_again_in";

/// Незаконченная запись глазами того, кто просил.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FoundVoice {
    /// Полный путь.
    pub file: String,
    /// Примета: её возвращают, когда запись просят вернуть или убрать.
    pub sign: RecordingSign,
    /// Сколько в ней звука, в секундах.
    pub seconds: f64,
    /// Когда в неё писали последний раз: секунды от начала 1970 года.
    pub written_at: u64,
}

impl FoundVoice {
    pub(super) fn of(own: &Unfinished) -> Self {
        let written_at = own.written_at.duration_since(UNIX_EPOCH);
        Self {
            file: own.path.to_string_lossy().into_owned(),
            sign: own.sign.clone(),
            seconds: own.length.as_secs_f64(),
            written_at: written_at.map_or(0, |passed| passed.as_secs()),
        }
    }
}

/// Найденное из рассказа о работе.
pub fn found_in(told: Option<&Value>) -> Vec<FoundVoice> {
    let found = told.and_then(|told| told.get(FOUND));
    let found = found.cloned().unwrap_or_default();
    serde_json::from_value(found).unwrap_or_default()
}

/// Через сколько поискать ещё раз: о свежем файле пока не ясно, пишут ли его.
pub fn look_again_in(told: Option<&Value>) -> Option<Duration> {
    let wait = told?.get(LOOK_AGAIN_IN)?.as_f64()?;
    Duration::try_from_secs_f64(wait).ok()
}

/// Какая запись и под каким именем теперь лежит: после возвращения или отложенная снова.
pub fn restored_in(told: Option<&Value>) -> Option<ShownVoice> {
    serde_json::from_value(told?.clone()).ok()
}

/// Файлы, которые держит открытый проект, во всех его ветках.
struct InUse(BTreeSet<PathBuf>);

impl InUse {
    /// Записи голоса, которые он держит в этот самый миг: с остальными файлами сличать их незачем. Снимок из просьбы не годится: пока она ждала, запись могли положить на монтаж.
    fn recordings_now(underway: &Underway<'_>) -> Self {
        let Self(files) = Self::any_now(underway);
        let files = files.into_iter().filter(|file| is_recording_name(file));
        Self(files.collect())
    }

    /// То же о любых.
    fn any_now(underway: &Underway<'_>) -> Self {
        let documents = underway.open_documents();
        let sources = documents
            .iter()
            .flat_map(|own| own.document.media_sources());
        let files = sources.filter_map(|source| source.asset_path().map(PathBuf::from));
        Self(files.collect())
    }

    /// Проект мог записать тот же файл и через ссылку, поэтому сравнивают не имена, а сами файлы.
    fn holds(&self, real: &Path) -> bool {
        self.0.iter().any(|own| is_same_file(own, real))
    }
}

/// Диск отказал. Слова системы остаются здесь: в них бывают и чужие пути.
fn refused(error: &EngineError) -> Refusal {
    eprintln!("Незаконченная запись голоса: {error}");
    crate::engine::ports::input::engine_failed(error)
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindInput {
    /// Полные пути папок. Записи проекта лежат в «Voice recordings» рядом с его файлом.
    folders: Vec<String>,
}

impl FindInput {
    pub const fn of(folders: Vec<String>) -> Self {
        Self { folders }
    }
}

pub(super) struct FindUnfinished;

pub(super) struct FindErrand {
    folders: Vec<String>,
}

impl Craft for FindUnfinished {
    type Input = FindInput;
    type Errand = FindErrand;

    fn described(&self) -> Described {
        Described {
            id: FIND,
            summary: "Ищет в этих папках записи голоса, которые никто не дописал или не сохранил в проекте: программа упала или погас свет. Идущую прямо сейчас и ту, что уже стоит в открытом проекте, не называет, папки \
                      нет — нет и записей. Итог — `found`, последние первыми: `file`, его примета `sign`, сколько в нём `seconds` звука и `written_at`. `look_again_in` — через сколько секунд спросить ещё раз: диск замков не умеет, а в какой-то файл писали недавно, и идёт эта запись или брошена, скажет только \
                      время. Файлов не меняет: обычной запись делает `voice.restore`, \
                      а убирает `voice.discard`.",
            doing: "Looking for unfinished recordings",
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::BesideOpen,
            rights: &[Right::Microphone, Right::ReadFiles],
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[reasons::ENGINE_FAILED],
        }
    }

    fn order(&self, input: FindInput, _: &Asking<'_>) -> Result<Ordered<FindErrand>, Refusal> {
        if input.folders.is_empty() {
            return Err(Refusal::new(RefusalCode::Malformed).in_field(FOLDERS));
        }
        Ok(beside(FindErrand {
            folders: input.folders,
        }))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    fn inputs(&self, _: &FindErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("записи лежат на диске, и до проекта им дела нет")
    }

    fn make(&self, errand: &FindErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let mut found = Vec::new();
        let mut look_again_in = None;
        for folder in &errand.folders {
            underway.step();
            let real = underway.enter(Right::ReadFiles, folder)?;
            let own = look_for_unfinished(real.as_path()).map_err(|error| refused(&error))?;
            look_again_in = look_again_in.max(own.look_again_in);
            found.extend(own.found);
        }
        // О проекте спрашивают последним: поиск по диску долгий.
        let in_use = InUse::recordings_now(underway);
        let found = found
            .iter()
            .filter(|own| !in_use.holds(&own.path) && !is_in_its_project(&own.path));
        let mut found: Vec<_> = found.map(FoundVoice::of).collect();
        found.sort_by_key(|own| std::cmp::Reverse(own.written_at));
        let mut told = Map::from_iter([(FOUND.to_owned(), json!(found))]);
        let wait = look_again_in.map(|wait| (LOOK_AGAIN_IN.to_owned(), json!(wait.as_secs_f64())));
        told.extend(wait);
        Ok(Made::told(told))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::fake::trial_of_find()
    }
}

/// Запись, которую уже видели. Дальше с ней идёт примета, а не одно имя: под тем же именем могла лечь уже другая.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShownVoice {
    /// Полный путь записи, как его назвал `voice.find_unfinished` или `voice.restore`.
    pub file: String,
    /// Её примета оттуда же.
    #[schemars(with = "String")]
    pub sign: RecordingSign,
}

impl ShownVoice {
    pub fn of(own: FoundVoice) -> Self {
        Self {
            file: own.file,
            sign: own.sign,
        }
    }

    fn told(own: &KnownRecording) -> Map<String, Value> {
        Map::from_iter([
            (FILE.to_owned(), json!(own.path.to_string_lossy())),
            (SIGN.to_owned(), json!(own.sign)),
        ])
    }
}

pub(super) struct Restore;

impl Craft for Restore {
    type Input = ShownVoice;
    type Errand = ShownVoice;

    fn described(&self) -> Described {
        Described {
            id: RESTORE,
            summary: "Делает незаконченную запись голоса обычным файлом: чинит заголовок по тому звуку, который в ней есть, и даёт постоянное имя. Чужого файла не заменяет, а записи, которая уже \
                      стоит в открытом проекте, имени не меняет. `sign` — примета, с которой её нашли: лежит под этим именем уже другая запись — отказ `voice.another_recording`, и спросить \
                      надо заново. Итог — `file`, путь, по которому она теперь лежит, и новая `sign`: в проект её кладёт `media.import`, и примету отдают ему же.",
            doing: "Restoring a recording",
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::BesideOpen,
            rights: &[Right::Microphone, Right::WriteFiles],
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                reasons::ENGINE_FAILED,
                reasons::MEDIA_FILE_MISSING,
                reasons::VOICE_ANOTHER_RECORDING,
            ],
        }
    }

    fn order(&self, input: ShownVoice, _: &Asking<'_>) -> Result<Ordered<ShownVoice>, Refusal> {
        Ok(beside(input))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    fn inputs(&self, _: &ShownVoice, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("запись лежит на диске, и до проекта ей дела нет")
    }

    fn make(&self, errand: &ShownVoice, underway: &Underway<'_>) -> Result<Made, Refusal> {
        underway.step();
        let real = underway.enter(Right::WriteFiles, &errand.file)?;
        underway.begin_for_good()?;
        let may_go = |own: &Path| last_word(&InUse::recordings_now(underway), own, underway);
        let restored = restore(real.as_path(), &errand.sign, &may_go);
        let restored = placed(restored.map_err(|error| refused(&error))?)?;
        Ok(Made::told(ShownVoice::told(&restored)))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::fake::trial_of_restore()
    }
}

pub(super) struct Discard;

impl Craft for Discard {
    type Input = ShownVoice;
    type Errand = ShownVoice;

    fn described(&self) -> Described {
        Described {
            id: DISCARD,
            summary: "Убирает незаконченную запись голоса в корзину системы: оттуда её ещё можно вернуть. `sign` — примета, с которой её нашли: лежит под этим именем уже другая запись — отказ \
                      `voice.another_recording`, и спросить надо заново. Чужого файла, идущей записи и той, что стоит в открытом проекте, не трогает.",
            doing: "Removing a recording",
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::BesideOpen,
            rights: &[Right::Microphone, Right::WriteFiles],
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                reasons::ENGINE_FAILED,
                reasons::MEDIA_FILE_MISSING,
                reasons::VOICE_ANOTHER_RECORDING,
                MEDIA_IN_USE,
            ],
        }
    }

    fn order(&self, input: ShownVoice, _: &Asking<'_>) -> Result<Ordered<ShownVoice>, Refusal> {
        Ok(beside(input))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    fn inputs(&self, _: &ShownVoice, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("запись лежит на диске, и до проекта ей дела нет")
    }

    fn make(&self, errand: &ShownVoice, underway: &Underway<'_>) -> Result<Made, Refusal> {
        underway.step();
        let real = underway.enter(Right::WriteFiles, &errand.file)?;
        underway.begin_for_good()?;
        let bin = &underway.tools().media.bin;
        // Проект, для которого её записывали, мог и не открыться в миг поиска, а теперь прочтётся: стоит она в нём — её не убирают.
        let may_go = |own: &Path| match is_in_its_project(own) {
            true => LastWord::InUse,
            false => last_word(&InUse::recordings_now(underway), own, underway),
        };
        let discarded = discard(real.as_path(), &errand.sign, &may_go, |path| bin(path));
        match discarded.map_err(|error| refused(&error))? {
            Discarded::Away => Ok(Made::told(Map::new())),
            Discarded::InUse => Err(in_use()),
            Discarded::CalledOff => Err(left()),
            Discarded::AnotherIsThere => Err(another_is_there()),
        }
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::fake::trial_of_discard()
    }
}

pub(super) struct SetAside;

impl Craft for SetAside {
    type Input = ShownVoice;
    type Errand = ShownVoice;

    fn described(&self) -> Described {
        Described {
            id: SET_ASIDE,
            summary: "Снова считает запись голоса незаконченной: `voice.restore` её вернул, а в проект её так и не взяли, например, потому что открыли другой. Меняется одно имя, и `voice.find_unfinished` \
                      назовёт её опять. `sign` — примета из итога `voice.restore`: лежит под этим именем уже другая запись — отказ `voice.another_recording`. Итог — `file`, путь, по которому она теперь лежит, и её `sign`. Чужого файла и записи, которая стоит в открытом проекте, не трогает.",
            doing: "Setting a recording aside",
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::BesideOpen,
            rights: &[Right::Microphone, Right::WriteFiles],
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                reasons::ENGINE_FAILED,
                reasons::MEDIA_FILE_MISSING,
                reasons::VOICE_ANOTHER_RECORDING,
                MEDIA_IN_USE,
            ],
        }
    }

    fn order(&self, input: ShownVoice, _: &Asking<'_>) -> Result<Ordered<ShownVoice>, Refusal> {
        Ok(beside(input))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    fn inputs(&self, _: &ShownVoice, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("запись лежит на диске, и до проекта ей дела нет")
    }

    fn make(&self, errand: &ShownVoice, underway: &Underway<'_>) -> Result<Made, Refusal> {
        underway.step();
        let real = underway.enter(Right::WriteFiles, &errand.file)?;
        underway.begin_for_good()?;
        let may_go = |own: &Path| last_word(&InUse::any_now(underway), own, underway);
        let aside = set_aside(real.as_path(), &errand.sign, &may_go);
        let aside = placed(aside.map_err(|error| refused(&error))?)?;
        Ok(Made::told(ShownVoice::told(&aside)))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::fake::trial_of_set_aside()
    }
}

/// Лежит ли запись в файле того проекта, для которого её записывали. Тогда отметка «ещё не в проекте» осталась от прошлого запуска, и её убирают. Не узнали — «нет»: о записи спросят человека.
///
/// Под рабочим именем запись предложили бы и без отметки, поэтому такую оставляют: только она и говорит, в каком проекте дубль стоит.
fn is_in_its_project(own: &Path) -> bool {
    let project = project_of(own);
    let is_there =
        project.is_some_and(|project| is_in_project_file(&project, own, PLACE_ANSWERS_WITHIN));
    if is_there && !is_unfinished_name(own) {
        is_settled(own);
    }
    is_there
}

/// Сначала — не держит ли запись проект: ради этого ходят по ссылкам на диске. Потом — ждут ли ещё саму просьбу: этот вопрос последний.
fn last_word(held: &InUse, own: &Path, underway: &Underway<'_>) -> LastWord {
    if held.holds(own) {
        return LastWord::InUse;
    }
    match underway.last_word() {
        Ok(()) => LastWord::Go,
        Err(_) => LastWord::CalledOff,
    }
}

/// Где теперь лежит запись, которой меняли имя.
fn placed(renamed: Renamed) -> Result<KnownRecording, Refusal> {
    match renamed {
        Renamed::At(own) => Ok(own),
        Renamed::AnotherIsThere => Err(another_is_there()),
        Renamed::InUse => Err(in_use()),
        Renamed::CalledOff => Err(left()),
    }
}

/// Под этим именем лежит уже не та запись, которую показывали: найти и спросить надо заново.
pub(super) fn another_is_there() -> Refusal {
    let refusal = Refusal::new(RefusalCode::Conflict);
    let refusal = refusal.because(reasons::VOICE_ANOTHER_RECORDING);
    refusal.in_field(FILE)
}

/// Запись держит открытый проект.
fn in_use() -> Refusal {
    let refusal = Refusal::new(RefusalCode::NotAllowedHere);
    refusal.because(MEDIA_IN_USE).in_field(FILE)
}

/// Просьба, которой нет дела до проекта.
fn beside<Errand>(errand: Errand) -> Ordered<Errand> {
    Ordered {
        errand,
        about: None,
        answer: Map::new(),
        priority: Priority::Interactive,
    }
}
