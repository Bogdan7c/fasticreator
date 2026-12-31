//! Назвала ли служба входом всё, что прочитала.
//!
//! Забытый вход не виден ничем: работа кончается хорошо и кладёт на монтаж посчитанное по прежнему. Поэтому его ищут. У документа меняют по одному
//! полю и сравнивают два итога на новом документе: посчитанный раньше и посчитанный заново. Итоги разные, а входы те же — служба прочитала то, чего не
//! назвала. Списка полей здесь нет: их называет сам формат файла.
//!
//! Служба даёт только монтаж и просьбу ([`Trial`]), а зовут проверку у каждой из [`super::all`] сами.
use super::{
    craft::{About, Asking, Craft, End, Inputs, Made},
    fake::{self, NoCard},
    helpers::Helpers,
    tools::Tools,
    underway::{Desk, Underway},
};
use crate::{
    export::{ExportDesk, fake::FakeRunner},
    model::{knowledge::Knowledge, project::Project},
    session::{
        ClientSettings, EnginePorts, ProgramPorts,
        project::{Errands, ProjectActions},
    },
};
use document::{
    editor::{Basis, Batch, Rehearsal},
    project_file::{Variation, variations},
};
use kernel::{Asked, Frozen, Host, JobOrder, MayLose, NotMade, Opened};
use protocol::{InputVersions, OperationId, Priority, Refusal, Value, VariantId};
use serde_json::Map;
use std::{sync::Arc, time::Duration};

/// На чём проверять службу.
pub enum Trial {
    On(Box<Stage>),
    /// До проекта ей дела нет ([`About::Beside`]), и входов у неё не бывает.
    Beside,
}

/// Монтаж и просьба о нём. Чем богаче монтаж, тем больше полей сменят: дорожки, клипы, эффекты, маски, которые службе не безразличны, обязаны в нём быть.
pub struct Stage {
    pub film: Project,
    pub input: Value,
    pub tools: Tools,
    /// Другие ответы служб о том же монтаже: по полям их не разобрать.
    pub answers: Vec<Knowledge>,
}

impl Stage {
    pub fn of(film: Project, input: Value) -> Trial {
        let desk = ExportDesk::new(Box::new(FakeRunner::default()), 1);
        Trial::On(Box::new(Self {
            film,
            input,
            tools: fake::tools(Arc::new(NoCard::default()), &desk),
            answers: Vec::new(),
        }))
    }
}

/// Итог, каким его увидят: документ после правки и рассказ о ней. Отказ сравнивают по причине.
type Laid = Result<(Project, Map<String, Value>), Option<String>>;

/// Падает, если служба прочитала то, чего не назвала. В сообщении — какое поле.
pub fn prove<Own: Craft>(service: &Own) {
    let own = service.described();
    let stage = match service.trial() {
        Trial::On(stage) => stage,
        Trial::Beside => {
            assert_eq!(own.about, About::Beside, "{}: служба о проекте", own.id);
            return;
        }
    };
    assert_eq!(own.about, About::Project, "{}", own.id);
    let lab = Lab::of(&stage);
    let known = Knowledge::default();
    let (original, others) = variations(&stage.film).unwrap();
    assert!(others.len() > 10, "{}: менять в монтаже нечего", own.id);
    let read = |variation: &Variation| variation.document().unwrap();
    let first = lab.work(service, &read(&original), &known);
    let is_useful = first.lay_on(&read(&original), &known);
    assert!(
        is_useful.is_ok(),
        "{}: и сам монтаж службе не подошёл: {is_useful:?}",
        own.id
    );
    let mut forgotten = Vec::new();
    let mut seen = 0;
    let others = others.iter().map(|other| (other, &known));
    let answers = stage.answers.iter().map(|answers| (&original, answers));
    for (variation, known) in others.chain(answers) {
        if first.inputs_of(service, &read(variation), known) != first.inputs {
            seen += 1;
            continue;
        }
        let late = first.lay_on(&read(variation), known);
        let fresh = lab.work(service, &read(variation), known);
        if late != fresh.lay_on(&read(variation), known) {
            let field = Some(&variation.field).filter(|field| !field.is_empty());
            forgotten.push(field.map_or("ответы других служб", String::as_str));
        }
    }
    assert!(seen > 0, "{}: входы не заметили ни одной перемены", own.id);
    assert!(
        forgotten.is_empty(),
        "{} читает это, а входом не называет:\n{}",
        own.id,
        forgotten.join("\n")
    );
}

