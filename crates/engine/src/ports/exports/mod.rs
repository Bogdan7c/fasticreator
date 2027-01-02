//! Видео в файл работой ядра: действия `export.video` и `export.retry`, чтение `export.list`.
//!
//! Заказывают им и окно, и программы, а пишет один помощник: видеоблок у видеокарты один. Поэтому очереди здесь две. В ядре заказы ждут
//! друг друга, и по работе ядра заказчик видит ход, отменяет и узнаёт итог. В общем списке ([`ExportDesk`]) заказанное видно с первого мига вместе
//! со снимком монтажа: по нему видео повторяют, когда документ давно ушёл вперёд. Одну в другую переносит [`ExportWorker`].
//!
//! Версия документа закреплена в тот миг, когда попросили: правки, вышедшие позже, в файл не попадут.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `input` | Вход просьбы и задание помощнику из него |
//! | `consent` | Согласие заменить именно тот файл, который лежал на месте видео |
//! | `carrier` | Поток между двумя очередями и присмотр за молчащим помощником |
//! | `listed` | Чьи строки в общем списке и чтение о них |
//! | `refusals` | Беды экспорта постоянными именами |
mod carrier;
mod consent;
mod input;
mod listed;
mod refusals;
mod survey;

pub use carrier::{ExportWorker, OwnerReads};
pub use consent::FileView;
pub use input::{ExportInput, RetryInput};
pub use listed::LIST;
pub use refusals::why_not_started;

use super::{input as inputs, workshop::Workshop};
use crate::{
    export::{
        Enlisted, ExportDesk, ExportJobId, ExportRequest, ExportSnapshot, ExportValidationError,
        NotEnlisted, lost_media, stands_on,
    },
    model::{
        ids::MediaId,
        project::{Project, SequenceId},
        time::TimeRange,
    },
    plan::PlaybackPlan,
    project_file::unresolved_sources,
};
use input::{IfClientLeaves, folder_of, in_video, same_file, with_taken};
use kernel::{
    Acted, Actions, Asked, Errand, Frozen, Host, JobOrder, JobSeries, Reading, ReadingAsked,
    Readings, ResultIs, Taken, WeakHost, WhenClientLeaves, reasons,
};
use listed::{LINE, Origin, Origins};
use media_engine::export::FileId;
use operations::{
    Access,
    wire::{Around, ids::Numbered as _},
};
use protocol::{
    ActsOn, Capability, CapabilityKind, ClientId, HistoryEffect, JobId, JobInput, Priority,
    Refusal, RefusalCode, Revision, Right, Value, VariantId,
};
use refusals::{not_here, not_startable};
use serde_json::json;
use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, OnceLock},
    time::Duration,
};
pub(super) use survey::Follow;

pub const EXPORT: &str = "export.video";
pub const RETRY: &str = "export.retry";

/// Всё, что нужно, чтобы записать видео: работа ядра несёт это к исполнителю. Снимок монтажа ждёт в общем списке.
struct VideoErrand {
    enlisted: Enlisted,
    revision: Revision,
    /// Читать незачем: пока поручение живо, видео считается заказанным.
    _underway: Underway,
    /// Взяло ли заказ ядро.
    taken: Taken,
}

impl Drop for VideoErrand {
    /// Не взяли — от заказа не остаётся ничего. Взяли и отменили, пока он ждал, — видео остаётся в списке, откуда бы его ни отменили: из окна, программой или вместе с ней.
    fn drop(&mut self) {
        if self.taken.is_so() {
            self.enlisted.stays_cancelled();
        }
    }
}

/// Знак того, что заказанное видео ещё не кончилось: ждёт в ядре, ждёт в очереди или пишется. Живёт, пока жива хоть одна
/// копия, поэтому забыть его снять нельзя.
#[derive(Clone, Default)]
struct Underway(Arc<()>);

