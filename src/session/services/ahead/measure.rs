//! `cache.measure`: какими форматами эта видеокарта пишет плёнки кеша и как быстро, и `cache.formats`: что об этом известно.
//!
//! Просит о пробах человек, а сама служба берётся за формат, которым не записалось: виноват может быть он, и тогда автоматика возьмёт другой. Пробу делает помощник кеша, поэтому итоги
//! лежат на диске и годятся до смены видеокарты или драйвера.
use super::{
    films::{KnownFilms, Measuring},
    helper::{self, Helper, Pace},
    turns::{Drops, Urgent, Waits},
};
use crate::{
    cache_making::CacheTask,
    engine::{
        format_trials::{Broken, FormatTrials, Verdict},
        helper_channel::HelperFailure,
        refusal::EngineRefusal,
    },
    model::{knowledge::Knowledge, project::Project},
    session::works::{
        craft::{
            About, Asking, Craft, Described, Inputs, Made, Occupation, Ordered, SignsOfLife,
            Telling, Wanted,
        },
        standing::Situation,
        tools::Memory,
        underway::Underway,
    },
};
use kernel::{Reading, ReadingAsked, reasons};
use media_engine::films::FilmFormat;
use operations::reasons::VALUE_UNKNOWN_NAME;
use protocol::{ActsOn, HistoryEffect, Priority, Refusal, RefusalCode, Right, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::time::Duration;

pub const MEASURE: &str = "cache.measure";
pub const FORMATS: &str = "cache.formats";

/// Рука у всего, что пишет помощник кеша, одна: кодер видеокарты второго не терпит.
pub(super) const HAND: Occupation = Occupation::Ahead("films");

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MeasureInput {
    /// Какие форматы, именами из `cache.formats`. Не названы — все.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    formats: Vec<String>,
}

pub struct MeasureErrand {
    formats: Vec<FilmFormat>,
    /// Пока её ждут, работа впрок уступает. `None` — за пробу взялись сами: этим форматом только что не вышла запись.
    waits: Option<Waits>,
}

impl MeasureErrand {
    /// Что думать о формате, проба которого сорвалась.
    const fn broken_by(&self, failure: &HelperFailure) -> Broken {
        if self.waits.is_none() && may_be_the_format(failure) {
            Broken::AfterLostFilm
        } else {
            Broken::SaysNothing
        }
    }
}

/// Помощник погиб, замолчал или остался без видеокарты: виноват мог быть и формат. Полный диск и другие названные беды его не касаются.
const fn may_be_the_format(failure: &HelperFailure) -> bool {
    matches!(
        failure,
        HelperFailure::Told(_)
            | HelperFailure::Engine(EngineRefusal::GraphicsCard | EngineRefusal::HelperSilent)
    )
}

/// Проба сорвалась: о самой записи это не говорит ничего.
pub(super) fn trial_broke(failure: &HelperFailure) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Failed).because(reasons::TRIAL_BROKE);
    match failure.name() {
        Some(why) => refusal.with("why", why),
        None => refusal,
    }
}

pub(super) struct Measure {
    pub urgent: Urgent,
}

impl Craft for Measure {
    type Input = MeasureInput;
    type Errand = MeasureErrand;

