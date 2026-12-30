//! Итог работы, который становится правкой документа.
//!
//! Исполнитель посчитал в стороне и принёс пакет команд. Дальше это обычная правка заказчика: одна запись истории с его именем и
//! номером его просьбы, новость для всех, общая проверка правил документа. Отличий два. Вместе с правкой под тем же замком
//! кончается и работа, поэтому «готово» без правки и правки без «готово» не бывает. И права второй раз не спрашивают: они те, на
//! которых работу заказали, и действовать обязаны до последнего мига.
//!
//! ```text
//! под замком   ждут ли ещё результата → тот ли проект → не время ли подождать → откуда правят
//! снаружи      не устарели ли входы → собрать пакет → хватает ли на него прав работы
//! под замком   то же ещё раз → выпустить → новость → работа кончена
//! ```
use super::{
    Session,
    files::access_of_all,
    lock::shielded,
    package::{moves_on, report_by_snapshots},
    state::{Inside, Site, told as numbered},
    typed::{refusal_of_own, unexpected},
};
use crate::{
    events::Cause,
    jobs::{Expected, JobRun, Outcome, PROJECT_INPUT, Settled},
    reasons, record,
    rights::{Need, Permit},
    time::Now,
};
use document::{
    editor::{
        Author, Batch, CommandError, EditorCommand, Operation as Named, Ready, Signature,
        Standpoint, Unprepared,
    },
    model::{
        knowledge::Knowledge,
        project::{Place, Project},
    },
};
use operations::{Unborn, label_of};
use protocol::{
    EventBody, InputVersions, OperationId, Refusal, RefusalCode, Revision, Right, Touched, Value,
    VariantId,
};
use serde_json::Map;
use std::cell::RefCell;

/// Что делать с готовым итогом, пока заказчик ведёт что-то рукой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhileInHand {
    /// Подождать, пока отпустит: правка о том же, что у него под рукой.
    Waits,
    /// Положить рядом: файл нашёлся, и жесту он не мешает. `Escape` вернёт только сделанное рукой.
    GoesBeside,
}

/// Почему служба не собрала пакет.
#[derive(Clone, Debug, PartialEq)]
pub enum NotMade {
    /// Отказала команда: пересказывать её слова службе незачем.
    ByDocument(CommandError),
    /// Сама служба: результат документу не подошёл.
    ByService(Refusal),
}

impl From<CommandError> for NotMade {
    fn from(error: CommandError) -> Self {
        Self::ByDocument(error)
    }
}

impl From<Refusal> for NotMade {
    fn from(refusal: Refusal) -> Self {
        Self::ByService(refusal)
    }
}

/// Правка, которую принесла работа. Документ, которого она касается, назван в самой работе: ветка — из
/// [`JobOrder::input`](crate::JobOrder::input).
pub struct JobEdit<'a> {
    /// Монтаж, вид и формат, где команды исполняют.
    pub place: Place,
    pub while_in_hand: WhileInHand,
    /// Что ответить заказчику вместе с итогом. Версию, которая вышла, `revision`, ядро допишет само.
    pub told: Map<String, Value>,
    /// Нынешние версии всего, что служба назвала входами. Разошлись с заказанными — считали не о том.
    pub inputs: &'a dyn Fn(&Project, &Knowledge) -> InputVersions,
    /// Собирает пакет. Зовут не один раз, поэтому собирать его надо по документу, который лежит в пакете.
    pub commands: &'a dyn Fn(&mut Batch) -> Result<(), NotMade>,
}

/// Чем кончилась попытка сдать работу.
#[must_use = "работу, которую не взяли сейчас, приносят снова"]
#[derive(Debug)]
pub enum Finished {
    Settled(Settled),
    /// Рука заказчика занята, или человек как раз расстаётся с проектом. Приносят ещё раз, когда прозвенит
    /// [`Host::ear_for_executors`](super::Host::ear_for_executors).
    NotNow(JobRun),
}

/// Почему правки не будет.
enum Halt {
    /// Работу уже велено остановить.
    Stopped,
    /// Открыт другой проект, или вход стал другим.
    Outdated,
    NotNow,
    Refused(Refusal),
}