/// Порт, которого ядро просит о видео.
pub struct ExportActions {
    /// Порт живёт внутри сессии, поэтому держать её сам не может.
    host: OnceLock<WeakHost>,
    workshop: Arc<dyn Workshop>,
    desk: ExportDesk,
    origins: Origins,
    /// Образец: лишние копии — у заказанных видео.
    underway: Underway,
}

/// Видео, которому осталось узнать, чем и как его считать.
struct Draft {
    /// Файл словами заказчика.
    path: String,
    request: ExportRequest,
    project: Project,
}

/// Исходники всех открытых веток, как они записаны в проекте. Диска не читает.
fn source_paths(host: &Host) -> Vec<String> {
    let documents = host.everywhere().documents;
    let sources = documents
        .iter()
        .flat_map(|own| own.document.media_sources());
    let paths = sources.filter_map(|source| source.asset_path().map(str::to_owned));
    paths.collect()
}

/// Стоит ли на этом файле проект, который открыт сейчас, в любой из его веток. Такой не заменяют никогда. Ходит на диск.
fn is_in_use(host: &Host, output: &Path) -> bool {
    let Ok(existing) = output.canonicalize() else {
        // Файла ещё нет, и стоять на нём нечему.
        return false;
    };
    let documents = host.everywhere().documents;
    documents
        .iter()
        .any(|own| stands_on(&own.document, &existing))
}

impl ExportActions {
    pub fn new(workshop: Arc<dyn Workshop>, desk: ExportDesk) -> Self {
        Self {
            host: OnceLock::new(),
            workshop,
            desk,
            origins: Origins::default(),
            underway: Underway::default(),
        }
    }

    /// Есть ли заказанное видео, которое ещё не дописано и не отменено.
    pub fn has_orders(&self) -> bool {
        Arc::strong_count(&self.underway.0) > 1
    }

    /// Сессия появляется позже своих портов.
    pub fn serve(&self, host: &Host) {
        // Второй сессии у порта не бывает.
        let _ = self.host.set(host.weak());
    }

    /// Начинает писать заказанное. `patience` — сколько помощнику можно молчать.
    pub fn carry(
        &self,
        host: &Host,
        owner: OwnerReads,
        patience: Duration,
    ) -> std::io::Result<ExportWorker> {
        let follow: Follow = Arc::new(FileId::followed);
        self.carry_over(follow, host, owner, patience)
    }

    /// То же над подставным диском: проверки заводят исходник, который молчит.
    pub(super) fn carry_over(
        &self,
        follow: Follow,
        host: &Host,
        owner: OwnerReads,
        patience: Duration,
    ) -> std::io::Result<ExportWorker> {
        let hands = (self.desk.clone(), self.origins.clone());
        ExportWorker::start(host, hands, owner, patience, follow)
    }

    /// Работа ядра, которая стоит за этой строкой списка, пока та ждёт или пишется.
    pub fn job_of(&self, export: ExportJobId) -> Option<JobId> {
        listed::job_of(&self.host().ok()?, export)
    }

    fn host(&self) -> Result<Host, Refusal> {
        let host = self.host.get().and_then(WeakHost::upgrade);
        host.ok_or_else(|| Refusal::new(RefusalCode::Unavailable))
    }

