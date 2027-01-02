//! Назвала ли служба входом всё, что прочитала.
//!
//! Забытый вход не виден ничем: работа кончается хорошо и кладёт на монтаж посчитанное по прежнему. Поэтому его ищут. У документа меняют по одному
//! полю и сравнивают два итога на новом документе: посчитанный раньше и посчитанный заново. Итоги разные, а входы те же — служба прочитала то, чего не
//! назвала. Списка полей здесь нет: их называет сам формат файла.
//!
//! Есть и решения человека, вокруг которых найденное ложится, не отменяя работы: [`Craft::keeps`]. С ними строже: в итоге они обязаны остаться нетронутыми.
//!
//! Вправе она сказать и что не зависит ни от чего: [`Inputs::none`]. Тогда итоги обязаны сойтись на всех переменах до единой.
//!
//! Служба даёт только монтаж и просьбу ([`Trial`]), а зовут проверку у каждой из `services::all` сами. Работы из просьбы составляет сам образец, той же дорогой, что и в настоящем ряду:
//! вышло их несколько — проверяют каждую.
//!
//! У той, что пишет файлы, сверяют и слова, по которым готовое узнают после падения ([`recipe`](super::recipe)): два разных файла под одними словами — и повтор заказа взял бы чужой.
//! Документ для этого читают заново, как после перезапуска: версии файлов библиотеки в нём начинаются сначала.
//!
//! У той, что правит монтаж, сверяют, сказала ли она, чем рука решает то же самое, что и её итог. А что бывает, когда мир меняется посреди работы, проверяют на живом ряду: [`midst`] и
//! `tests/meddling`.
//!
//! У той, что берётся за дело сама, сверяют и ключи: вход у дела прежний, а ключ стал другим — после каждой правки его заказывали бы заново, и неудачное тоже.
pub mod halted;
pub mod midst;
pub mod rest;

use super::target::Kept;
use super::{
    craft::{About, Asking, Craft, End, Goods, Inputs, Made, RequestNumber, inputs_of},
    drafts::Ready,
    fake::{self, NoCard},
    helpers::Helpers,
    proof_kinds::ANSWERS,
    service::{Parcel, compose},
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
    project_file::{Changed, Variation, Variations, changed, variations},
};
use kernel::{
    Acted, Asked, Errand, Everywhere, Frozen, Host, JobOrder, NotMade, Opened, ProjectTurn,
};
use midst::Midst;
use protocol::{InputVersions, OperationId, Refusal, Revision, Value, VariantId};
use serde_json::Map;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

/// На чём проверять службу.
pub enum Trial {
    On(Box<Stage>),
    /// До проекта ей дела нет ([`About::Beside`], [`About::BesideOpen`]), и входов у неё не бывает. Монтаж здесь — тот, что открыт рядом: его она трогать не вправе.
    Beside(Box<Stage>),
    /// Подстава из проверок самого образца. Настоящей службе так ответить нельзя: проверка упадёт.
    StandIn,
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
    /// Каких видов входа в монтаже нет.
    pub lacks: BTreeSet<String>,
    /// Что служба говорит о себе для проверки, где мир меняется посреди работы.
    pub midst: Midst,
}

impl Stage {
    /// `lacks` — каких видов входа в этом монтаже нет: [`proof_kinds`](super::proof_kinds). Не названо то, чего нет, или названо то, что есть, — проверка красная. Сменить
    /// можно только то, что есть, и о забытом входе такого вида она промолчала бы.
    pub fn of<'a>(
        film: Project,
        input: Value,
        lacks: impl IntoIterator<Item = &'a [&'a str]>,
    ) -> Trial {
        let lacks = lacks.into_iter().flatten();
        let desk = ExportDesk::alone(Box::new(FakeRunner::default()), 1);
        Trial::On(Box::new(Self {
            film,
            input,
            tools: fake::tools(Arc::new(NoCard::default()), &desk),
            settings: fake::settings().now(),
            answers: Vec::new(),
            lacks: lacks.map(|kind| (*kind).to_owned()).collect(),
            midst: Midst::default(),
        }))
    }

    /// То же для службы, которой до проекта дела нет: рядом открыт обычный монтаж с голосом.
    pub fn beside(input: Value, change: impl FnOnce(&mut Self)) -> Trial {
        let Trial::On(mut stage) = Self::of(fake::spoken_film().0, input, []) else {
            unreachable!("монтаж только что назван");
        };
        change(&mut stage);
        Trial::Beside(stage)
    }
}

