//! `effect.check`: пробует незнакомые эффекты, прежде чем они попадут в кадр, и `effect.trials`: что о них известно.
//!
//! Код из чужой папки или чужого проекта может надолго занять видеокарту, поэтому сначала он рисуется в отдельном процессе. Служба берётся за это сама: за то, что примеряют,
//! за открытый монтаж и за библиотеку человека. Просят её, когда проба сорвалась и пора попробовать снова.
//!
//! Итог зависит от видеокарты и драйвера, а не от проекта: он лежит на диске и годится в любом. Помнит его [`KnownEffects`], и пока там пусто, эффекта в кадре нет.
use super::nurse::ByTheRow;
use crate::{
    effect_trial::{
        EffectStanding, KnownEffect, KnownEffects, Outcome, Refusal as Trouble, Sought, Stopped,
        unfamiliar_effects,
    },
    model::{knowledge::Knowledge, project::Project},
    session::works::{
        craft::{
            About, Asking, Craft, Described, Inputs, Made, Occupation, Ordered, SignsOfLife,
            Telling, Wanted,
        },
        standing::Situation,
        tools::Memory,
        turns::Turns,
        underway::{Underway, left},
    },
};
use effect_catalog::{Effect, Fingerprint};
use kernel::{Reading, ReadingAsked, reasons};
use media_engine::timeline::PixelSize;
use operations::reasons::{EFFECT_UNKNOWN, VALUE_UNKNOWN_NAME};
use protocol::{ActsOn, HistoryEffect, Priority, Refusal, RefusalCode, Right, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::sync::Arc;

pub const CHECK: &str = "effect.check";
pub const TRIALS: &str = "effect.trials";

/// Пробы идут по одной: видеокарта у них одна, и вторая мерила бы цену рядом с первой.
const CARD: &str = "card";

/// Кадр, для которого называют цену эффекта. Не настройка: это единица измерения, а свой размер пересчитывают по площади.
const FULL_HD: PixelSize = PixelSize {
    width: 1920,
    height: 1080,
};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckInput {
    /// Постоянное имя эффекта: `id` из его описания.
    effect: String,
    /// Отпечаток кода из `effect.trials`, если под этим именем живут разные версии. Не назван — все они.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    print: Option<String>,
}

impl CheckInput {
    /// Та же просьба от своего кода: именно эта версия.
    pub fn of(effect: &Effect) -> Self {
        Self {
            effect: effect.id().as_str().to_owned(),
            print: Some(effect.fingerprint().to_string()),
        }
    }
}

pub enum CheckErrand {
    /// Просят проверить снова: прежний отказ забывают, если новый ответ может быть другим.
    Again {
        id: String,
        print: Option<Fingerprint>,
    },
    /// Понадобился сам. Известный итог годится, и проверять его второй раз незачем.
    Needed(Arc<Effect>),
}

#[derive(Default)]
pub(super) struct Check {
    turns: Turns,
}

impl Craft for Check {
    type Input = CheckInput;
    type Errand = CheckErrand;

    fn described(&self) -> Described {
        Described {
            id: CHECK,
            summary: "Проверяет эффект со своим кодом: рисует его в отдельном процессе и мерит цену. Незнакомые эффекты открытого монтажа редактор \
                      проверяет сам, и до итога в кадре их нет. Просят об этом, когда проверка сорвалась или её остановили; ошибка в коде на том же \
                      коде даст тот же ответ. Отказ эффекту — это итог, а не провал работы.",
            doing: "Checking an effect",
            occupation: Occupation::Helpers,
            signs: SignsOfLife::Given,
            // Тот же код на той же видеокарте ведёт себя одинаково в любом проекте.
            about: About::Beside,
            rights: &[Right::CompileShaders],
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                EFFECT_UNKNOWN,
                VALUE_UNKNOWN_NAME,
                reasons::HELPER_NOT_STARTED,
            ],
        }
    }

    fn order(&self, input: CheckInput, _: &Asking<'_>) -> Result<Ordered<CheckErrand>, Refusal> {
        let print = input.print.as_deref().map(|text| {
            Fingerprint::parse(text).ok_or_else(|| {
                let unknown = Refusal::new(RefusalCode::Malformed).because(VALUE_UNKNOWN_NAME);
                unknown.in_field("print").with("got", text)
            })
        });
        let errand = CheckErrand::Again {
            id: input.effect,
            print: print.transpose()?,
        };
        Ok(beside_projects(errand, Priority::Interactive))
    }

    /// Всё, чему нужна проба, вместе с уже проверенным: сделанное помнит тот, кто заказывает.
    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, CheckErrand>> {
        let known = &now.memory.ahead.effects;
        let (shown, hidden): (Vec<_>, Vec<_>) = now
            .open
            .documents
            .iter()
            .partition(|own| own.variant == now.open.shown);
        let documents = shown.into_iter().chain(hidden);
        let used = documents.flat_map(|own| unfamiliar_effects(&own.document));
        known.seek(Sought::Montage, used.collect());
        let needed = known.needed().into_iter().map(|effect| {
            Wanted::new(effect.fingerprint().to_string(), move || {
                beside_projects(CheckErrand::Needed(effect), Priority::Background)
            })
        });
        needed.collect()
    }

    /// Работа могла упасть или не дойти до пробы, а эффект без неё в кадре не появится: пусть скажут почему, а не ждут.
    fn will_not_retry(&self, key: &str, memory: &Memory, why: &Refusal) {
        let known = &memory.ahead.effects;
        let needed = known.needed().into_iter();
        let mut needed = needed.filter(|own| own.fingerprint().to_string() == key);
        if let Some(effect) = needed.next() {
            known.is_given_up(&effect, trouble_of(why));
        }
    }

    fn inputs(&self, _: &CheckErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("итог зависит от кода эффекта и видеокарты, а не от проекта")
    }

    fn make(&self, errand: &CheckErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let known = &underway.tools().ahead.known.effects;
        let (effects, is_again) = match errand {
            CheckErrand::Needed(effect) => (vec![Arc::clone(effect)], false),
            CheckErrand::Again { id, print } => (named(known, id, *print)?, true),
        };
        let mut told = Vec::new();
        let mut trouble = None;
        for effect in effects {
            let outcome = self.check(&effect, is_again, underway)?;
            if let Outcome::Refused(Trouble::NotStarted(why)) = &outcome {
                trouble = Some(not_started(why));
            }
            told.push(told_of(&KnownEffect {
                effect,
                standing: Some(EffectStanding::from(&outcome)),
            }));
        }
        // Проба не началась: эффект ни при чём, и ответа о нём нет.
        match trouble {
            Some(refusal) => Err(refusal),
            None => Ok(Made::told(Map::from_iter([(
                "effects".to_owned(),
                json!(told),
            )]))),
        }
    }

    fn readings(&self) -> Vec<Telling> {
        vec![listed()]
    }

    fn read(&self, _: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        let all = memory.ahead.effects.all();
        Ok(Reading {
            items: all.iter().map(told_of).collect(),
            next: None,
        })
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        crate::session::works::proof::Trial::Beside
    }
}