    /// Составляет заказ: все видео или ни одного. Отказ приходит раньше первой работы.
    fn order(&self, asked: &Asked, input: &ExportInput) -> Result<Acted, Refusal> {
        let host = self.host()?;
        // Монтаж снят в миг просьбы, и ветка в нём та, в которой проверены права. Пока заказ составляют, его могли и поправить: выводят то, что видели, когда просили.
        let frozen = asked.frozen.first();
        let frozen = frozen.ok_or_else(|| Refusal::new(RefusalCode::NotFound))?;
        let drafts = self.drafts(asked, input, frozen)?;
        // Карту и полки спрашивают после всего, что заказчик может исправить сам: без неё видео не выйдет никак, и об остальном он узнал бы, только когда она появится.
        let how = self.workshop.for_file()?;
        // Заменить файл разрешили этому проекту, а не тому, который могли открыть с тех пор. И папка с физикой на полках — его, только пока он открыт.
        if host.project_turn() != asked.project {
            return Err(Refusal::new(RefusalCode::Conflict).because(reasons::PROJECT_REPLACED));
        }
        let (paths, snapshots): (Vec<_>, Vec<_>) = drafts
            .into_iter()
            .map(|own| {
                let Draft {
                    path,
                    request,
                    project,
                } = own;
                let snapshot = ExportSnapshot::new(request, project, how.prepared, &how.shelves);
                (path, snapshot)
            })
            .unzip();
        let enlisted = self
            .desk
            .enlist(snapshots)
            .map_err(|sharing| same_file(&sharing, &paths))?;
        let input_of_job = JobInput {
            variant: frozen.variant,
            revision: frozen.revision,
        };
        let leaves = match input.if_client_leaves {
            IfClientLeaves::Stop => WhenClientLeaves::Stop,
            IfClientLeaves::Finish => WhenClientLeaves::Finish,
        };
        let origin = Origin {
            client: asked.client,
            input: input_of_job,
            job: None,
        };
        let lines = enlisted.iter().map(|own| (own.id(), origin));
        self.origins.add(&self.desk, lines.collect::<Vec<_>>());
        let mut orders = enlisted.into_iter().map(|own| JobOrder {
            when_client_leaves: leaves,
            ..self.job(own, input_of_job)
        });
        Ok(match (orders.next(), orders.len()) {
            (Some(only), 0) => Acted::Ordered(Box::new(only)),
            (first, _) => {
                Acted::OrderedAll(Box::new(JobSeries::of(first.into_iter().chain(orders))))
            }
        })
    }

    /// Разбирает просьбу и сверяет всё, что видно без видеокарты: отрезок, имена, папки и исходники.
    fn drafts(
        &self,
        asked: &Asked,
        input: &ExportInput,
        frozen: &Frozen,
    ) -> Result<Vec<Draft>, Refusal> {
        // В файл уходит весь проект, а не содержимое составного клипа.
        let root = frozen.document.opened_at(SequenceId::Root);
        let root = root.map_err(|_| Refusal::new(RefusalCode::NotFound))?;
        let names = inputs::no_names();
        let around = Around::new(&root, &names, &frozen.knowledge);
        let offline: HashSet<MediaId> = unresolved_sources(&root).into_iter().collect();
        let (mut drafts, mut taken) = (Vec::new(), Vec::new());
        // Первое видео, места для которого нет: согласия на лежащий там файл не давали.
        let mut homeless = None;
        for (place, video) in input.videos().into_iter().enumerate() {
            let named = |refusal| in_video(place, refusal);
            let output = asked.real(&video.path).map(kernel::RealPath::as_path);
            let forbidden = || Refusal::new(RefusalCode::Forbidden).in_field("path");
            let output = output.ok_or_else(forbidden).map_err(named)?;
            let request = input.request_of(&video, output, &around).map_err(named)?;
            let filled = match &request.row {
                Some(row) => root.with_row(row, &frozen.knowledge).map_err(|_| {
                    let unknown = Refusal::new(RefusalCode::NotFound);
                    named(unknown.in_field("row"))
                })?,
                None => root.clone(),
            };
            let project = match request.frame {
                Some(frame) => filled.in_format(frame, &frozen.knowledge),
                None => Some(filled),
            };
            let project = project
                .ok_or_else(|| named(Refusal::new(RefusalCode::NotFound).in_field("frame")))?;
            // О занятых именах говорят разом: согласие на замену человек даёт им всем.
            if let Some(lies) = FileView::at(&request.output) {
                taken.push((video.path.clone(), lies));
            }
            match request.check(&project) {
                Ok(()) => {}
                Err(ExportValidationError::PlaceTaken) => {
                    homeless.get_or_insert(place);
                    continue;
                }
                Err(error) => return Err(named(not_startable(error))),
            }
            check_sources(&project, request.range, &offline)?;
            drafts.push(Draft {
                path: video.path,
                request,
                project,
            });
        }
        if let Some(first) = homeless {
            let refusal = in_video(first, not_startable(ExportValidationError::PlaceTaken));
            return Err(with_taken(refusal, taken));
        }
        let outputs = drafts.iter().map(|own| own.request.output.as_path());
        let sharing = self.desk.queue().sharing(outputs);
        if !sharing.is_empty() {
            let paths: Vec<_> = drafts.into_iter().map(|own| own.path).collect();
            return Err(same_file(&sharing, &paths));
        }
        Ok(drafts)
    }

