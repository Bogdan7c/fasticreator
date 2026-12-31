//! Назвала ли служба входом всё, что прочитала.
//!
//! Забытый вход не виден ничем: работа кончается хорошо и кладёт на монтаж посчитанное по прежнему. Поэтому его ищут. У документа меняют по одному
//! полю и сравнивают два итога на новом документе: посчитанный раньше и посчитанный заново. Итоги разные, а входы те же — служба прочитала то, чего не
//! назвала. Списка полей здесь нет: их называет сам формат файла.
//!
//! Служба даёт только монтаж и просьбу ([`Trial`]), а зовут проверку у каждой из `services::all` сами.
//!
//! У той, что пишет файлы, сверяют и слова, по которым готовое узнают после падения ([`recipe`](super::recipe)): два разных файла под одними словами — и повтор заказа взял бы чужой.
//! Документ для этого читают заново, как после перезапуска: версии файлов библиотеки в нём начинаются сначала.
//!
//! У той, что берётся за дело сама, сверяют и ключи: вход у дела прежний, а ключ стал другим — после каждой правки его заказывали бы заново, и неудачное тоже.
use super::{
    craft::{About, Asking, Craft, End, Goods, Inputs, Made},
    drafts::Ready,
    fake::{self, NoCard},
    helpers::Helpers,
    recipe::Order,
    standing::Situation,
    tools::{Chosen, Tools},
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
use kernel::{Asked, Everywhere, Frozen, Host, JobOrder, NotMade, Opened, ProjectTurn};
use protocol::{InputVersions, OperationId, Priority, Refusal, Revision, Value, VariantId};
use serde_json::Map;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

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
    /// Настройки, при которых просят.
    pub settings: Chosen,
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
            settings: fake::settings().now(),
            answers: Vec::new(),
        }))
    }
}

/// Итог, каким его увидят. Отказ сравнивают по причине.
type Laid = Result<Outcome, Option<String>>;

#[derive(Debug, PartialEq)]
struct Outcome {
    /// Документ после правки.
    document: Project,
    /// Рассказ о ней.
    told: Map<String, Value>,
    /// Что документ узнал о своих файлах, по строке на ответ.
    answers: Vec<String>,
    /// Готовые файлы: куда встанут и что внутри. `None` — о себе файл такого не говорит.
    files: Vec<(Option<PathBuf>, Option<Vec<u8>>)>,
}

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
    prove_keys(service, &stage);
    let variations = variations(&stage.film).unwrap();
    let (original, others) = &variations;
    assert!(others.len() > 10, "{}: менять в монтаже нечего", own.id);
    let read = |variation: &Variation| variation.document().unwrap();
    let first = lab.work(service, &read(original), &known);
    let is_useful = first.lay_on(&read(original), &known);
    assert!(
        is_useful.is_ok(),
        "{}: и сам монтаж службе не подошёл: {is_useful:?}",
        own.id
    );
    let mut forgotten = Vec::new();
    let mut seen = 0;
    let others = others.iter().map(|other| (other, &known));
    let answers = stage.answers.iter().map(|answers| (original, answers));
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
    prove_words(service, &lab, &variations);
}

/// Падает, если у двух разных файлов одни и те же слова.
fn prove_words<Own: Craft>(
    service: &Own,
    lab: &Lab<'_>,
    (original, others): &(Variation, Vec<Variation>),
) {
    let written = |variation: &Variation| {
        let document = variation.reopened().unwrap();
        let worked = lab.work(service, &document, &Knowledge::default());
        worked.written()
    };
    let mut known: HashMap<String, Vec<u8>> = HashMap::new();
    let first = written(original);
    if first.is_empty() {
        return;
    }
    let others = others
        .iter()
        .map(|other| (other.field.as_str(), written(other)));
    for (field, files) in [("сам монтаж", first)].into_iter().chain(others) {
        for (words, content) in files {
            let before = known.entry(words).or_insert_with(|| content.clone());
            assert!(
                *before == content,
                "{}: два разных файла под одними словами: {field}",
                service.described().id
            );
        }
    }
}