/// Итог, каким его увидят.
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
        Trial::Beside(_) => {
            assert_ne!(own.about, About::Project, "{}: служба о проекте", own.id);
            return;
        }
        Trial::StandIn => panic!("{}: настоящая служба назвалась подставой", own.id),
    };
    assert_eq!(own.about, About::Project, "{}", own.id);
    let lab = Lab::of(&stage);
    let known = Knowledge::default();
    prove_keys(service, &stage);
    let variations = variations(&stage.film).unwrap();
    prove_the_stage(service.described().id, &stage, &variations.absent);
    let (original, others) = (&variations.original, &variations.others);
    assert!(others.len() > 10, "{}: менять в монтаже нечего", own.id);
    let read = |variation: &Variation| variation.document().unwrap();
    let first = lab.works(service, &read(original), &known);
    let first =
        first.unwrap_or_else(|refusal| panic!("{}: просьба не годится: {refusal:?}", own.id));
    assert!(
        !first.is_empty(),
        "{}: из просьбы не вышло ни одной работы",
        own.id
    );
    for worked in &first {
        let is_useful = worked.lay_on(&read(original), &known);
        assert!(
            is_useful.is_ok(),
            "{}: и сам монтаж службе не подошёл: {is_useful:?}",
            own.id
        );
    }
    let mut forgotten = Vec::new();
    // Сколько перемен заметила каждая из работ.
    let mut seen = vec![0; first.len()];
    let others = others.iter().map(|other| (other, &known));
    let answers = stage.answers.iter().map(|answers| (original, answers));
    for (variation, known) in others.chain(answers) {
        // Считать заново дорого, и делают это, только если хоть одна из работ перемены не заметила.
        let mut again = None;
        for (part, worked) in first.iter().enumerate() {
            if worked.inputs_of(service, &read(variation), known) != worked.inputs {
                seen[part] += 1;
                continue;
            }
            let late = worked.lay_on(&read(variation), known);
            // Это решение человека, и посчитанное ложится вокруг него. Сверять с посчитанным заново нечего: та просьба пришла уже после. Зато само решение обязано уцелеть.
            let decided = worked.keeps(service, &read(variation), known);
            if decided != worked.keeps(service, &read(original), &Knowledge::default()) {
                let (id, field) = (own.id, &variation.field);
                match &late {
                    Ok(laid) => {
                        let left = worked.keeps(service, &laid.document, known);
                        assert_eq!(left, decided, "{id}: переписала решение человека: {field}");
                        let films = [read(original), read(variation)];
                        let undone = worked.undone(service, &films, &laid.document);
                        assert!(
                            undone.is_empty(),
                            "{id}: решение человека ({field}) уцелело, а остальное молча не сделано: {undone:?}"
                        );
                    }
                    // Не сделано ничего, и об этом сказано.
                    Err(why) => assert!(why.is_some(), "{id}: отказ без причины: {field}"),
                }
                continue;
            }
            let again = again.get_or_insert_with(|| lab.works(service, &read(variation), known));
            let fresh = match again {
                Ok(again) => again[part].lay_on(&read(variation), known),
                Err(refusal) => Err(why(refusal)),
            };
            if late != fresh {
                let field = Some(&variation.field).filter(|field| !field.is_empty());
                let field = field.map_or("ответы других служб", String::as_str);
                forgotten.push(match first.len() {
                    1 => field.to_owned(),
                    _ => format!("работа {part}: {field}"),
                });
            }
        }
    }
    for (worked, seen) in first.iter().zip(seen) {
        if worked.is_free {
            // Сказано вслух: результат ни от чего здесь не зависит. Что посчитанное раньше ложится как посчитанное заново, проверено на каждой перемене выше.
            assert_eq!(seen, 0, "{}: сказано, что входов нет, а они есть", own.id);
        } else {
            assert!(seen > 0, "{}: входы не заметили ни одной перемены", own.id);
        }
    }
    assert!(
        forgotten.is_empty(),
        "{} читает это, а входом не называет:\n{}",
        own.id,
        forgotten.join("\n")
    );
    prove_words(service, &lab, &variations);
}

/// Падает, если о монтаже сказано не то, что в нём есть.
fn prove_the_stage(service: &str, stage: &Stage, absent: &BTreeSet<String>) {
    let mut absent = absent.clone();
    if stage.answers.is_empty() {
        absent.insert(ANSWERS.to_owned());
    }
    let listed = |kinds: BTreeSet<&String>| {
        let kinds = kinds.into_iter().map(String::as_str);
        kinds.collect::<Vec<_>>().join("\n")
    };
    let silent = listed(absent.difference(&stage.lacks).collect());
    assert!(
        silent.is_empty(),
        "{service}: этого в монтаже нет, и забытое не найти. Положи в монтаж или назови в `lacks`:\n{silent}"
    );
    let extra = listed(stage.lacks.difference(&absent).collect());
    assert!(
        extra.is_empty(),
        "{service}: сказано, что этого в монтаже нет, а оно есть:\n{extra}"
    );
}

