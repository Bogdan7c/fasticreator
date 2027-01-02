//! Незаконченные записи голоса: `voice.find_unfinished` находит их, `voice.restore` делает обычными, `voice.discard` убирает в корзину, а `voice.set_aside`
//! снова считает незаконченной ту, которую вернули, а в проект не взяли.
//!
//! Такой файл остаётся, когда программа упала, систему выключили или диск не дал дописать. Сказанное в нём цело. В проект он сам не ложится: вернуть его или нет, решает человек, а
//! возвращённый ввозят, как любой файл.
//!
//! Под рабочим именем файл мог попасть и на монтаж: имя ему сменить не дали. Такой уже не потерян: его не предлагают, не переименовывают и не убирают, пока его держит открытый проект.
use crate::{
    model::{knowledge::Knowledge, project::Project},
    session::works::{
        craft::{About, Asking, Craft, Described, Inputs, Made, Occupation, Ordered, SignsOfLife},
        tools::Memory,
        underway::Underway,
    },
};
use kernel::reasons;
use media_engine::{
    error::EngineError,
    recording::{
        OfShown, RecordingSign, Unfinished, discard, is_same_file, is_unfinished_name,
        look_for_unfinished, restore, restore_in_place, set_aside,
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
    fn of(own: &Unfinished) -> Self {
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

/// Под каким именем он теперь лежит: после возвращения или отложенный снова.
pub fn restored_in(told: Option<&Value>) -> Option<String> {
    Some(told?.get(FILE)?.as_str()?.to_owned())
}

/// Записи, которые держит открытый проект, во всех его ветках.
struct InUse(BTreeSet<PathBuf>);

impl InUse {
    /// Незаконченные: с обычными файлами сличать их незачем.
    fn by(asking: &Asking<'_>) -> Self {
        let Self(files) = Self::any(asking);
        Self(
            files
                .into_iter()
                .filter(|file| is_unfinished_name(file))
                .collect(),
        )
    }

    /// Любые.
    fn any(asking: &Asking<'_>) -> Self {
        let documents = asking.everywhere().iter().map(|own| &own.document);
        let sources = documents.flat_map(|document| document.media_sources());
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
    in_use: InUse,
}

impl Craft for FindUnfinished {
    type Input = FindInput;
    type Errand = FindErrand;

    fn described(&self) -> Described {
        Described {
            id: FIND,
            summary: "Ищет в этих папках записи голоса, которые никто не дописал: программа упала или погас свет. Идущую прямо сейчас и ту, что уже стоит в открытом проекте, не называет, папки \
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

    fn order(&self, input: FindInput, asking: &Asking<'_>) -> Result<Ordered<FindErrand>, Refusal> {
        if input.folders.is_empty() {
            return Err(Refusal::new(RefusalCode::Malformed).in_field(FOLDERS));
        }
        Ok(beside(FindErrand {
            folders: input.folders,
            in_use: InUse::by(asking),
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
            let own = own.found.iter();
            let own = own.filter(|own| !errand.in_use.holds(&own.path));
            found.extend(own.map(FoundVoice::of));
        }
        found.sort_by_key(|own| std::cmp::Reverse(own.written_at));
        let mut told = Map::from_iter([(FOUND.to_owned(), json!(found))]);
        let wait = look_again_in.map(|wait| (LOOK_AGAIN_IN.to_owned(), json!(wait.as_secs_f64())));
        told.extend(wait);
        Ok(Made::told(told))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        crate::session::works::proof::Trial::Beside
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShownVoice {
    /// Полный путь незаконченной записи, как его назвал `voice.find_unfinished`.
    file: String,
    /// Её примета оттуда же: под тем же именем могла лечь уже другая запись.
    #[schemars(with = "String")]
    sign: RecordingSign,
}

impl ShownVoice {
    pub fn of(own: FoundVoice) -> Self {
        Self {
            file: own.file,
            sign: own.sign,
        }
    }

    fn errand(self, asking: &Asking<'_>) -> ShownErrand {
        ShownErrand {
            file: self.file,
            sign: self.sign,
            in_use: InUse::by(asking),
        }
    }
}

/// Показанная запись и то, что из таких держит проект.
pub(super) struct ShownErrand {
    file: String,
    sign: RecordingSign,
    in_use: InUse,
}

/// Вышло, или под этим именем лежит уже не та запись, которую показывали.
fn of_shown<T>(done: Result<OfShown<T>, EngineError>) -> Result<T, Refusal> {
    match done.map_err(|error| refused(&error))? {
        OfShown::Done(done) => Ok(done),
        OfShown::AnotherIsThere => {
            let refusal = Refusal::new(RefusalCode::Conflict);
            let refusal = refusal.because(reasons::VOICE_ANOTHER_RECORDING);
            Err(refusal.in_field(FILE))
        }
    }
}

pub(super) struct Restore;

impl Craft for Restore {
    type Input = ShownVoice;
    type Errand = ShownErrand;

    fn described(&self) -> Described {
        Described {
            id: RESTORE,
            summary: "Делает незаконченную запись голоса обычным файлом: чинит заголовок по тому звуку, который в ней есть, и даёт постоянное имя. Чужого файла не заменяет, а записи, которая уже \
                      стоит в открытом проекте, имени не меняет. `sign` — примета, с которой её нашли: лежит под этим именем уже другая запись — отказ `voice.another_recording`, и спросить \
                      надо заново. Итог — `file`, путь, по которому она теперь лежит; в проект его кладёт `media.import`.",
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

    fn order(
        &self,
        input: ShownVoice,
        asking: &Asking<'_>,
    ) -> Result<Ordered<ShownErrand>, Refusal> {
        Ok(beside(input.errand(asking)))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    fn inputs(&self, _: &ShownErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("запись лежит на диске, и до проекта ей дела нет")
    }

    fn make(&self, errand: &ShownErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        underway.step();
        let real = underway.enter(Right::WriteFiles, &errand.file)?;
        let path = real.as_path();
        let restored = if errand.in_use.holds(path) {
            of_shown(restore_in_place(path, &errand.sign))?;
            path.to_owned()
        } else {
            of_shown(restore(path, &errand.sign))?
        };
        let told = json!(restored.to_string_lossy());
        Ok(Made::told(Map::from_iter([(FILE.to_owned(), told)])))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        crate::session::works::proof::Trial::Beside
    }
}

pub(super) struct Discard;

impl Craft for Discard {
    type Input = ShownVoice;
    type Errand = ShownErrand;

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

    fn order(
        &self,
        input: ShownVoice,
        asking: &Asking<'_>,
    ) -> Result<Ordered<ShownErrand>, Refusal> {
        Ok(beside(input.errand(asking)))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    fn inputs(&self, _: &ShownErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("запись лежит на диске, и до проекта ей дела нет")
    }

    fn make(&self, errand: &ShownErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        underway.step();
        let real = underway.enter(Right::WriteFiles, &errand.file)?;
        if errand.in_use.holds(real.as_path()) {
            let refusal = Refusal::new(RefusalCode::NotAllowedHere);
            return Err(refusal.because(MEDIA_IN_USE).in_field(FILE));
        }
        let bin = &underway.tools().media.bin;
        of_shown(discard(real.as_path(), &errand.sign, |path| bin(path)))?;
        Ok(Made::told(Map::new()))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        crate::session::works::proof::Trial::Beside
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoredFile {
    /// Полный путь, который назвал `voice.restore`.
    file: String,
}

impl RestoredFile {
    pub const fn of(file: String) -> Self {
        Self { file }
    }
}

/// Возвращённая запись и всё, что держит проект: имя у неё уже обычное.
pub(super) struct RestoredErrand {
    file: String,
    in_use: InUse,
}

pub(super) struct SetAside;

impl Craft for SetAside {
    type Input = RestoredFile;
    type Errand = RestoredErrand;

    fn described(&self) -> Described {
        Described {
            id: SET_ASIDE,
            summary: "Снова считает запись голоса незаконченной: `voice.restore` её вернул, а в проект её так и не взяли, например, потому что открыли другой. Меняется одно имя, и `voice.find_unfinished` \
                      назовёт её опять. Итог — `file`, путь, по которому она теперь лежит. Чужого файла и записи, которая стоит в открытом проекте, не трогает.",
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
                MEDIA_IN_USE,
            ],
        }
    }

    fn order(
        &self,
        input: RestoredFile,
        asking: &Asking<'_>,
    ) -> Result<Ordered<RestoredErrand>, Refusal> {
        Ok(beside(RestoredErrand {
            file: input.file,
            in_use: InUse::any(asking),
        }))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    fn inputs(&self, _: &RestoredErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("запись лежит на диске, и до проекта ей дела нет")
    }

    fn make(&self, errand: &RestoredErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        underway.step();
        let real = underway.enter(Right::WriteFiles, &errand.file)?;
        if errand.in_use.holds(real.as_path()) {
            let refusal = Refusal::new(RefusalCode::NotAllowedHere);
            return Err(refusal.because(MEDIA_IN_USE).in_field(FILE));
        }
        let aside = set_aside(real.as_path()).map_err(|error| refused(&error))?;
        let told = json!(aside.to_string_lossy());
        Ok(Made::told(Map::from_iter([(FILE.to_owned(), told)])))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        crate::session::works::proof::Trial::Beside
    }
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