/// Падает, если ключ дела стал другим, а входы у него прежние. Дело, которое просто стало никому не нужно, — не новый ключ: видно это по тому, что под новым именем его
/// никто не назвал.
pub fn prove_keys<Own: Craft>(service: &Own, stage: &Stage) {
    let known = Knowledge::default();
    let (original, others) = variations(&stage.film).unwrap();
    let open = |document: Project, revision| Everywhere {
        project: ProjectTurn::FIRST,
        shown: VariantId::MAIN,
        documents: vec![Frozen {
            document,
            knowledge: known.clone(),
            variant: VariantId::MAIN,
            revision: Revision(revision),
            project: ProjectTurn::FIRST,
        }],
        awaited: Vec::new(),
    };
    let first = open(original.document().unwrap(), 1);
    let now = Situation {
        open: &first,
        settings: &stage.settings,
        tools: &stage.tools,
    };
    let inputs = |errand: &Own::Errand, document: &Project| {
        Inputs::versions(service.inputs(errand, document, &known))
    };
    let wanted = service.wanted(&now).into_iter();
    let wanted = wanted.map(|own| {
        let errand = (own.order)().errand;
        let inputs = inputs(&errand, &first.documents[0].document);
        (own.key, errand, inputs)
    });
    let wanted: Vec<_> = wanted.collect();
    let former: HashSet<&String> = wanted.iter().map(|(key, ..)| key).collect();
    let mut fickle = Vec::new();
    for variation in &others {
        let varied = open(variation.document().unwrap(), 2);
        let now = Situation {
            open: &varied,
            ..now
        };
        let document = &varied.documents[0].document;
        let named = service.wanted(&now).into_iter();
        let named = named.map(|own| {
            let errand = (own.order)().errand;
            (own.key, inputs(&errand, document))
        });
        let named: Vec<(String, InputVersions)> = named.collect();
        let is_renamed = |(key, errand, before): &(String, Own::Errand, InputVersions)| {
            let is_named = named.iter().any(|(now, _)| now == key);
            let is_same = inputs(errand, document) == *before;
            let mut newcomers = named.iter().filter(|(now, _)| !former.contains(now));
            !is_named && is_same && newcomers.any(|(_, after)| after == before)
        };
        if wanted.iter().any(is_renamed) {
            fickle.push(variation.field.as_str());
        }
    }
    assert!(
        fickle.is_empty(),
        "{}: ключ меняется от того, что входом не названо:\n{}",
        service.described().id,
        fickle.join("\n")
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
        let engine = EnginePorts::new(stage.tools.clone(), fake::settings(), desk, &limits);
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
        let project = self.host.parting_with_all().project;
        let asked = Asked {
            client: protocol::ClientId(1),
            operation: OperationId::new("trial").unwrap(),
            project,
            variant: VariantId::MAIN,
            frozen: vec![Frozen {
                document: document.clone(),
                knowledge: knowledge.clone(),
                variant: VariantId::MAIN,
                revision: self.host.revision(),
                project,
            }],
            remembered: None,
            files: Vec::new(),
        };
        let input = serde_json::from_value(self.stage.input.clone()).unwrap();
        let models = self.stage.tools.models.known().catalogue();
        let asking = Asking::new(&asked, models, &self.stage.settings);
        let settings = &self.stage.settings;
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
        let (inputs, files) = service.inputs(&errand, document, knowledge).into_parts();
        let asked = self.stage.input.to_string();
        let order = Order {
            service: id,
            asked: &asked,
            settings,
            inputs: &inputs,
            files: &files,
        };
        let underway = Underway::new((&self.host, &run), &desk, (None, order), &nothing);
        let made = service.make(&errand, &underway);
        drop(underway);
        let _ = self
            .host
            .finish_job(run, kernel::Outcome::Stopped, &InputVersions::new());
        Worked {
            inputs,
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

    /// Написанные файлы: слова о каждом и что внутри.
    fn written(&self) -> Vec<(String, Vec<u8>)> {
        let Some(Goods::Usual { files, .. }) = self.made.as_ref().ok().map(Made::goods) else {
            return Vec::new();
        };
        let files = files.iter();
        let files = files.filter_map(|file| Some((file.made_for()?.to_owned(), file.content()?)));
        files.collect()
    }

    /// Что вышло бы, прими этот документ посчитанное.
    fn lay_on(&self, document: &Project, knowledge: &Knowledge) -> Laid {
        let why = |refusal: &Refusal| refusal.reason.as_deref().map(str::to_owned);
        let made = self.made.as_ref().map_err(why)?;
        let look = |file: &Ready| (file.place().map(PathBuf::from), file.content());
        let mut laid = Outcome {
            document: document.clone(),
            told: Map::new(),
            answers: Vec::new(),
            files: Vec::new(),
        };
        let (files, end) = match made.goods() {
            Goods::Usual { files, end } => (files, end),
            Goods::Replacing { told, file } => {
                laid.told = told.clone();
                laid.files.push(file.seen());
                return Ok(laid);
            }
        };
        laid.files.extend(files.iter().map(look));
        let edit = match end {
            End::Told(told) => {
                laid.told = told.clone();
                return Ok(laid);
            }
            End::Learned(answers) => {
                laid.told = answers.told.clone();
                let known = knowledge.joined_by(&answers.seen, &answers.known);
                laid.answers = known.told_in_words();
                return Ok(laid);
            }
            End::Edit(edit) => edit,
        };
        let mut batch = Batch::over(document, edit.place, Basis::AsShown(knowledge)).unwrap();
        batch.keep_commands();
        (edit.commands)(&mut batch).map_err(|refused| match refused {
            NotMade::ByService(refusal) => why(&refusal),
            NotMade::ByDocument(error) => Some(format!("{error:?}")),
        })?;
        let commands = batch.commands().to_vec();
        laid.document = Rehearsal::of(document, edit.place, commands, knowledge).into_document();
        laid.told = (edit.told)(&laid.document);
        Ok(laid)
    }
}
