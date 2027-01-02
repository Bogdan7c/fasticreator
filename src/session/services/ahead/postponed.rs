//! Просьбы об отрезке, которым сейчас не хватает места в кеше или чужой работы.
//!
//! Ждать можно и час, а рука у помощника одна, и нужна она не только им. Поэтому ждёт не работа, а намерение: работа кончается и говорит, чего не хватило, просьба остаётся здесь, а
//! служба заказывает её снова, когда недостающее появилось. Снимает её `cache.forget`, и другой проект тоже.
use super::range::{Begun, FramesInput};
use crate::{
    engine::{ahead::AskedFrames, ports::input},
    session::works::{
        asker::{Asker, Whose},
        craft::{
            About, Asking, Craft, Described, Inputs, Made, Occupation, Ordered, SignsOfLife,
            Telling,
        },
        tools::Memory,
        underway::Underway,
    },
};
use kernel::{Reading, ReadingAsked, Warrant, reasons};
use operations::wire::time::Span;
use protocol::{ActsOn, HistoryEffect, Priority, Refusal, RefusalCode, Right, Value, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub const FORGET: &str = "cache.forget";
pub const WAITING: &str = "cache.waiting";

/// Сколько просьб помнить. Не настройка: это предел памяти, до него доходит только программа, которая просит, не читая ответов.
const KEPT_AT_MOST: usize = 64;

/// Так начинаются ключи дел, за которые берутся по этим просьбам.
const KEY: &str = "range:";

/// Чего не хватило.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lack {
    /// Места в кеше. Число — сколько раз к тому мигу пришло то, из чего рисуют: недостающее делает и экспорт, и тогда места уже не нужно.
    Room(u64),
    /// Масок или накидок: их прямо сейчас делает другая служба. Число — сколько их было, когда хватились.
    Masks([u64; 2]),
}

impl Lack {
    /// Имя для программ.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Room(_) => "room",
            Self::Masks(_) => "masks",
        }
    }
}

/// Что сейчас с просьбой.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Waits(Lack),
    /// За неё взялись снова. Готовая доля, если она известна.
    Underway(Option<f32>),
}

/// Просьба: её повторяют словами, а не снимком. Монтаж за это время могли и поправить, а просили место в нём.
#[derive(Clone)]
pub struct Request {
    pub(super) variant: VariantId,
    pub(super) input: FramesInput,
    /// Что из неё уже сделано.
    pub(super) begun: Option<Begun>,
}

/// Просьба глазами остальных.
#[derive(Clone, Debug)]
pub struct Listed {
    pub number: u64,
    pub variant: VariantId,
    pub range: Span,
    pub stage: Stage,
}

/// О какой просьбе речь, когда её оставляют ждать.
pub(super) enum Waiting {
    /// О только что присланной: её номера ещё нет.
    New(Asker),
    /// О той, что уже помнят под этим номером.
    Again(u64),
}

/// Что вышло из просьбы снять просьбу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dropped {
    /// Больше не ждёт: либо снята, либо осталась другим.
    Done,
    /// Такой нет.
    Nothing,
    /// Есть, но просил не тот, кто снимает.
    NotOwn,
}

/// Просьба, за которую пора взяться или уже взялись.
pub(super) struct Due {
    pub number: u64,
    pub variant: VariantId,
    /// Имя дела. С каждым разом другое: под прежним сделанного второй раз не закажут.
    pub key: String,
    /// На чьём праве. `None` — это дело хозяина.
    pub on_behalf: Option<Warrant>,
}

/// Память. Копия — та же самая.
#[derive(Clone, Default)]
pub struct Postponed(Arc<Mutex<Requests>>);

#[derive(Default)]
struct Requests {
    last: u64,
    all: Vec<Kept>,
}

struct Kept {
    number: u64,
    request: Request,
    /// Кто просил. Не осталось никого, чья просьба в силе, — не ждут.
    askers: Vec<Asker>,
    /// Который раз за неё берутся.
    tries: u64,
    stage: Stage,
    /// Пока просьба жива, на полосе над линейкой видно, что эти куски ждут.
    _shown: Option<AskedFrames>,
}