impl Check {
    fn check(
        &self,
        effect: &Arc<Effect>,
        is_again: bool,
        underway: &Underway<'_>,
    ) -> Result<Outcome, Refusal> {
        let ahead = &underway.tools().ahead;
        let known = &ahead.known.effects;
        let before = known.edition();
        let _turn = self.turns.wait_for(CARD, underway, |_| ())?;
        // Пока ждали очереди, его мог проверить сосед: этот ответ свежее любой просьбы.
        let settled = known.settled_since(effect, before);
        let settled = settled.or_else(|| {
            let last = known.settled_since(effect, 0)?;
            is_final(&last, is_again).then_some(last)
        });
        if let Some(outcome) = settled {
            return Ok(outcome);
        }
        let trial = BeingTried::begins(known, effect);
        let judged = (ahead.judging)(underway).map(|judge| {
            if is_again {
                judge.forget(effect);
            }
            judge.judge(effect, &ByTheRow(underway))
        });
        let outcome = match judged {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(Stopped)) => {
                trial.ends(Outcome::Refused(Trouble::Stopped));
                return Err(left());
            }
            Err(refusal) => {
                let why = "there is no graphics card to check it on".to_owned();
                trial.ends(Outcome::Refused(Trouble::NotStarted(why)));
                return Err(refusal);
            }
        };
        trial.ends(outcome.clone());
        Ok(outcome)
    }
}

/// Эффект, который пробуют прямо сейчас. Чем бы работа ни кончилась, проба кончается вместе с ней: иначе об упавшей вечно отвечали бы «идёт».
struct BeingTried<'a> {
    known: &'a KnownEffects,
    effect: &'a Arc<Effect>,
}

impl<'a> BeingTried<'a> {
    fn begins(known: &'a KnownEffects, effect: &'a Arc<Effect>) -> Self {
        known.begin(effect);
        Self { known, effect }
    }

    fn ends(self, outcome: Outcome) {
        self.known.settle(self.effect, outcome);
    }
}

impl Drop for BeingTried<'_> {
    fn drop(&mut self) {
        // Итог уже сказали — здесь менять нечего.
        if self.known.is_underway(self.effect) {
            let refusal = Refusal::new(RefusalCode::Failed).because(reasons::CRASHED);
            let outcome = Outcome::Refused(trouble_of(&refusal));
            self.known.settle(self.effect, outcome);
        }
    }
}