    fn described(&self) -> Described {
        Described {
            id: MEASURE,
            summary: "Пробует, какими форматами видеокарта пишет плёнки кеша, и мерит скорость. Пока проб не было, редактор верит каждому формату. Идёт \
                      минуту и дольше; показ и экспорт её задерживают. Формат, который не дался, — это итог, а не провал работы. Проба, которая сорвалась, о формате \
                      не говорит ничего, и прежний ответ остаётся.",
            doing: "Measuring video formats",
            occupation: HAND,
            signs: SignsOfLife::Given,
            // Числа зависят от видеокарты и драйвера.
            about: About::Beside,
            rights: &[Right::Engineering],
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                VALUE_UNKNOWN_NAME,
                reasons::CARD_NOT_OPENED,
                reasons::HELPER_NOT_STARTED,
                reasons::TRIAL_BROKE,
            ],
        }
    }

    fn order(
        &self,
        input: MeasureInput,
        _: &Asking<'_>,
    ) -> Result<Ordered<MeasureErrand>, Refusal> {
        let named = input.formats.iter().enumerate().map(|(place, name)| {
            FilmFormat::from_key(name).ok_or_else(|| {
                let unknown = Refusal::new(RefusalCode::Malformed).because(VALUE_UNKNOWN_NAME);
                unknown
                    .in_field(format!("formats[{place}]"))
                    .with("got", name.as_str())
            })
        });
        let mut formats = named.collect::<Result<Vec<_>, _>>()?;
        if formats.is_empty() {
            formats = FilmFormat::ALL.into();
        }
        let errand = MeasureErrand {
            formats,
            waits: Some(self.urgent.waits(Drops::Everything)),
        };
        Ok(beside_projects(errand, Priority::Interactive))
    }

    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, MeasureErrand>> {
        let suspects = now.memory.ahead.films.suspects().into_iter();
        let wanted = suspects.map(|format| {
            Wanted::new(format.key(), move || {
                let errand = MeasureErrand {
                    formats: vec![format],
                    waits: None,
                };
                beside_projects(errand, Priority::Background)
            })
        });
        wanted.collect()
    }

    /// До самой пробы работа могла и не дойти, а на формат так и падало бы подозрение. Ответа о нём не будет.
    fn will_not_retry(&self, key: &str, memory: &Memory, _: &Refusal) {
        let films = &memory.ahead.films;
        let suspects = films.suspects().into_iter();
        let suspects = suspects.filter(|format| format.key() == key);
        suspects.for_each(|format| films.is_settled(format));
    }

    fn inputs(&self, _: &MeasureErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("итог зависит от видеокарты, а не от проекта")
    }

    fn make(&self, errand: &MeasureErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let trials = underway.tools().workshop.for_file()?.trials;
        let films = &underway.tools().ahead.known.films;
        films.learn(&trials);
        let all = errand.formats.len();
        let shown = Shown {
            films,
            formats: &errand.formats,
        };
        shown.says(None, all);
        let mut answered = false;
        let mut trouble = None;
        for (place, format) in errand.formats.iter().enumerate() {
            let task = CacheTask::Trial { format: *format };
            shown.says(Some(*format), all - place);
            let mut say = |done| underway.report_in_loop((place as f32 + done) / all as f32);
            // Один процесс — один кодер: у каждого формата помощник свой.
            let mut helper = Helper::default();
            match helper::make(underway, &mut helper, &task, Pace::ASKED, &(), &mut say)? {
                // Приговор вынес и записал помощник: отказ кодера видел только он.
                Ok(_) => {
                    trials.refresh(*format);
                    answered = true;
                }
                Err(failure) => {
                    eprintln!("Проба формата {} сорвалась: {failure:?}", format.key());
                    trials.broke(*format, errand.broken_by(&failure));
                    trouble = Some(failure);
                }
            }
            underway.report((place + 1) as f32 / all as f32);
        }
        if let Some(failure) = trouble.filter(|_| !answered) {
            return Err(trial_broke(&failure));
        }
        let told = told_of(&trials, errand.formats.iter().copied());
        Ok(Made::told(Map::from_iter([("formats".to_owned(), told)])))
    }

    fn readings(&self) -> Vec<Telling> {
        vec![listed()]
    }

    fn read(&self, _: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        let trials = memory.ahead.films.trials().ok_or_else(|| {
            Refusal::new(RefusalCode::Unavailable).because(reasons::ENGINE_NOT_HERE)
        })?;
        Ok(Reading {
            items: told_of(&trials, FilmFormat::ALL),
            next: None,
        })
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        crate::session::works::proof::Trial::Beside
    }
}

/// Чем бы работа ни кончилась, никто больше не ждёт её ответа: окно перестаёт говорить, что меряют, а подозрения снимаются.
struct Shown<'a> {
    films: &'a KnownFilms,
    formats: &'a [FilmFormat],
}

impl Shown<'_> {
    fn says(&self, format: Option<FilmFormat>, left: usize) {
        self.films.measures(Some(Measuring { format, left }));
    }
}

impl Drop for Shown<'_> {
    fn drop(&mut self) {
        for format in self.formats {
            self.films.is_settled(*format);
        }
        self.films.measures(None);
    }
}

/// Проекта такая работа не касается.
pub(super) fn beside_projects<Errand>(errand: Errand, priority: Priority) -> Ordered<Errand> {
    Ordered {
        errand,
        about: None,
        answer: Map::new(),
        priority,
    }
}

fn told_of(trials: &FormatTrials, formats: impl IntoIterator<Item = FilmFormat>) -> Value {
    let best = trials.best();
    let told = formats.into_iter().map(|format| {
        let mut told = json!({
            "format": format.key(),
            "is_best": format == best,
            "state": match trials.of(format) {
                None => "untried",
                Some(Verdict::Works(_)) => "works",
                Some(Verdict::Fails) => "fails",
            },
        });
        if trials.broken(format).is_some() {
            told["check_broke"] = json!(true);
        }
        if let Some(Verdict::Works(trial)) = trials.of(format) {
            told["read_ms"] = json!(milliseconds(trial.read));
            told["write_ms"] = json!(milliseconds(trial.write));
            told["frame_bytes"] = json!(trial.frame_bytes);
        }
        told
    });
    Value::Array(told.collect())
}

pub(super) fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1e3
}

/// Описание чтения `cache.formats`.
fn listed() -> Telling {
    let format = json!({
        "type": "object",
        "properties": {
            "format": { "type": "string", "description": "Постоянное имя формата." },
            "state": {
                "enum": ["untried", "works", "fails"],
                "description": "fails выбрать нельзя: видеокарта с ним не справилась. untried ещё не пробовали, и ему верят.",
            },
            "is_best": { "type": "boolean", "description": "Его берёт редактор, пока формат выбирает он сам." },
            "check_broke": {
                "type": "boolean",
                "description": "Последняя проба сорвалась и ничего не сказала: помощник погиб, замолчал или не записал ответ. Стоит попробовать ещё раз.",
            },
            "read_ms": { "type": "number", "description": "Сколько читается кадр 1920×1080." },
            "write_ms": { "type": "number", "description": "Сколько он пишется." },
            "frame_bytes": { "type": "integer", "description": "Сколько он занимает." },
        },
        "required": ["format", "state", "is_best"],
    });
    Telling {
        id: FORMATS,
        summary: "Форматы плёнок кеша на этой видеокарте: какие ей даются и как быстро. Служба без окна узнаёт это, когда впервые откроет видеокарту.",
        input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        output: json!({ "type": "array", "items": format }),
        rights: &[Right::ReadTelemetry],
        acts_on: ActsOn::Whole,
        refusals: &[reasons::ENGINE_NOT_HERE],
    }
}