    fn job(&self, enlisted: Enlisted, input: JobInput) -> JobOrder {
        JobOrder {
            input: Some(input),
            // Делают её из снимка в этой строке: по номеру работу и находят, пока до неё не дошла очередь.
            versions: [(LINE.to_owned(), enlisted.id().number())].into(),
            // Файл записан, какой бы проект ни был открыт теперь.
            result: ResultIs::OnItsOwn,
            errand: Some({
                let taken = Taken::default();
                let errand = VideoErrand {
                    enlisted,
                    revision: input.revision,
                    _underway: self.underway.clone(),
                    taken: taken.clone(),
                };
                Errand::telling(errand, taken)
            }),
            ..JobOrder::new(EXPORT, Priority::Background)
        }
    }

    /// Что нужно для повтора чужого видео: то же, что и для своего, и чтение содержимого. Нет его — ничего.
    fn of_another(&self, client: ClientId, mut access: Vec<Access>) -> Vec<Access> {
        let content = Access {
            right: Right::ReadContent,
            path: None,
        };
        let host = self.host();
        if !host.is_ok_and(|host| host.lets(client, content.clone())) {
            return Vec::new();
        }
        access.push(content);
        access
    }

    /// Повторяет неудачное или отменённое из того же снимка. Согласием на замену повтор не становится: прежнее живо, пока на месте тот самый файл, а на другой нужно новое.
    fn order_again(&self, asked: &Asked, input: &RetryInput) -> Result<JobOrder, Refusal> {
        let export = input.export();
        let gone = || Refusal::new(RefusalCode::NotFound).in_field("export");
        // Чужое берут, только когда ядро выдало на это дело право читать содержимое: на нём работа и держится.
        let may_take = |own: &Origin| own.client == asked.client || asked.holds(Right::ReadContent);
        let origin = self.origins.of(export).filter(may_take).ok_or_else(gone)?;
        let not_over = || not_here(reasons::EXPORT_NOT_REPEATED).in_field("export");
        let former = self.desk.queue().repeatable(export).ok_or_else(not_over)?;
        let sent = former.request().output.to_string_lossy();
        // Писать пойдут туда же, куда писали: ссылку на этом месте с тех пор могли и поменять, но тогда и путь ведёт не туда.
        let is_same = asked
            .real(&sent)
            .is_some_and(|real| real.as_path() == former.request().output);
        if !is_same {
            return Err(Refusal::new(RefusalCode::Forbidden).in_field("export"));
        }
        let not_started = |error| not_startable(error).in_field("export");
        let folder = folder_of(&former.request().output);
        let folder = folder.map_err(|refusal| refusal.in_field("export"))?;
        let output = &former.request().output;
        let consent = input.agreed.as_ref();
        let consent = consent.map(|agreed| FileView::consent(Some(agreed), output));
        let snapshot = former.again_in(folder, consent);
        // Снимок — прежнего проекта, а открыт уже, может быть, другой: его исходники берегут так же.
        if is_in_use(&self.host()?, output) {
            return Err(not_started(ExportValidationError::WouldReplaceSource));
        }
        // За это время папка могла исчезнуть, а файл — появиться.
        snapshot.check().map_err(|error| match error {
            ExportValidationError::PlaceTaken => {
                let taken = FileView::at(output).map(|lies| (sent.clone().into_owned(), lies));
                with_taken(not_started(error), taken.into_iter().collect())
            }
            error => not_started(error),
        })?;
        let enlisted = self.desk.enlist_again(export, snapshot);
        let enlisted = enlisted.map_err(|why| match why {
            NotEnlisted::SameFile => not_started(ExportValidationError::AlreadyExporting),
            NotEnlisted::Gone => not_over(),
        })?;
        // Заказчик строки остаётся прежним: повтор не делает чужой снимок монтажа своим. Путь и подробности чужого повторившему по-прежнему не показывают, а следующий
        // повтор проверяют так же, как этот. Работу же ядро считает за тем, кто попросил повтор.
        let origin = Origin {
            job: None,
            ..origin
        };
        self.origins.add(&self.desk, [(export, origin)]);
        Ok(self.job(enlisted, origin.input))
    }
}

