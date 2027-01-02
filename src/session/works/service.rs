//! Служба без её типов: такой её держит ряд. Здесь всё, что одинаково у каждой: описание для клиентов, заказ, приём готового.
#[cfg(test)]
use super::proof::halted::Passing;
use super::{
    craft::{
        About, Answers, Asking, Craft, Edit, End, Goods, Inputs, Occupation, Ordered, PriorEdit,
        SignsOfLife, Telling, Yields, inputs_of,
    },
    drafts::{self, Placed, Ready},
    recipe::{Order, Origin, Request, SourceFiles},
    row::Silence,
    standing::Situation,
    tools::{Chosen, Memory},
    underway::{Desk, Underway},
};
use crate::{
    engine::ports::input,
    model::{knowledge::Knowledge, project::Project},
};
use kernel::{
    Acted, Errand, Finished, Host, JobEdit, JobEnd, JobOrder, JobRun, JobSeries, KeptInHistory,
    Learned, NotPublished, Outcome, ProjectTurn, Reading, ReadingAsked, ResultIs, Settled, Warrant,
    reasons,
};
use protocol::{
    Capability, CapabilityKind, HistoryEffect, InputVersions, JobInput, Refusal, RefusalCode,
    Right, Value, VariantId,
};
use serde_json::json;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};

/// Под этим именем в итоге готовой работы лежит то, что заказчику стоит знать: `reason` и `why`, как у отказа.
pub const WARNING: &str = "warning";

pub(super) trait Service: Send + Sync {
    fn capability(&self) -> Capability;
    fn occupation(&self) -> Occupation;
    fn signs(&self) -> SignsOfLife;
    fn about(&self) -> About;
    /// Чем она занята, словами для человека.
    fn doing(&self) -> &'static str;
    /// Пропадёт ли сделанное, если её оборвать: итог у неё один, правка проекта или файл.
    fn is_all_or_nothing(&self) -> bool;
    fn variant_of(&self, input: &Value) -> Option<VariantId>;
    fn order(&self, input: &Value, asking: &Asking<'_>) -> Result<Acted, Refusal>;
    /// О чём её спрашивают.
    fn readings(&self) -> Vec<Capability>;
    fn read(&self, asked: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal>;
    /// За что она взялась бы сама.
    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<WantedOrder<'a>>;
    /// Дело с этим ключом не вышло, и само за него ряд больше не возьмётся.
    fn will_not_retry(&self, key: &str, memory: &Memory, why: &Refusal);
    /// Делает работу и сдаёт её. Осталось то, что сейчас не взяли, — отдаёт это.
    fn work(self: Arc<Self>, host: &Host, run: JobRun, desk: &Desk<'_>) -> Option<Held>;
    /// Называют ли входы всё, что служба прочитала: [`super::proof`].
    #[cfg(test)]
    fn prove_its_inputs(&self);
    /// Что о ней выясняют на её монтаже: [`super::proof::midst`].
    #[cfg(test)]
    fn facts(&self) -> super::proof::midst::Facts;
    /// На чём её проверяют.
    #[cfg(test)]
    fn trial(&self) -> super::proof::Trial;
}

/// То же, что [`Wanted`], но без типов службы.
pub(super) struct WantedOrder<'a> {
    pub key: String,
    pub overtakes: bool,
    pub on_behalf: Option<Warrant>,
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
                run: *run,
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
        rights_by_input: Vec::new(),
        acts_on: telling.acts_on,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: refusals.map(|own| (*own).to_owned()).collect(),
    }
}

pub(super) struct Of<Own>(pub Own);

/// Служба, готовая встать в ряд. Что с ней делают дальше, знает только образец.
pub struct Served {
    pub(super) own: Arc<dyn Service>,
    /// Она же, но заказанную работу держат посередине.
    #[cfg(test)]
    pub(super) halted: super::proof::halted::Halting,
}

impl Served {
    pub fn by(own: impl Craft) -> Self {
        let own = Arc::new(Of(own));
        Self {
            #[cfg(test)]
            halted: super::proof::halted::halting(&own),
            own,
        }
    }
}

/// То, что работа несёт от заказа к исполнителю.
pub(super) struct Parcel<Own> {
    pub errand: Own,
    about: Option<(ProjectTurn, VariantId)>,
    /// Настройки в миг просьбы.
    settings: Chosen,
    origin: Origin,
    /// Файлы библиотеки среди входов.
    files: SourceFiles,
}

impl<Own> Parcel<Own> {
    /// Просьба, из которой вышла работа.
    #[cfg(test)]
    pub fn request(&self) -> Arc<Request> {
        match &self.origin {
            Origin::Asked { request, .. } => Arc::clone(request),
            Origin::Own { key } => panic!("её не просили: {key}"),
        }
    }