impl Postponed {
    fn requests(&self) -> MutexGuard<'_, Requests> {
        // Перемены неделимы: упавший хозяин их не портит.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Просьба ждёт. Ответ — номер, а `None` — её тем временем сняли, помнить больше некуда или прав под ней уже нет.
    pub(super) fn waits(
        &self,
        which: Waiting,
        request: Request,
        lack: Lack,
        shown: Option<AskedFrames>,
    ) -> Option<u64> {
        let mut requests = self.requests();
        let same = |own: &&mut Kept| match &which {
            Waiting::Again(number) => own.number == *number,
            // О том же самом второй раз не помнят.
            Waiting::New(_) => {
                own.request.variant == request.variant && own.request.input == request.input
            }
        };
        if let Some(own) = requests.all.iter_mut().find(same) {
            own.request = request;
            own.tries += 1;
            own.stage = Stage::Waits(lack);
            own._shown = shown;
            if let Waiting::New(asker) = which {
                // Тот же клиент просит заново — действует новое разрешение.
                own.askers
                    .retain(|former| former.client() != asker.client());
                own.askers.push(asker);
            }
            return Some(own.number);
        }
        let Waiting::New(asker) = which else {
            return None;
        };
        if requests.all.len() >= KEPT_AT_MOST {
            return None;
        }
        requests.last += 1;
        let number = requests.last;
        requests.all.push(Kept {
            number,
            request,
            askers: vec![asker],
            tries: 0,
            stage: Stage::Waits(lack),
            _shown: shown,
        });
        Some(number)
    }

    /// Больше не ждать того, кто это говорит. Просьбу хозяина программа не трогает, а общую оставляет остальным.
    pub(super) fn drops(&self, number: u64, whose: Whose) -> Dropped {
        let mut requests = self.requests();
        let Some(place) = requests.all.iter().position(|own| own.number == number) else {
            return Dropped::Nothing;
        };
        let own = &mut requests.all[place];
        if let Whose::Client(client) = whose {
            let before = own.askers.len();
            own.askers.retain(|asker| asker.client() != Some(client));
            if own.askers.len() == before {
                return Dropped::NotOwn;
            }
            // Начатое могло стоять на праве ушедшего: за просьбу берутся заново.
            own.tries += 1;
            if !own.askers.is_empty() {
                return Dropped::Done;
            }
        }
        requests.all.remove(place);
        Dropped::Done
    }

    /// Забывает тех, кто лишился права, а с ними и просьбы, которые больше никому не нужны. Вернувшееся право их не возвращает.
    fn forget_lapsed(requests: &mut Requests) {
        requests.all.retain_mut(|own| {
            let before = own.askers.len();
            own.askers.retain(Asker::stands);
            if own.askers.len() != before {
                own.tries += 1;
            }
            !own.askers.is_empty()
        });
    }

    /// За неё взялись. `None` — её уже сняли.
    pub(super) fn starts(&self, number: u64) -> Option<Request> {
        let mut requests = self.requests();
        let own = requests.all.iter_mut().find(|own| own.number == number)?;
        own.stage = Stage::Underway(None);
        Some(own.request.clone())
    }

    pub(super) fn did(&self, number: u64, share: f32) {
        let mut requests = self.requests();
        if let Some(own) = requests.all.iter_mut().find(|own| own.number == number) {
            own.stage = Stage::Underway(Some(share));
        }
    }

    /// Работу остановили ради другой, а просьба осталась: за неё возьмутся сразу, как освободится рука.
    pub(super) fn is_interrupted(&self, number: u64) {
        let mut requests = self.requests();
        if let Some(own) = requests.all.iter_mut().find(|own| own.number == number) {
            own.tries += 1;
            own.stage = Stage::Underway(None);
        }
    }

    /// Просьба исполнена, сорвалась, или её сняли. Ответ — была ли такая.
    pub(super) fn is_over(&self, number: u64) -> bool {
        let mut requests = self.requests();
        let before = requests.all.len();
        requests.all.retain(|own| own.number != number);
        requests.all.len() < before
    }