/// Потерянный файл в готовом видео недопустим. Помощник откажет и сам, но узнать об этом лучше до очереди. Имён в отказе нет, только номера: у кого проект
/// открыт, тот найдёт имена сам.
fn check_sources(
    project: &Project,
    range: TimeRange,
    offline: &HashSet<MediaId>,
) -> Result<(), Refusal> {
    if offline.is_empty() {
        return Ok(());
    }
    // Проект, который не собирается, назовёт сам помощник.
    let Ok(plan) = PlaybackPlan::snapshot(project) else {
        return Ok(());
    };
    let lost = lost_media(&plan, range, offline);
    if lost.is_empty() {
        return Ok(());
    }
    let media: Vec<String> = lost.iter().map(|own| own.name()).collect();
    Err(not_here(reasons::EXPORT_LOST_FILES)
        .with("count", lost.len())
        .with("media", media))
}

impl Actions for ExportActions {
    fn list(&self) -> Vec<Capability> {
        let job = |id: &str, summary: &str, input, acts_on, refusals: &[&str]| Capability {
            id: id.to_owned(),
            kind: CapabilityKind::Job,
            summary: summary.to_owned(),
            input,
            output: json!({
                "type": "object",
                "properties": {
                    "job": { "type": "integer" },
                    "jobs": { "type": "array", "items": { "type": "integer" } },
                },
            }),
            rights: vec![Right::Export, Right::WriteFiles],
            rights_by_input: Vec::new(),
            acts_on,
            history: HistoryEffect::None,
            can_cancel: true,
            refusals: refusals.iter().map(|own| (*own).to_owned()).collect(),
        };
        let mut retry = job(
            RETRY,
            "Повторяет видео, которое не записалось или было отменено, из того же снимка монтажа: правки, вышедшие с тех пор, в файл не \
             попадут. Номер называет export.list.",
            inputs::schema_of::<RetryInput>(),
            ActsOn::Whole,
            &[
                reasons::EXPORT_NOT_REPEATED,
                reasons::FILE_EXISTS,
                reasons::EXPORT_NO_FOLDER,
                reasons::EXPORT_FOLDER_CHANGED,
                reasons::EXPORT_OVER_SOURCE,
                reasons::EXPORT_SAME_FILE,
                reasons::EXPORT_FAILED,
            ],
        );
        // Чужое повторяет тот, кому открыто содержимое проекта: это право называет вход.
        retry.rights_by_input = vec![Right::ReadContent];
        vec![
            job(
                EXPORT,
                "Выводит видео в файл, а с also — несколько одним заказом. Версия проекта закреплена в миг просьбы; ход, отмена и итог — у \
                 работы, номер которой приходит в ответе: job у одного видео, jobs по порядку у нескольких. Пока пишется один файл, \
                 остальные ждут.",
                inputs::schema_of::<ExportInput>(),
                ActsOn::OneVariant,
                &[
                    reasons::PROJECT_REPLACED,
                    reasons::CARD_NOT_OPENED,
                    reasons::FILE_EXISTS,
                    reasons::EXPORT_WRONG_EXTENSION,
                    reasons::EXPORT_CODEC,
                    reasons::EXPORT_LOST_FILES,
                    reasons::EXPORT_OUTSIDE,
                    reasons::EXPORT_ODD_SIZE,
                    reasons::EXPORT_NO_FOLDER,
                    reasons::EXPORT_FOLDER_CHANGED,
                    reasons::EXPORT_OVER_SOURCE,
                    reasons::EXPORT_SAME_FILE,
                    reasons::EXPORT_FAILED,
                ],
            ),
            retry,
        ]
    }