    /// Всё, что известно о работе, ещё когда её заказали.
    pub fn order_of<'a>(&'a self, run: &'a JobRun) -> Order<'a> {
        Order {
            service: run.kind(),
            origin: &self.origin,
            settings: &self.settings,
            inputs: run.versions(),
            files: &self.files,
        }
    }
}

/// Работы, которые выходят из просьбы. Этой дорогой идёт и проверка входов: иначе она проверила бы не то, что закажут.
pub(super) fn compose<Own: Craft>(
    own: &Own,
    input: &Value,
    asking: &Asking<'_>,
) -> Result<Acted, Refusal> {
    let request = Request::of(input);
    let input = input::read(input)?;
    let order = |part, input| {
        let request = Arc::clone(&request);
        let ordered = own.order(input, asking)?;
        let first = own.replaced_at_first(&ordered.errand);
        let first = first.map(|own| Inputs::default().replacing(own).versions());
        let job = job_of(
            own,
            ordered,
            Origin::Asked { request, part },
            asking.settings,
        );
        if let Some(first) = first {
            job.check_untouched(&first)?;
        }
        Ok(job)
    };
    Ok(match own.yields() {
        Yields::One => Acted::Ordered(Box::new(order(0, input)?)),
        Yields::Many(split) => {
            let parts = split(input);
            // Не возьмут столько — составлять незачем ни одной.
            asking.asked.admits_jobs(parts.len())?;
            let orders = parts.into_iter().enumerate();
            let orders = orders.map(|(part, input)| order(part, input));
            let orders = orders.collect::<Result<Vec<_>, Refusal>>()?;
            Acted::OrderedAll(Box::new(JobSeries::of(orders)))
        }
    })
}

/// Работа ядра из просьбы, которую служба поняла.
fn job_of<Own: Craft>(
    own: &Own,
    ordered: Ordered<Own::Errand>,
    origin: Origin,
    settings: &Chosen,
) -> JobOrder {
    let Ordered {
        errand,
        about,
        answer,
        priority,
    } = ordered;
    let inputs = about.as_ref().map(|frozen| {
        let seen = (&frozen.document, &frozen.knowledge);
        inputs_of(own, &errand, seen).into_parts()
    });
    let (versions, files) = inputs.unwrap_or_default();
    let over = own.marked_when_over(&errand);
    let parcel = Errand::new(Parcel {
        settings: settings.clone(),
        origin,
        files,
        errand,
        about: about
            .as_ref()
            .map(|frozen| (frozen.project, frozen.variant)),
    });
    let parcel = match over {
        Some(over) => parcel.marking(over),
        None => parcel,
    };
    JobOrder {
        input: about.as_ref().map(|frozen| JobInput {
            variant: frozen.variant,
            revision: frozen.revision,
        }),
        versions,
        result: if about.is_some() {
            ResultIs::ForItsProject
        } else {
            ResultIs::OnItsOwn
        },
        errand: Some(parcel),
        answer,
        ..JobOrder::new(own.described().id, priority)
    }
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
            rights_by_input: Vec::new(),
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

    fn is_all_or_nothing(&self) -> bool {
        let own = self.0.described();
        own.history == HistoryEffect::OneStep || own.rights.contains(&Right::WriteFiles)
    }

    #[cfg(test)]
    fn prove_its_inputs(&self) {
        super::proof::prove(&self.0);
    }

    #[cfg(test)]
    fn facts(&self) -> super::proof::midst::Facts {
        super::proof::midst::facts_of(&self.0)
    }

    #[cfg(test)]
    fn trial(&self) -> super::proof::Trial {
        self.0.trial()
    }

    fn variant_of(&self, input: &Value) -> Option<VariantId> {
        // Вход, который не разобрать, назовёт дальше `order`.
        self.0.variant_of(&input::read(input).ok()?)
    }

    fn order(&self, input: &Value, asking: &Asking<'_>) -> Result<Acted, Refusal> {
        compose(&self.0, input, asking)
    }

    fn readings(&self) -> Vec<Capability> {
        self.0.readings().into_iter().map(capability_of).collect()
    }

    fn read(&self, asked: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        self.0.read(asked, memory)
    }

    fn will_not_retry(&self, key: &str, memory: &Memory, why: &Refusal) {
        self.0.will_not_retry(key, memory, why);
    }

    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<WantedOrder<'a>> {
        let settings = now.settings;
        let wanted = self.0.wanted(now).into_iter();
        let wanted = wanted.map(|own| {
            let origin = Origin::Own {
                key: own.key.clone(),
            };
            WantedOrder {
                key: own.key,
                overtakes: own.overtakes,
                on_behalf: own.on_behalf,
                order: Box::new(move || job_of(&self.0, (own.order)(), origin, settings)),
            }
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
        if let Some((project, _)) = parcel.about {
            // Раньше, чем работа напишет в память: поток служб узнаёт о новом проекте позже и стёр бы написанное.
            desk.tools.memory().opens(project);
        }
        let inputs = |document: &Project, knowledge: &Knowledge| {
            inputs_of(&self.0, &parcel.errand, (document, knowledge)).versions()
        };
        let last_word = || {
            #[cfg(test)]
            self.0.passes(Passing::LastWord, run.id());
            match run.should_stop() {
                true => Err(NotPublished::Stopped),
                false => Ok(()),
            }
        };
        let (made, is_outdated, is_for_good) = {
            let order = (parcel.about, parcel.order_of(&run));
            let underway = Underway::new((host, &run), desk, order, &inputs, &last_word);
            #[cfg(test)]
            let step = || self.0.passes(Passing::Step, run.id());
            #[cfg(test)]
            let underway = underway.watched_by(&step);
            let making = AssertUnwindSafe(|| self.0.make(&parcel.errand, &underway));
            // Слова паники уже в потоке ошибок.
            let made = catch_unwind(making).unwrap_or_else(|_| Err(crashed()));
            if made.is_err() {
                // Вход успел стать другим, а служба споткнулась о прежний: отказ был бы о том, чего уже нет, и повторять просьбу никто не стал бы.
                underway.look_at_inputs();
            }
            let is_for_good = underway.is_for_good();
            (made, underway.is_outdated() && !is_for_good, is_for_good)
        };
        if is_outdated {
            // Досчитали бы — всё равно не приняли бы: вход уже другой.
            finish_outdated(host, run);
            return None;
        }
        let goods = match made {
            Ok(made) => made.open(),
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
        let begin = || host.begin_publishing(&run, &inputs);
        let (placed, end) = match goods {
            Goods::Replacing { mut told, file } => {
                // Прежнего файла после этого нет. Входы сверены вместе с разрешением, и новая сверка могла бы только отнять рассказ о том, что уже случилось. По той же
                // причине и сомнения диска — предупреждение, а не отказ.
                match drafts::publish_over(file, begin, &last_word) {
                    Ok(replaced) => {
                        let warning = replaced.warning();
                        told.extend(warning.map(|warning| (WARNING.to_owned(), warning)));
                        finish_as(host, run, Outcome::Done(Some(Value::Object(told))));
                    }
                    Err(why) => end_unplaced(host, run, why),
                }
                return None;
            }
            Goods::Usual { files, end } if files.is_empty() => (Ok(Vec::new()), end),
            Goods::Usual { files, end } => {
                own_files(host, &run, &files);
                let next = || host.begin_next_file(&run);
                let placed = drafts::publish(files, begin, next, &last_word);
                (placed, end)
            }
        };
        let placed = match placed {
            Ok(placed) => placed,
            Err(why) => {
                end_unplaced(host, run, why);
                return None;
            }
        };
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
        #[cfg(test)]
        self.0.passes(Passing::HandIn, run.id());
        if placed.is_empty() && !is_for_good && run.should_stop() {
            // Всё посчитанное — в ответе, и отменённому он ни к чему. А о сделанном навсегда говорят как есть.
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

/// Готовое на место не встало, и работа на этом кончена.
fn end_unplaced(host: &Host, run: JobRun, why: NotPublished) {
    match why {
        NotPublished::Stopped => finish_as(host, run, Outcome::Stopped),
        NotPublished::Outdated => finish_outdated(host, run),
        NotPublished::Refused(why) => finish_as(host, run, Outcome::Failed(why)),
    }
}

/// Правка вправе назвать то, что служба сделала сама.
pub(super) fn own_files(host: &Host, run: &JobRun, files: &[Ready]) {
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
    fn hand_in_edit(
        &self,
        host: &Host,
        run: JobRun,
        parcel: &Parcel<Own::Errand>,
        edit: &Edit,
    ) -> Finished {
        let inputs = |document: &Project, knowledge: &Knowledge| {
            inputs_of(&self.0, &parcel.errand, (document, knowledge)).versions()
        };
        #[cfg(test)]
        self.0.passes(Passing::HandIn, run.id());
        host.finish_job_editing(
            run,
            &JobEdit {
                place: edit.place,
                while_in_hand: edit.while_in_hand,
                completes: edit.completes.map(PriorEdit::revision),
                // Что служба обещает в своём описании, то с историей и делает.
                kept: match self.0.described().history {
                    HistoryEffect::OneStep => KeptInHistory::Step,
                    HistoryEffect::None => KeptInHistory::Nothing,
                },
                told: &*edit.told,
                inputs: &inputs,
                commands: &*edit.commands,
                last_look: &*edit.last_look,
            },
        )
    }
}

pub(super) fn crashed() -> Refusal {
    Refusal::new(RefusalCode::Failed).because(reasons::CRASHED)
}
