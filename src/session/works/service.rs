//! Служба без её типов: такой её держит ряд. Здесь всё, что одинаково у каждой: описание для клиентов, заказ, приём готового.
use super::{
    craft::{Answers, Asking, Craft, Edit, Files, Made, Occupation, Ordered},
    drafts,
    tools::Tools,
    underway::Underway,
};
use crate::{
    engine::ports::input,
    model::{knowledge::Knowledge, project::Project},
};
use kernel::{
    Errand, Finished, Host, JobEdit, JobEnd, JobOrder, JobRun, Learned, NotPublished, Outcome,
    ProjectTurn, ResultIs, reasons,
};
use protocol::{
    Capability, CapabilityKind, InputVersions, JobInput, Refusal, RefusalCode, Value, VariantId,
};
use serde_json::json;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};

pub(super) trait Service: Send + Sync {
    fn capability(&self) -> Capability;
    fn occupation(&self) -> Occupation;
    fn variant_of(&self, input: &Value) -> Option<VariantId>;
    fn order(&self, input: &Value, asking: &Asking<'_>) -> Result<JobOrder, Refusal>;
    /// Делает работу и сдаёт её. Осталось то, что сейчас не взяли, — отдаёт это.
    fn work(self: Arc<Self>, host: &Host, run: JobRun, tools: &Tools) -> Option<Held>;
}

/// Сдаёт готовое ядру.
type Finish = Box<dyn Fn(&Host, JobRun) -> Finished + Send>;

/// Законченная работа, которую ядро велело принести позже.
pub(super) struct Held {
    run: JobRun,
    finish: Finish,
}

impl Held {
    pub const fn run(&self) -> &JobRun {
        &self.run
    }

    pub fn hand_in(self, host: &Host) -> Option<Self> {
        let Self { run, finish } = self;
        match finish(host, run) {
            Finished::Settled(_) => None,
            Finished::NotNow(run) => Some(Self { run, finish }),
        }
    }
}

pub(super) struct Of<Own>(pub Own);

/// То, что работа несёт от заказа к исполнителю.
struct Parcel<Own> {
    errand: Own,
    about: Option<(ProjectTurn, VariantId)>,
}

impl<Own: Craft> Service for Of<Own> {
    fn capability(&self) -> Capability {
        let own = self.0.described();
        let mut answer = own.answer;
        answer.insert("job".to_owned(), json!({ "type": "integer" }));
        let required: Vec<String> = answer.keys().cloned().collect();
        let shared = [
            reasons::CRASHED,
            reasons::PROJECT_REPLACED,
            reasons::EXECUTORS_STUCK,
            reasons::SESSION_CLOSING,
        ];
        Capability {
            id: own.id.to_owned(),
            kind: CapabilityKind::Job,
            summary: own.summary.to_owned(),
            input: input::schema_of::<Own::Input>(),
            output: json!({ "type": "object", "properties": answer, "required": required }),
            rights: own.rights.to_vec(),
            acts_on: own.acts_on,
            history: own.history,
            can_cancel: true,
            refusals: own
                .refusals
                .iter()
                .chain(&shared)
                .map(|own| (*own).to_owned())
                .collect(),
        }
    }

    fn occupation(&self) -> Occupation {
        self.0.described().occupation
    }

    fn variant_of(&self, input: &Value) -> Option<VariantId> {
        // Вход, который не разобрать, назовёт дальше `order`.
        self.0.variant_of(&input::read(input).ok()?)
    }

    fn order(&self, input: &Value, asking: &Asking<'_>) -> Result<JobOrder, Refusal> {
        let Ordered {
            errand,
            about,
            answer,
            priority,
        } = self.0.order(input::read(input)?, asking)?;
        let versions = about.as_ref().map(|frozen| {
            let (document, knowledge) = (&frozen.document, &frozen.knowledge);
            self.0.inputs(&errand, document, knowledge).versions()
        });
        Ok(JobOrder {
            input: about.as_ref().map(|frozen| JobInput {
                variant: frozen.variant,
                revision: frozen.revision,
            }),
            versions: versions.unwrap_or_default(),
            result: if about.is_some() {
                ResultIs::ForItsProject
            } else {
                ResultIs::OnItsOwn
            },
            errand: Some(Errand::new(Parcel {
                errand,
                about: about.map(|frozen| (frozen.project, frozen.variant)),
            })),
            answer,
            ..JobOrder::new(self.0.described().id, priority)
        })
    }