/// Падает, если у двух разных файлов одни и те же слова.
fn prove_words<Own: Craft>(
    service: &Own,
    lab: &Lab<'_>,
    Variations {
        original, others, ..
    }: &Variations,
) {
    let written = |variation: &Variation| {
        let document = variation.reopened().unwrap();
        let worked = lab.works(service, &document, &Knowledge::default());
        let worked = worked.unwrap_or_default().into_iter();
        worked.flat_map(|own| own.written()).collect::<Vec<_>>()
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

/// Падает, если ключ дела и его входы расходятся. Ключ стал другим, а входы прежние — сделанное заказали бы заново после каждой правки, и неудачное тоже. Входы другие, а ключ прежний — хуже: сделанным считалось бы
/// посчитанное по прежнему, и нового не заказал бы никто. Дело, которое просто стало никому не нужно, — не новый ключ: видно это по тому, что под новым именем его никто не назвал.
pub fn prove_keys<Own: Craft>(service: &Own, stage: &Stage) {
    let known = Knowledge::default();
    let Variations {
        original, others, ..
    } = variations(&stage.film).unwrap();
    let open = |document: Project, revision| Everywhere {
        project: ProjectTurn::FIRST,
        shown: VariantId::MAIN,
        documents: vec![Frozen {
            document,
            knowledge: known.clone(),
            variant: VariantId::MAIN,
            revision: Revision(revision),
            project: ProjectTurn::FIRST,
            untied: Arc::default(),
        }],
        awaited: Vec::new(),
    };
    let first = open(original.document().unwrap(), 1);
    let memory = stage.tools.memory();
    let now = Situation {
        open: &first,
        settings: &stage.settings,
        memory: &memory,
    };
    let inputs = |errand: &Own::Errand, document: &Project| {
        Inputs::versions(inputs_of(service, errand, (document, &known)))
    };
    let wanted = service.wanted(&now).into_iter();
    let wanted = wanted.map(|own| {
        let errand = (own.order)().errand;
        let inputs = inputs(&errand, &first.documents[0].document);
        (own.key, errand, inputs)
    });
    let wanted: Vec<_> = wanted.collect();
    let former: HashSet<&String> = wanted.iter().map(|(key, ..)| key).collect();
    let (mut fickle, mut deaf) = (Vec::new(), Vec::new());
    let mut is_excused = false;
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
        for (key, _, before) in &wanted {
            let same = named.iter().filter(|(now, _)| now == key);
            let unnoticed = same.flat_map(|(_, after)| differing(before, after));
            for input in unnoticed {
                match stage.midst.beyond_key {
                    Some((name, _)) if name == input => is_excused = true,
                    _ => deaf.push(format!("{input}: {}", variation.field)),
                }
            }
        }
    }
    assert!(
        fickle.is_empty(),
        "{}: ключ меняется от того, что входом не названо:\n{}",
        service.described().id,
        fickle.join("\n")
    );
    assert!(
        deaf.is_empty(),
        "{}: вход другой, а ключ прежний, и заново за дело не возьмутся:\n{}",
        service.described().id,
        deaf.join("\n")
    );
    if let Some((input, why)) = stage.midst.beyond_key {
        let id = service.described().id;
        assert!(
            is_excused,
            "{id}: о входе «{input}» ключ будто бы молчит ({why}), а это не так"
        );
    }
}

/// Имена входов, версии которых не совпали. Вход, которого с одной из сторон нет, — тоже другой.
fn differing<'a>(one: &'a InputVersions, other: &'a InputVersions) -> BTreeSet<&'a str> {
    let all = one.keys().chain(other.keys());
    let other = all.filter(|name| one.get(*name) != other.get(*name));
    other.map(String::as_str).collect()
}

/// Ядро и инструменты, при которых служба считает.
struct Lab<'a> {
    host: Host,
    stage: &'a Stage,
}

/// Посчитанное одной работой для одного документа.
struct Worked<Own: Craft> {
    parcel: Arc<Parcel<Own::Errand>>,
    inputs: InputVersions,
    /// Служба сказала вслух, что входов у этой работы нет.
    is_free: bool,
    /// Открывала ли она файл, который назвал заказчик.
    reads_files: bool,
    made: Result<Made, Refusal>,
}

/// Отказ сравнивают по причине.
fn why(refusal: &Refusal) -> Option<String> {
    refusal.reason.as_deref().map(str::to_owned)
}