    /// Дело с этим ключом не вышло, и сама служба за него больше не возьмётся: работа могла упасть и ничего о просьбе не сказать. Который это был раз, неважно. Ответ — было ли это делом просьбы.
    pub(super) fn is_lost(&self, key: &str) -> bool {
        let number = key.strip_prefix(KEY).and_then(|own| own.split_once(':'));
        let number = number.and_then(|(number, _)| number.parse().ok());
        number.is_some_and(|number| self.is_over(number))
    }

    pub(super) fn forget(&self) {
        self.requests().all.clear();
    }

    /// За что браться сейчас, по порядку просьб. `has_come` — появилось ли недостающее. То, за что уже взялись, называют тоже: перестать — значит велеть бросить.
    pub(super) fn due(&self, has_come: impl Fn(VariantId, Lack) -> bool) -> Vec<Due> {
        let mut requests = self.requests();
        Self::forget_lapsed(&mut requests);
        let due = requests.all.iter().filter(|own| match own.stage {
            Stage::Waits(lack) => has_come(own.request.variant, lack),
            Stage::Underway(_) => true,
        });
        due.map(|own| Due {
            number: own.number,
            variant: own.request.variant,
            key: format!("{KEY}{}:{}", own.number, own.tries),
            on_behalf: Asker::on_behalf(own.askers.iter()),
        })
        .collect()
    }