impl From<Refusal> for Halt {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

/// Работа, результат которой ещё ждут, и от чьего имени он ляжет.
struct Admitted {
    expected: Expected,
    author: Author,
    variant: VariantId,
}

/// То же вместе с документом, на который он ляжет.
struct Begun {
    admitted: Admitted,
    stand: Standpoint,
    knowledge: Knowledge,
    attempts: u32,
}

/// Правка, готовая выйти.
struct Release {
    ready: Ready,
    label: String,
    touched: Vec<Touched>,
    operation: OperationId,
    told: Map<String, Value>,
}

enum Step {
    Released,
    /// Документ или посчитанное о нём ушли вперёд: сверяют и готовят заново.
    Again,
}

impl Inside {
    /// Можно ли принять итог прямо сейчас. Спрашивают дважды: до того, как пакет собрать, и под тем же замком, под которым он выйдет.
    fn admit_result(
        &mut self,
        run: &JobRun,
        while_in_hand: WhileInHand,
        now: Now,
    ) -> Result<Admitted, Halt> {
        let expected = self.hub.expected(run, now).ok_or(Halt::Stopped)?;
        let input = run.input().ok_or_else(unexpected)?;
        // Править вправе только та, что считала для этого проекта: остальных, открывая другой, остановили.
        if run.versions().get(PROJECT_INPUT) != Some(&self.world.number) {
            return Err(unexpected().into());
        }
        self.check_sound()?;
        // Последняя запись файла не должна гнаться за готовыми работами, а пока человек решает, расставаться ли с проектом, тот под
        // ним не меняется. Рука владельца правит и дальше, но это не рука.
        if !self.no_edits.is_empty() {
            return Err(Halt::NotNow);
        }
        let customer = expected.customer.as_ref();
        let author = customer.map_or(Author::OWNER, |customer| {
            self.people.author_of(customer.client, &customer.standing)
        });
        if while_in_hand == WhileInHand::Waits && self.hands.contains_key(&author) {
            return Err(Halt::NotNow);
        }
        self.branch(input.variant)?;
        Ok(Admitted {
            expected,
            author,
            variant: input.variant,
        })
    }

    fn begin_result(
        &mut self,
        run: &JobRun,
        while_in_hand: WhileInHand,
        now: Now,
    ) -> Result<Begun, Halt> {
        let admitted = self.admit_result(run, while_in_hand, now)?;
        let (author, variant) = (admitted.author, admitted.variant);
        let stand = self.standpoint(author, variant, None)?;
        Ok(Begun {
            admitted,
            // Окну хватает прошлых ответов служб и в его собственных правках.
            stand: if author == Author::OWNER {
                stand.as_shown()
            } else {
                stand
            },
            knowledge: self.branch(variant)?.editor.knowledge().clone(),
            attempts: self.limits.attempts.get(),
        })
    }

    fn release_result(
        &mut self,
        run: &mut Option<JobRun>,
        begun: &Begun,
        (release, while_in_hand): (Release, WhileInHand),
        now: Now,
    ) -> Result<Step, Halt> {
        let same = match run {
            Some(run) => self.admit_result(run, while_in_hand, now).map(drop),
            None => Err(Halt::Stopped),
        };
        let Admitted {
            expected,
            author,
            variant,
        } = &begun.admitted;
        let (author, variant) = (*author, *variant);
        let Release {
            ready,
            label,
            touched,
            operation,
            mut told,
        } = self.keep_if(same, release)?;
        let customer = expected.customer.as_ref();
        let client = customer.map(|customer| customer.client);
        let signature = signature(author, &operation, now).labelled(&label);
        // Входы сверяли по этим ответам служб, а среди входов бывают и они. Документ выпуск сверит сам.
        let known = self.branch(variant)?.editor.knowledge().revision();
        if known != begun.knowledge.revision() {
            self.spent.leave((ready, touched, told));
            return Ok(Step::Again);
        }
        let before = self.revision(variant)?;
        let Ok(outcome) = self.editor(variant)?.release(ready, &signature) else {
            self.spent.leave((touched, told));
            return Ok(Step::Again);
        };
        let revision = numbered(outcome.revision());
        self.spent.leave(outcome);
        if revision == before {
            // Всё уже стоит как надо: рассказывать другим не о чем.
            self.spent.leave(touched);
        } else {
            let cause = Cause {
                client,
                operation: Some(operation),
            };
            self.tell_result(cause, (variant, revision), (label, touched), now);
        }
        told.insert("revision".to_owned(), revision.0.into());
        if let Some(run) = run.take() {
            let ordered = run.versions().clone();
            let done = Outcome::Done(Some(Value::Object(told)));
            // Под этим же замком только что проверили, что результат ждут.
            let settled = self.hub.finish_job(run, done, &ordered, now);
            debug_assert_eq!(settled, Settled::Accepted, "правка вышла, а работа нет");
        }
        Ok(Step::Released)
    }

    fn tell_result(
        &mut self,
        cause: Cause,
        (variant, revision): (VariantId, Revision),
        (label, touched): (String, Vec<Touched>),
        now: Now,
    ) {
        if let (Some(client), Some(operation)) = (cause.client, &cause.operation) {
            record::applied(client, operation, revision);
        }
        let body = EventBody::Edited {
            variant,
            revision,
            label,
            touched,
            from_variant: None,
        };
        self.tell_version(cause, (variant, revision), body, now);
    }
}

fn signature(author: Author, operation: &OperationId, now: Now) -> Signature {
    let signature = Signature::named(author, Named::new(operation.as_str()));
    match now.calendar() {
        Some(made_at) => signature.at(made_at),
        None => signature,
    }
}

impl Session {
    pub(super) fn finish_editing(&self, run: JobRun, edit: &JobEdit<'_>) -> Finished {
        let mut run = Some(run);
        let done = self.carry_result(&mut run, edit);
        // Забрал работу выпуск — она уже принята.
        let Some(run) = run else {
            return Finished::Settled(Settled::Accepted);
        };
        let (outcome, current) = match done {
            Err(Halt::NotNow) => return Finished::NotNow(run),
            Err(Halt::Stopped) => (Outcome::Stopped, None),
            Err(Halt::Outdated) => (Outcome::Done(None), None),
            Err(Halt::Refused(refusal)) => (Outcome::Failed(refusal), Some(run.versions().clone())),
            // Работу выпуск не забрал, а правка вышла: так не бывает.
            Ok(()) => (Outcome::Failed(unexpected()), Some(run.versions().clone())),
        };
        Finished::Settled(self.within(|inside, now| match current {
            Some(current) => inside.hub.finish_job(run, outcome, &current, now),
            None => inside.hub.finish_job_for_nothing(run, outcome, now),
        }))
    }