impl<'a> Lab<'a> {
    fn of(stage: &'a Stage) -> Self {
        let limits = ClientSettings::default();
        let desk = ExportDesk::alone(Box::new(FakeRunner::default()), 1);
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

    /// Делает всё, что вышло бы из просьбы об этом документе. Ошибка — служба отказалась ещё от неё.
    fn works<Own: Craft>(
        &self,
        service: &Own,
        document: &Project,
        knowledge: &Knowledge,
    ) -> Result<Vec<Worked<Own>>, Refusal> {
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
                untied: Arc::default(),
            }],
            remembered: None,
            files: Vec::new(),
            rights: Vec::new(),
            warrant: None,
            jobs_at_most: usize::MAX,
        };
        let models = self.stage.tools.models.known().catalogue();
        let asking = Asking {
            asked: &asked,
            models,
            settings: &self.stage.settings,
            memory: &self.stage.tools.memory(),
            number: RequestNumber::next(),
            kept: &Kept::default(),
        };
        let orders = match compose(service, &self.stage.input, &asking)? {
            Acted::Ordered(order) => vec![*order],
            Acted::OrderedAll(series) => series.jobs.into_iter().map(|own| own.order).collect(),
            Acted::Done(_) => unreachable!("из просьбы к службе выходят работы"),
        };
        let orders = orders.into_iter();
        Ok(orders
            .map(|order| self.work(service, order, (document, knowledge)))
            .collect())
    }

    /// Делает одну. Берёт её то же ядро, что и настоящую.
    fn work<Own: Craft>(
        &self,
        service: &Own,
        order: JobOrder,
        (document, knowledge): (&Project, &Knowledge),
    ) -> Worked<Own> {
        let id = service.described().id;
        if let Err(refusal) = self.host.order_job(order) {
            panic!("{id}: такой работы ядро не берёт: {refusal:?}");
        }
        let mut run = self.host.start_next_job(&[id]).unwrap();
        let parcel = run.take_errand();
        let parcel = parcel.and_then(Errand::open::<Parcel<Own::Errand>>);
        let parcel = parcel.unwrap();
        let helpers = Helpers::default();
        let desk = Desk {
            tools: &self.stage.tools,
            helpers: &helpers,
            patience: Duration::from_secs(1),
        };
        // Служба, которая ставит файл сама, сверяется с ядром посреди дела: вход у неё прежний.
        let now = |document: &Project, knowledge: &Knowledge| {
            Inputs::versions(inputs_of(service, &parcel.errand, (document, knowledge)))
        };
        let inputs = inputs_of(service, &parcel.errand, (document, knowledge));
        let is_free = inputs.are_none();
        let order = parcel.order_of(&run);
        let underway = Underway::new((&self.host, &run), &desk, (None, order), &now, &|| Ok(()));
        let made = service.make(&parcel.errand, &underway);
        assert!(
            !underway.has_entered_late(),
            "{id}: файл открыли уже после первого черновика, и по словам о готовом его не узнать"
        );
        let reads_files = underway.has_entered();
        drop(underway);
        let _ = self
            .host
            .finish_job(run, kernel::Outcome::Stopped, &InputVersions::new());
        Worked {
            inputs: inputs.versions(),
            is_free,
            reads_files,
            parcel,
            made,
        }
    }
}

impl<Own: Craft> Worked<Own> {
    /// Входы этой работы в другом документе.
    fn inputs_of(&self, service: &Own, document: &Project, knowledge: &Knowledge) -> InputVersions {
        Inputs::versions(inputs_of(
            service,
            &self.parcel.errand,
            (document, knowledge),
        ))
    }

    fn keeps(&self, service: &Own, document: &Project, knowledge: &Knowledge) -> Option<u64> {
        service.keeps(&self.parcel.errand, document, knowledge)
    }

    /// Что работа сделала бы без вмешательства, а рядом с решением человека не сделала. `laid` — что вышло из второго монтажа, где он решил по-своему.
    fn undone(
        &self,
        service: &Own,
        [original, by_hand]: &[Project; 2],
        laid: &Project,
    ) -> Vec<String> {
        let known = Knowledge::default();
        let usual = self.lay_on(original, &known);
        let usual = usual.expect("на своём монтаже работа удаётся");
        let usual = changed(original, &usual.document).unwrap();
        let now = changed(by_hand, laid).unwrap();
        // Часть решения — то, от чего отпечаток решения становится другим. А поле, которое само по себе монтажа не меняет, — тень соседнего: при общем масштабе высоту читают из ширины. Спросят с соседнего.
        let former = self.keeps(service, original, &known);
        let is_decided = |own: &Changed| {
            let alone = own.alone_in(original);
            alone
                .is_ok_and(|film| film == *original || self.keeps(service, &film, &known) != former)
        };
        let undone = rest::undone(&usual, &now, is_decided).into_iter();
        undone.map(str::to_owned).collect()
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