    /// Все живые просьбы, по порядку.
    pub fn listed(&self) -> Vec<Listed> {
        let mut requests = self.requests();
        Self::forget_lapsed(&mut requests);
        let listed = requests.all.iter().map(|own| Listed {
            number: own.number,
            variant: own.request.variant,
            range: own.request.input.range.clone(),
            stage: own.stage,
        });
        listed.collect()
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ForgetInput {
    /// Номер просьбы: его называют итог `cache.prepare` и чтение `cache.waiting`.
    pub request: u64,
}

/// `cache.forget`: больше не ждать.
pub(super) struct Forget;

impl Craft for Forget {
    type Input = ForgetInput;
    type Errand = ForgetInput;

    fn described(&self) -> Described {
        Described {
            id: FORGET,
            summary: "Снимает просьбу cache.prepare, которая ждёт места в кеше или масок. Программа снимает только то, что просила сама, хозяин окна — любую. Уже нарисованное остаётся в кеше. За просьбу успели взяться снова — работу бросают.",
            doing: "Taking a request back",
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::Beside,
            // Остановить своё вправе всякий, кто это просил: прав для этого не нужно, как и для `job.cancel`.
            rights: &[],
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[reasons::NOTHING_WAITS, reasons::OWNER_ONLY],
        }
    }

    fn order(&self, input: ForgetInput, _: &Asking<'_>) -> Result<Ordered<ForgetInput>, Refusal> {
        Ok(Ordered {
            errand: input,
            about: None,
            answer: Map::new(),
            priority: Priority::Interactive,
        })
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    fn inputs(
        &self,
        _: &ForgetInput,
        _: &crate::model::project::Project,
        _: &crate::model::knowledge::Knowledge,
    ) -> Inputs {
        Inputs::none("просьбу узнают по номеру, а не по монтажу")
    }

    fn make(&self, input: &ForgetInput, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let tools = underway.tools();
        let postponed = &tools.ahead.known.postponed;
        let refused = match postponed.drops(input.request, Whose::stopped_by(underway)) {
            Dropped::Done => None,
            Dropped::Nothing => Some((RefusalCode::NotFound, reasons::NOTHING_WAITS)),
            Dropped::NotOwn => Some((RefusalCode::Forbidden, reasons::OWNER_ONLY)),
        };
        if let Some((code, reason)) = refused {
            return Err(Refusal::new(code).because(reason).in_field("request"));
        }
        // Работа, которая успела начаться, узнаёт об этом сразу.
        tools.attention.stir();
        Ok(Made::told(Map::new()))
    }

    fn readings(&self) -> Vec<Telling> {
        vec![waiting()]
    }

    fn read(&self, _: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        let listed = memory.ahead.postponed.listed().into_iter();
        let items = listed.map(|own| {
            let (state, waits_for) = match own.stage {
                Stage::Waits(lack) => ("waiting", Some(lack.name())),
                Stage::Underway(_) => ("running", None),
            };
            let mut told = json!({
                "request": own.number,
                "variant": own.variant,
                "range": own.range,
                "state": state,
            });
            if let Some(waits_for) = waits_for {
                told["waits_for"] = json!(waits_for);
            }
            told
        });
        Ok(Reading {
            items: Value::Array(items.collect()),
            next: None,
        })
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        crate::session::works::proof::Trial::Beside
    }
}

/// Описание чтения `cache.waiting`.
fn waiting() -> Telling {
    let request = json!({
        "type": "object",
        "properties": {
            "request": { "type": "integer", "description": "Номер просьбы: с ним её снимает cache.forget." },
            "variant": { "type": "integer", "description": "Ветка." },
            "range": input::schema_of::<Span>(),
            "state": {
                "enum": ["waiting", "running"],
                "description": "running — недостающее появилось, и за просьбу взялись снова.",
            },
            "waits_for": {
                "enum": ["room", "masks"],
                "description": "room — места в кеше, masks — масок или накидок, которые прямо сейчас делают.",
            },
        },
        "required": ["request", "variant", "range", "state"],
    });
    Telling {
        id: WAITING,
        summary: "Просьбы о кадрах отрезка (cache.prepare с полем frames), которым не хватило места в кеше или масок: служба вернётся к ним сама.",
        input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        output: json!({ "type": "array", "items": request }),
        rights: &[Right::ReadProject],
        acts_on: ActsOn::Whole,
        refusals: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(end: &str) -> Request {
        let input = json!({ "range": { "start": "0s", "end": end } });
        Request {
            variant: VariantId::MAIN,
            input: serde_json::from_value(input).unwrap(),
            begun: None,
        }
    }

    fn keys(postponed: &Postponed, has_come: bool) -> Vec<String> {
        let due = postponed.due(|_, _| has_come).into_iter();
        due.map(|own| own.key).collect()
    }

    /// Просьба ждёт, пока недостающее не появится, берутся за неё каждый раз под новым именем, а снятую не возвращает и работа, которая ещё шла.
    #[test]
    fn a_request_lives_until_it_is_done_or_taken_back() {
        let postponed = Postponed::default();
        let first = postponed
            .waits(
                Waiting::New(Asker::Owner),
                request("3s"),
                Lack::Room(0),
                None,
            )
            .unwrap();
        let again = postponed.waits(
            Waiting::New(Asker::Owner),
            request("3s"),
            Lack::Room(0),
            None,
        );
        assert_eq!(again, Some(first), "о том же самом второй раз не помнят");
        let second = postponed
            .waits(
                Waiting::New(Asker::Owner),
                request("6s"),
                Lack::Room(0),
                None,
            )
            .unwrap();
        assert_eq!(keys(&postponed, false), Vec::<String>::new());
        let due = keys(&postponed, true);
        assert_eq!(due.len(), 2);

        assert!(postponed.starts(first).is_some());
        postponed.did(first, 0.5);
        assert_eq!(
            keys(&postponed, false),
            [due[0].clone()],
            "взялись — не бросают"
        );
        postponed.waits(Waiting::Again(first), request("3s"), Lack::Room(0), None);
        assert_ne!(keys(&postponed, true)[0], due[0]);

        assert!(postponed.is_over(first) && !postponed.is_over(first));
        let late = postponed.waits(Waiting::Again(first), request("3s"), Lack::Room(0), None);
        assert_eq!(late, None, "её уже сняли");
        assert!(postponed.starts(first).is_none());
        let left: Vec<u64> = postponed.listed().iter().map(|own| own.number).collect();
        assert_eq!(left, [second]);
        postponed.forget();
        assert!(postponed.listed().is_empty());
    }

    /// Программа, которая просит и не читает ответов, памяти не съест.
    #[test]
    fn only_so_many_requests_are_kept() {
        let postponed = Postponed::default();
        let ask = |second: usize| {
            postponed.waits(
                Waiting::New(Asker::Owner),
                request(&format!("{second}s")),
                Lack::Room(0),
                None,
            )
        };
        assert!((1..=KEPT_AT_MOST).all(|second| ask(second).is_some()));
        assert_eq!(ask(KEPT_AT_MOST + 1), None);
        assert_eq!(postponed.listed().len(), KEPT_AT_MOST);
    }
}