    fn ready(&self, action: &str) -> Result<(), Refusal> {
        match action {
            // Всё нужное уже лежит в снимке.
            RETRY => Ok(()),
            _ => self.workshop.ready_for_file(),
        }
    }

    fn variant_of(&self, action: &str, input: &Value) -> Option<VariantId> {
        let own = (action == EXPORT).then(|| inputs::read::<ExportInput>(input).ok());
        Some(own??.variant)
    }

    /// Повторяют и видео проекта, который уже закрыли.
    fn is_about_project(&self, action: &str, _: &Value) -> bool {
        action != RETRY
    }

    /// Повтор чужого видео требует ещё и читать содержимое проекта, всё время, пока пишется. Тому, кому оно и так закрыто, о
    /// чужом видео неизвестно ничего: ни права на это содержимое, ни на файл прежнего заказа с него не спрашивают.
    fn access_for(
        &self,
        client: ClientId,
        action: &str,
        input: &Value,
    ) -> Result<Vec<Access>, Refusal> {
        let access = self.access(action, input)?;
        if action != RETRY {
            return Ok(access);
        }
        let export = inputs::read::<RetryInput>(input)?.export();
        match self.origins.of(export) {
            Some(own) if own.client == client => Ok(access),
            Some(_) => Ok(self.of_another(client, access)),
            None => Ok(Vec::new()),
        }
    }

    /// Файл повтора называет прежний заказ, а не просьба. Нет такого заказа или он чужой и закрытый — нет и файла, и права на
    /// файл без места спрашивать не о чем: ответ будет «такого нет».
    fn names_files_later(&self, action: &str) -> bool {
        action == RETRY
    }

    fn access(&self, action: &str, input: &Value) -> Result<Vec<Access>, Refusal> {
        let write = |path: String| Access {
            right: Right::WriteFiles,
            path: Some(path),
        };
        if action == RETRY {
            let export = inputs::read::<RetryInput>(input)?.export();
            let queue = self.desk.queue();
            let job = queue.jobs().iter().find(|job| job.id() == export);
            let output = job.map(|job| job.snapshot().request().output.to_string_lossy());
            return Ok(output
                .map(|path| write(path.into_owned()))
                .into_iter()
                .collect());
        }
        let videos = inputs::read::<ExportInput>(input)?.videos().into_iter();
        Ok(videos.map(|video| write(video.path)).collect())
    }

    fn perform(&self, asked: &Asked, action: &str, input: &Value) -> Result<Acted, Refusal> {
        match action {
            EXPORT => self.order(asked, &inputs::read(input)?),
            RETRY => {
                let order = self.order_again(asked, &inputs::read(input)?)?;
                Ok(Acted::Ordered(Box::new(order)))
            }
            _ => Err(Refusal::new(RefusalCode::UnknownOperation).because(reasons::ACTION_UNKNOWN)),
        }
    }
}

impl Readings for ExportActions {
    fn list(&self) -> Vec<Capability> {
        vec![listed::listed()]
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        listed::read(asked, &self.host()?, &self.desk, &self.origins)
    }
}