/// Ядро и инструменты, при которых служба считает.
struct Lab<'a> {
    host: Host,
    stage: &'a Stage,
}

/// Посчитанное для одного документа.
struct Worked<Errand> {
    /// `None` — служба отказалась ещё от просьбы.
    errand: Option<Errand>,
    inputs: InputVersions,
    made: Result<Made, Refusal>,
}

impl<'a> Lab<'a> {
    fn of(stage: &'a Stage) -> Self {
        let limits = ClientSettings::default();
        let desk = ExportDesk::new(Box::new(FakeRunner::default()), 1);
        let engine = EnginePorts::new(stage.tools.clone(), desk, &limits);
        let host = crate::session::start(
            Opened::new(stage.film.clone()),
            &limits,
            Default::default(),
            Arc::new(ProjectActions::new(
                Default::default(),
                Arc::<Errands>::default(),
            )),
            &engine,
            ProgramPorts::default(),
        );
        let host = host.unwrap();
        Self { host, stage }
    }

    fn work<Own: Craft>(
        &self,
        service: &Own,
        document: &Project,
        knowledge: &Knowledge,
    ) -> Worked<Own::Errand> {
        let parting = self.host.parting_with_all();
        let MayLose::Version(work) = parting.may_lose else {
            panic!("согласились на всё, что есть");
        };
        let asked = Asked {
            client: protocol::ClientId(1),
            operation: OperationId::new("trial").unwrap(),
            project: parting.project,
            work,
            variant: VariantId::MAIN,
            frozen: vec![Frozen {
                document: document.clone(),
                knowledge: knowledge.clone(),
                variant: VariantId::MAIN,
                revision: self.host.revision(),
                project: parting.project,
            }],
            files: Vec::new(),
        };
        let input = serde_json::from_value(self.stage.input.clone()).unwrap();
        let asking = Asking::new(&asked, self.stage.tools.models.known().catalogue());
        let errand = match service.order(input, &asking) {
            Ok(ordered) => ordered.errand,
            Err(refusal) => {
                return Worked {
                    errand: None,
                    inputs: InputVersions::new(),
                    made: Err(refusal),
                };
            }
        };
        let id = service.described().id;
        let order = JobOrder::new(id, Priority::Interactive);
        self.host.order_job(order).unwrap();
        let run = self.host.start_next_job(&[id]).unwrap();
        let helpers = Helpers::default();
        let desk = Desk {
            tools: &self.stage.tools,
            helpers: &helpers,
            patience: Duration::from_secs(1),
        };
        let nothing = |_: &Project, _: &Knowledge| InputVersions::new();
        let made = service.make(
            &errand,
            &Underway::new((&self.host, &run), &desk, None, &nothing),
        );
        let _ = self
            .host
            .finish_job(run, kernel::Outcome::Stopped, &InputVersions::new());
        Worked {
            inputs: Inputs::versions(service.inputs(&errand, document, knowledge)),
            errand: Some(errand),
            made,
        }
    }
}

impl<Errand: Send + Sync + 'static> Worked<Errand> {
    /// Входы этой работы в другом документе.
    fn inputs_of<Own: Craft<Errand = Errand>>(
        &self,
        service: &Own,
        document: &Project,
        knowledge: &Knowledge,
    ) -> InputVersions {
        let errand = self.errand.as_ref().unwrap();
        Inputs::versions(service.inputs(errand, document, knowledge))
    }

    /// Что вышло бы, прими этот документ посчитанное.
    fn lay_on(&self, document: &Project, knowledge: &Knowledge) -> Laid {
        let why = |refusal: &Refusal| refusal.reason.as_deref().map(str::to_owned);
        let made = self.made.as_ref().map_err(why)?;
        let edit = match &made.end {
            End::Told(told) => return Ok((document.clone(), told.clone())),
            End::Learned(answers) => return Ok((document.clone(), answers.told.clone())),
            End::Edit(edit) => edit,
        };
        let mut batch = Batch::over(document, edit.place, Basis::AsShown(knowledge)).unwrap();
        batch.keep_commands();
        (edit.commands)(&mut batch).map_err(|refused| match refused {
            NotMade::ByService(refusal) => why(&refusal),
            NotMade::ByDocument(error) => Some(format!("{error:?}")),
        })?;
        let commands = batch.commands().to_vec();
        let after = Rehearsal::of(document, edit.place, commands, knowledge).into_document();
        let told = (edit.told)(&after);
        Ok((after, told))
    }
}
