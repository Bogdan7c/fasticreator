//! Служба без её типов: такой её держит ряд. Здесь всё, что одинаково у каждой: описание для клиентов, заказ, приём готового.
use super::{
    craft::{
        About, Answers, Asking, Craft, Edit, End, Made, Occupation, Ordered, SignsOfLife, Telling,
        Yields,
    },
    drafts::{self, Draft, Placed},
    row::Silence,
    standing::Situation,
    tools::{Chosen, Tools},
    underway::{Desk, Underway},
};
use crate::{
    engine::ports::input,
    model::{knowledge::Knowledge, project::Project},
};
use kernel::{
    Acted, Errand, Finished, Host, InputsNow, JobEdit, JobEnd, JobOrder, JobRun, JobSeries,
    Learned, NotPublished, Outcome, ProjectTurn, Reading, ReadingAsked, ResultIs, Settled, reasons,
};
use protocol::{
    Capability, CapabilityKind, HistoryEffect, InputVersions, JobInput, Refusal, RefusalCode,
    Value, VariantId,
};
use serde_json::json;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};

pub(super) trait Service: Send + Sync {
    fn capability(&self) -> Capability;
    fn occupation(&self) -> Occupation;
    fn signs(&self) -> SignsOfLife;
    fn about(&self) -> About;
    /// Чем она занята, словами для человека.
    fn doing(&self) -> &'static str;
    fn variant_of(&self, input: &Value) -> Option<VariantId>;
    fn order(&self, input: &Value, asking: &Asking<'_>) -> Result<Acted, Refusal>;
    /// О чём её спрашивают.
    fn readings(&self) -> Vec<Capability>;
    fn read(&self, asked: &ReadingAsked<'_>, tools: &Tools) -> Result<Reading, Refusal>;
    /// За что она взялась бы сама.
    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<WantedOrder<'a>>;
    /// Делает работу и сдаёт её. Осталось то, что сейчас не взяли, — отдаёт это.
    fn work(self: Arc<Self>, host: &Host, run: JobRun, desk: &Desk<'_>) -> Option<Held>;
    /// Называют ли входы всё, что служба прочитала: [`super::proof`].
    #[cfg(test)]
    fn prove_its_inputs(&self);
}

/// То же, что [`Wanted`], но без типов службы.
pub(super) struct WantedOrder<'a> {
    pub key: String,
    pub overtakes: bool,
    pub order: Box<dyn FnOnce() -> JobOrder + 'a>,
}

/// Говорит просьбе, сколько такой работе можно молчать.
pub(super) fn limit(service: &dyn Service, silence: &Silence, order: &mut JobOrder) {
    if service.signs() == SignsOfLife::Given {
        let silent = silence.of(service.occupation());
        order.limits.silent_ms = u64::try_from(silent.as_millis()).ok();
    }
}

/// Сдаёт готовое ядру.
type Finish = Box<dyn Fn(&Host, JobRun) -> Finished + Send>;

/// Законченная работа, которую ядро велело принести позже.
pub(super) struct Held {
    run: JobRun,
    finish: Finish,
    /// Файлы к ней уже на месте. Не примут её — не будет и их.
    placed: Vec<Placed>,
}

impl Held {
    pub const fn run(&self) -> &JobRun {
        &self.run
    }

    /// Несёт отложенное снова.
    pub fn bring_again(self, host: &Host) -> Option<Self> {
        host.bring_job_again(&self.run);
        self.hand_in(host)
    }

    fn hand_in(self, host: &Host) -> Option<Self> {
        let Self {
            run,
            finish,
            placed,
        } = self;
        if run.should_stop() {
            // Передумали: ни на что смотреть уже не надо, и на диск тоже.
            finish_as(host, run, Outcome::Stopped);
            Placed::take_back_all(placed);
            return None;
        }
        match finish(host, run) {
            Finished::Settled(Settled::Accepted) => {
                Placed::keep_all(placed);
                None
            }
            Finished::Settled(_) => {
                Placed::take_back_all(placed);
                None
            }
            Finished::NotNow(run) => Some(Self {
                run,
                finish,
                placed,
            }),
        }
    }

    /// Сдавать некому, и ждать этого незачем: работа честно кончается отказом. Ядра могло уже и не быть.
    pub fn turn_away(self, host: Option<&Host>, why: Refusal) {
        if let Some(host) = host {
            finish_as(host, self.run, Outcome::Failed(why));
        }
        Placed::take_back_all(self.placed);
    }
}

/// Чтение глазами клиентов.
fn capability_of(telling: Telling) -> Capability {
    let refusals = telling.refusals.iter();
    Capability {
        id: telling.id.to_owned(),
        kind: CapabilityKind::Query,
        summary: telling.summary.to_owned(),
        input: telling.input,
        output: telling.output,
        rights: telling.rights.to_vec(),
        acts_on: telling.acts_on,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: refusals.map(|own| (*own).to_owned()).collect(),
    }
}

pub(super) struct Of<Own>(pub Own);

/// То, что работа несёт от заказа к исполнителю.
struct Parcel<Own> {
    errand: Own,
    about: Option<(ProjectTurn, VariantId)>,
    /// Настройки в миг просьбы.
    settings: Chosen,
}

impl<Own: Craft> Service for Of<Own> {
    fn capability(&self) -> Capability {
        let own = self.0.described();
        let mut answer = own.answer;
        match self.0.yields() {
            Yields::One => answer.insert("job".to_owned(), json!({ "type": "integer" })),
            Yields::Many(_) => {
                let jobs = json!({ "type": "array", "items": { "type": "integer" } });
                answer.insert("jobs".to_owned(), jobs)
            }
        };
        let required: Vec<String> = answer.keys().cloned().collect();
        let shared = [
            reasons::CRASHED,
            reasons::PROJECT_REPLACED,
            reasons::EXECUTORS_STUCK,
            reasons::SESSION_CLOSING,
            reasons::JOB_SILENT,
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

    fn signs(&self) -> SignsOfLife {
        self.0.described().signs
    }

    fn about(&self) -> About {
        self.0.described().about
    }

    fn doing(&self) -> &'static str {
        self.0.described().doing
    }

    #[cfg(test)]
    fn prove_its_inputs(&self) {
        super::proof::prove(&self.0);
    }

    fn variant_of(&self, input: &Value) -> Option<VariantId> {
        // Вход, который не разобрать, назовёт дальше `order`.
        self.0.variant_of(&input::read(input).ok()?)
    }

    fn order(&self, input: &Value, asking: &Asking<'_>) -> Result<Acted, Refusal> {
        let input = input::read(input)?;
        let order = |input| {
            let ordered = self.0.order(input, asking)?;
            Ok(self.job_of(ordered, asking.settings))
        };
        Ok(match self.0.yields() {
            Yields::One => Acted::Ordered(Box::new(order(input)?)),
            Yields::Many(split) => {
                let orders = split(input).into_iter().map(order);
                let orders = orders.collect::<Result<Vec<_>, Refusal>>()?;
                Acted::OrderedAll(Box::new(JobSeries::of(orders)))
            }
        })
    }

    fn readings(&self) -> Vec<Capability> {
        self.0.readings().into_iter().map(capability_of).collect()
    }

    fn read(&self, asked: &ReadingAsked<'_>, tools: &Tools) -> Result<Reading, Refusal> {
        self.0.read(asked, tools)
    }

    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<WantedOrder<'a>> {
        let settings = now.settings;
        let wanted = self.0.wanted(now).into_iter();
        let wanted = wanted.map(|own| WantedOrder {
            key: own.key,
            overtakes: own.overtakes,
            order: Box::new(move || self.job_of((own.order)(), settings)),
        });
        wanted.collect()
    }

    fn work(self: Arc<Self>, host: &Host, mut run: JobRun, desk: &Desk<'_>) -> Option<Held> {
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
            let order = (parcel.about, &parcel.settings);
            let underway = Underway::new((host, &run), desk, order, &inputs);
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
        let Made { files, end } = match made {
            Ok(made) => made,
            // Служба бросила дело, потому что велели: её отказ здесь ни при чём.
            Err(_) if run.should_stop() => {
                finish_as(host, run, Outcome::Stopped);
                return None;
            }
            Err(refusal) => {
                finish_as(host, run, Outcome::Failed(refusal));
                return None;
            }
        };
        let (run, placed) = place((host, run), files, &inputs)?;
        let (told, learned) = match end {
            End::Edit(edit) => {
                if !placed.is_empty() {
                    // Сдавать правку можно и долго: файл на месте, а передумать ещё не поздно.
                    host.end_publishing(&run);
                }
                let finish =
                    Box::new(move |host: &Host, run| self.hand_in_edit(host, run, &parcel, &edit));
                let held = Held {
                    run,
                    finish,
                    placed,
                };
                return held.hand_in(host);
            }
            End::Told(told) => (told, None),
            End::Learned(Answers { seen, known, told }) => {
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
                if !placed.is_empty() {
                    // Документ узнаёт ответы, пока их ждут: переезд файла этого не решает.
                    host.end_publishing(&run);
                }
                (told, Some(learned))
            }
        };
        if placed.is_empty() && run.should_stop() {
            // Всё посчитанное — в ответе, и отменённому он ни к чему.
            finish_as(host, run, Outcome::Stopped);
            return None;
        }
        let end = JobEnd {
            told: Some(Value::Object(told)),
            inputs: &inputs,
            learned: learned.as_ref(),
        };
        if host.finish_job_with(run, &end) == Settled::Accepted {
            Placed::keep_all(placed);
        } else {
            Placed::take_back_all(placed);
        }
        None
    }
}

/// Ставит файлы работы на место. Не вышло — работа на этом кончена, и ответа нет.
fn place(
    (host, run): (&Host, JobRun),
    files: Vec<Box<dyn Draft>>,
    inputs: &InputsNow<'_>,
) -> Option<(JobRun, Vec<Placed>)> {
    if files.is_empty() {
        return Some((run, Vec::new()));
    }
    own_files(host, &run, &files);
    let begin = || host.begin_publishing(&run, inputs);
    match drafts::publish(files, begin, || run.placed_one(), || run.should_stop()) {
        Ok(placed) => return Some((run, placed)),
        Err(NotPublished::Stopped) => finish_as(host, run, Outcome::Stopped),
        Err(NotPublished::Outdated) => finish_outdated(host, run),
        Err(NotPublished::Refused(why)) => finish_as(host, run, Outcome::Failed(why)),
    }
    None
}

/// Правка вправе назвать то, что служба сделала сама.
pub(super) fn own_files(host: &Host, run: &JobRun, files: &[Box<dyn Draft>]) {
    let places = files.iter().filter_map(|file| file.place());
    places.for_each(|place| host.own_file(run, place.to_owned()));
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
    /// Работа ядра из просьбы, которую служба поняла.
    fn job_of(&self, ordered: Ordered<Own::Errand>, settings: &Chosen) -> JobOrder {
        let Ordered {
            errand,
            about,
            answer,
            priority,
        } = ordered;
        let versions = about.as_ref().map(|frozen| {
            let (document, knowledge) = (&frozen.document, &frozen.knowledge);
            self.0.inputs(&errand, document, knowledge).versions()
        });
        JobOrder {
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
                settings: settings.clone(),
                errand,
                about: about.map(|frozen| (frozen.project, frozen.variant)),
            })),
            answer,
            ..JobOrder::new(self.0.described().id, priority)
        }
    }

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
                completes: edit.completes,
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