/// Почему об эффекте так ничего и не узнали: сам он тут ни при чём.
fn trouble_of(why: &Refusal) -> Trouble {
    if why.code == RefusalCode::Cancelled {
        return Trouble::Stopped;
    }
    Trouble::NotStarted("the check broke off".to_owned())
}

/// Годится ли известный итог. Кто просит проверить снова, тому прежний срыв не ответ, а кому эффект просто понадобился — ответ: сорвавший работу сам больше не запускается.
const fn is_final(outcome: &Outcome, is_again: bool) -> bool {
    match outcome {
        Outcome::Passed(_) | Outcome::Refused(Trouble::Broken { .. }) => true,
        Outcome::Refused(Trouble::Interrupted) => !is_again,
        Outcome::Refused(Trouble::NotStarted(_) | Trouble::Stopped) => false,
    }
}

/// Проекта такая работа не касается.
fn beside_projects(errand: CheckErrand, priority: Priority) -> Ordered<CheckErrand> {
    Ordered {
        errand,
        about: None,
        answer: Map::new(),
        priority,
    }
}

/// Эффекты с этим именем, которые программа видела: в монтаже, в папке человека или в прошлой пробе.
fn named(
    known: &KnownEffects,
    id: &str,
    print: Option<Fingerprint>,
) -> Result<Vec<Arc<Effect>>, Refusal> {
    let all = known.all().into_iter().map(|own| own.effect);
    let named = all.filter(|own| {
        own.id().as_str() == id && print.is_none_or(|print| own.fingerprint() == print)
    });
    let named: Vec<_> = named.collect();
    if named.is_empty() {
        let unknown = Refusal::new(RefusalCode::NotFound).because(EFFECT_UNKNOWN);
        return Err(unknown.in_field("effect").with("got", id));
    }
    Ok(named)
}

fn not_started(why: &str) -> Refusal {
    Refusal::new(RefusalCode::Failed)
        .because(reasons::HELPER_NOT_STARTED)
        .with("why", why)
}

/// Что известно об эффекте, числами и именами. Слова подбирает тот, кто показывает.
fn told_of(known: &KnownEffect) -> Value {
    let mut told = json!({
        "effect": known.effect.id().as_str(),
        "name": known.effect.name(),
        "print": known.effect.fingerprint().to_string(),
        "state": match &known.standing {
            None => "unchecked",
            Some(EffectStanding::Checking) => "checking",
            Some(EffectStanding::Passed(_)) => "passed",
            Some(EffectStanding::Refused(_)) => "refused",
        },
    });
    match &known.standing {
        Some(EffectStanding::Passed(cost)) => {
            told["frame_ms"] = json!(cost.frame_time(FULL_HD).as_secs_f64() * 1e3);
        }
        Some(EffectStanding::Refused(trouble)) => {
            told["can_check_again"] = json!(trouble.can_change());
            told["why"] = json!(trouble.name());
            if let Trouble::Broken { file, line, reason } = trouble {
                told["file"] = json!(file);
                told["line"] = json!(line);
                told["reason"] = json!(reason);
            }
        }
        None | Some(EffectStanding::Checking) => {}
    }
    told
}

/// Описание чтения `effect.trials`.
fn listed() -> Telling {
    let effect = json!({
        "type": "object",
        "properties": {
            "effect": { "type": "string", "description": "Постоянное имя: `id` из описания эффекта." },
            "name": { "type": "string" },
            "print": { "type": "string", "description": "Отпечаток кода: у каждой версии свой." },
            "state": {
                "enum": ["unchecked", "checking", "passed", "refused"],
                "description": "Рисуют только passed. unchecked лежит в папке, и пробовать его пока незачем.",
            },
            "frame_ms": { "type": "number", "description": "Сколько миллисекунд рисуется кадр 1920×1080." },
            "why": { "enum": ["broken", "interrupted", "not_started", "stopped"] },
            "file": { "type": "string", "description": "Эффект и его файл с ошибкой." },
            "line": { "type": ["integer", "null"] },
            "reason": { "type": "string", "description": "Ошибка словами сборщика шейдеров." },
            "can_check_again": { "type": "boolean", "description": "Может ли новая проверка кончиться иначе." },
        },
        "required": ["effect", "name", "print", "state"],
    });
    Telling {
        id: TRIALS,
        summary: "Эффекты со своим кодом и чем кончилась их проверка: рисуют только прошедшие. У отказа названы причина, файл и строка.",
        input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        output: json!({ "type": "array", "items": effect }),
        // Имена файлов и слова ошибок взяты из кода, который принёс человек.
        rights: &[Right::ReadContent],
        acts_on: ActsOn::Whole,
        refusals: &[],
    }
}
