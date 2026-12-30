//! Служба без её типов: такой её держит ряд. Здесь всё, что одинаково у каждой: описание для клиентов, заказ, приём готового.
use super::{
    craft::{Asking, Craft, Edit, Made, Occupation, Ordered},
    tools::Tools,
    underway::Underway,
};
use crate::{
    engine::ports::input,
    model::{knowledge::Knowledge, project::Project},
};
use kernel::{
    Errand, Finished, Host, JobEdit, JobOrder, JobRun, Outcome, ProjectTurn, ResultIs, reasons,
};
use operations::Access;
use protocol::{
    Capability, CapabilityKind, InputVersions, JobInput, Priority, Refusal, RefusalCode, Value,
    VariantId,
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
    fn access(&self, input: &Value) -> Result<Vec<Access>, Refusal>;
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
        // Вход, который не разобрать, назовёт дальше `access`.
        self.0.variant_of(&input::read(input).ok()?)
    }

    fn access(&self, input: &Value) -> Result<Vec<Access>, Refusal> {
        self.0.access(&input::read(input)?)
    }

    fn order(&self, input: &Value, asking: &Asking<'_>) -> Result<JobOrder, Refusal> {
        let Ordered {
            errand,
            about,
            answer,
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
            // Просил человек или программа за него: он ждёт.
            ..JobOrder::new(self.0.described().id, Priority::Interactive)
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
        let (made, is_outdated) = {
            let inputs = |document: &Project, knowledge: &Knowledge| {
                self.0
                    .inputs(&parcel.errand, document, knowledge)
                    .versions()
            };
            let underway = Underway::new((host, &run), tools, parcel.about, &inputs);
            let making = AssertUnwindSafe(|| self.0.make(&parcel.errand, &underway));
            // Слова паники уже в потоке ошибок.
            let made = catch_unwind(making).unwrap_or_else(|_| Err(crashed()));
            (made, underway.is_outdated())
        };
        let outcome = match made {
            // Досчитали бы — всё равно не приняли бы: вход уже другой.
            _ if is_outdated => {
                let _ = host.finish_job(run, Outcome::Done(None), &InputVersions::new());
                return None;
            }
            Ok(Made::Edit(edit)) => {
                let finish =
                    Box::new(move |host: &Host, run| self.publish(host, run, &parcel, &edit));
                return Held { run, finish }.hand_in(host);
            }
            Ok(Made::Told(told)) => Outcome::Done(Some(Value::Object(told))),
            Err(_) if run.should_stop() => Outcome::Stopped,
            Err(refusal) => Outcome::Failed(refusal),
        };
        let current = self.current_inputs(host, &parcel);
        let _ = host.finish_job(run, outcome, &current);
        None
    }
}

impl<Own: Craft> Of<Own> {
    fn publish(
        &self,
        host: &Host,
        run: JobRun,
        parcel: &Parcel<Own::Errand>,
        edit: &Edit,
    ) -> Finished {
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
                told: edit.told.clone(),
                inputs: &inputs,
                commands: &*edit.commands,
            },
        )
    }

    /// Нынешние версии входов. Документа уже нет — нет и их, и результат к нему не относится.
    fn current_inputs(&self, host: &Host, parcel: &Parcel<Own::Errand>) -> InputVersions {
        let frozen = parcel
            .about
            .map(|(project, variant)| host.frozen(project, variant));
        match frozen {
            Some(Ok(frozen)) => self
                .0
                .inputs(&parcel.errand, &frozen.document, &frozen.knowledge)
                .versions(),
            Some(Err(_)) | None => InputVersions::new(),
        }
    }
}

pub(super) fn crashed() -> Refusal {
    Refusal::new(RefusalCode::Failed).because(reasons::CRASHED)
}