    fn carry_result(&self, run: &mut Option<JobRun>, edit: &JobEdit<'_>) -> Result<(), Halt> {
        let mut left = None;
        loop {
            let begun = {
                let run = run.as_ref().ok_or(Halt::Stopped)?;
                let begun =
                    self.within(|inside, now| inside.begin_result(run, edit.while_in_hand, now))?;
                let current = shielded(|| (edit.inputs)(begun.stand.current(), &begun.knowledge))?;
                if !run.is_still_about(&current) {
                    return Err(Halt::Outdated);
                }
                begun
            };
            let left = left.get_or_insert(begun.attempts);
            if *left == 0 {
                return Err(moves_on(begun.attempts).into());
            }
            *left -= 1;
            let release = self.prepare_result(&begun, edit)?;
            let step = self.within(|inside, now| {
                inside.release_result(run, &begun, (release, edit.while_in_hand), now)
            })?;
            match step {
                Step::Released => {
                    self.tidy();
                    return Ok(());
                }
                Step::Again => {}
            }
        }
    }

    fn prepare_result(&self, begun: &Begun, edit: &JobEdit<'_>) -> Result<Release, Refusal> {
        let ran = RefCell::new(Vec::new());
        // Команды помнит сам пакет: служба до них не доберётся, и мимо проверки прав ничего не пройдёт.
        let keeping = |batch: &mut Batch| -> Result<Vec<EditorCommand>, NotMade> {
            batch.keep_commands();
            let made = (edit.commands)(batch);
            let stumbled = batch.stumbled().map(|(command, _)| command);
            let all: Vec<_> = batch.commands().iter().chain(stumbled).cloned().collect();
            ran.replace(all.clone());
            made.map(|()| all)
        };
        let stand = &begun.stand;
        let prepared = shielded(|| stand.prepare(edit.place, &[], keeping))?;
        let (ready, all) = prepared.map_err(|why| match why {
            Unprepared::Refused(NotMade::ByService(refusal)) => refusal,
            Unprepared::Refused(NotMade::ByDocument(cause))
            | Unprepared::Overtaken {
                refusal: NotMade::ByDocument(cause),
                ..
            } => {
                let unborn = Unborn::beyond(stand.current());
                refusal_of_own(Some(cause), &ran.take(), &unborn)
            }
            // Правят от нынешней версии, и спорить на ней не с кем.
            Unprepared::Conflict(_) | Unprepared::Overtaken { .. } => unexpected(),
        })?;
        let Admitted {
            expected, variant, ..
        } = &begun.admitted;
        if let Some(permit) = &expected.permit {
            self.check_permitted(permit, *variant, &all)?;
        }
        let report = report_by_snapshots(stand.current(), ready.document(), *variant);
        let operation = match &expected.operation {
            Some(operation) => operation.clone(),
            None => self.name_an_operation()?,
        };
        Ok(Release {
            ready,
            label: label_of(&all),
            touched: report.touched,
            operation,
            told: edit.told.clone(),
        })
    }

    /// Хватает ли прав, по которым работу заказали, на команды, которые она принесла. Спрашивать владельца сейчас уже поздно: чего
    /// служба не назвала при заказе, того она и не сделает, кто бы её ни просил.
    fn check_permitted(
        &self,
        permit: &Permit,
        variant: VariantId,
        commands: &[EditorCommand],
    ) -> Result<(), Refusal> {
        let lacking = |need: &Need| {
            let refusal = Refusal::new(RefusalCode::Forbidden).because(reasons::NOT_GRANTED);
            Refusal {
                missing_right: Some(need.right),
                ..refusal
            }
        };
        let held = permit.needs().into_iter().find(|need| {
            matches!(need.right, Right::EditDirectly | Right::EditOwnVariant)
                && need.variant == Some(variant)
        });
        let direct = Need::new(Right::EditDirectly).in_variant(variant);
        let held = held.ok_or_else(|| lacking(&direct))?;
        let site = Site::held(variant, held.right);
        let demands = self.demands_of_edit(site, access_of_all(&operations::record(commands)))?;
        demands.check_real()?;
        let mut needs = demands.needs.iter();
        let missing = needs.find(|need| !permit.is_for(need));
        missing.map_or(Ok(()), |need| Err(lacking(need)))
    }
}