    fn work(self: Arc<Self>, host: &Host, mut run: JobRun, tools: &Tools) -> Option<Held> {
        let parcel = run
            .take_errand()
            .and_then(Errand::open::<Parcel<Own::Errand>>);
        let Some(parcel) = parcel else {
            // Такую работу завёл кто-то другой: делать нечего.
            let _ = host.finish_job(run, Outcome::Failed(crashed()), &InputVersions::new());
            return None;
        };
        let inputs = |document: &Project, knowledge: &Knowledge| {
            self.0
                .inputs(&parcel.errand, document, knowledge)
                .versions()
        };
        let (made, is_outdated) = {
            let underway = Underway::new((host, &run), tools, parcel.about, &inputs);
            let making = AssertUnwindSafe(|| self.0.make(&parcel.errand, &underway));
            // Слова паники уже в потоке ошибок.
            let made = catch_unwind(making).unwrap_or_else(|_| Err(crashed()));
            (made, underway.is_outdated())
        };
        if is_outdated {
            // Досчитали бы — всё равно не приняли бы: вход уже другой.
            finish_outdated(host, run);
            return None;
        }
        match made {
            Ok(Made::Edit(edit)) => {
                let finish =
                    Box::new(move |host: &Host, run| self.hand_in_edit(host, run, &parcel, &edit));
                return Held { run, finish }.hand_in(host);
            }
            Ok(Made::Files(Files { drafts, told })) => {
                match drafts::publish(drafts, || host.begin_publishing(&run, &inputs)) {
                    Ok(()) => finish_as(host, run, Outcome::Done(Some(Value::Object(told)))),
                    Err(NotPublished::Stopped) => finish_as(host, run, Outcome::Stopped),
                    Err(NotPublished::Outdated) => finish_outdated(host, run),
                    Err(NotPublished::Refused(why)) => finish_as(host, run, Outcome::Failed(why)),
                }
            }
            // Всё посчитанное — в ответе, и отменённому он ни к чему.
            Ok(Made::Told(_) | Made::Learned(_)) | Err(_) if run.should_stop() => {
                finish_as(host, run, Outcome::Stopped);
            }
            Ok(Made::Told(told)) => {
                let end = JobEnd {
                    told: Some(Value::Object(told)),
                    inputs: &inputs,
                    learned: None,
                };
                let _ = host.finish_job_with(run, &end);
            }
            Ok(Made::Learned(Answers { seen, known, told })) => {
                let Some((about, _)) = parcel.about else {
                    // Ответы бывают только о файлах открытого проекта.
                    finish_as(host, run, Outcome::Failed(crashed()));
                    return None;
                };
                let learned = Learned {
                    about,
                    seen,
                    told: known,
                };
                let end = JobEnd {
                    told: Some(Value::Object(told)),
                    inputs: &inputs,
                    learned: Some(&learned),
                };
                let _ = host.finish_job_with(run, &end);
            }
            Err(refusal) => finish_as(host, run, Outcome::Failed(refusal)),
        }
        None
    }
}

/// Кончает работу, входы которой уже сверены или ни к чему: она не вышла, остановлена или её файлы на месте.
fn finish_as(host: &Host, run: JobRun, outcome: Outcome) {
    let ordered = run.versions().clone();
    let _ = host.finish_job(run, outcome, &ordered);
}

/// Вход у этой работы другой: итога у неё нет.
fn finish_outdated(host: &Host, run: JobRun) {
    let _ = host.finish_job(run, Outcome::Done(None), &InputVersions::new());
}

impl<Own: Craft> Of<Own> {
    fn hand_in_edit(
        &self,
        host: &Host,
        run: JobRun,
        parcel: &Parcel<Own::Errand>,
        edit: &Edit,
    ) -> Finished {
        // Дальше диска нет, а подменить файл могли, пока его проверяли или пока ждали руки.
        if let Err(refusal) = (edit.last_look)() {
            let ordered = run.versions().clone();
            return Finished::Settled(host.finish_job(run, Outcome::Failed(refusal), &ordered));
        }
        let inputs = |document: &Project, knowledge: &Knowledge| {
            self.0
                .inputs(&parcel.errand, document, knowledge)
                .versions()
        };
        host.finish_job_editing(
            run,
            &JobEdit {
                place: edit.place,
                while_in_hand: edit.while_in_hand,
                told: &*edit.told,
                inputs: &inputs,
                commands: &*edit.commands,
            },
        )
    }
}

pub(super) fn crashed() -> Refusal {
    Refusal::new(RefusalCode::Failed).because(reasons::CRASHED)
}
