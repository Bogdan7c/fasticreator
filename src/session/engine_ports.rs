//! Движок в сессии: кадры, звук, экспорт, диагностика и службы для клиентов ядра. Окну и службе без окна порты достаются одни и те
//! же, разница только в том, чья видеокарта.
use super::{
    ClientSettings,
    services::{
        ahead::{Ahead, KnownAhead, Makers, physics::place::NoHome, shelf_news::ShelfNews},
        media::{
            Means, Media, cache::CacheShelf, clean_voices::CleanVoices, pages::followed::Followed,
            speech::Speech, voice::by_network,
        },
        objects::{ObjectMeans, ObjectMemory, Objects},
    },
    works::{
        Afresh, Choices, DraftBook, Heard, KnownModels, ModelShelf, Tools, Works,
        attention::Attention, examine_files,
    },
};
use crate::{
    black_box::BlackBox,
    drawings::fonts_with,
    engine::{
        ahead::{KnownFrames, KnownProxies},
        cache_care::CacheCare,
        models::StoredModels,
        ports::{
            MediaResources, Workshop,
            diagnostics::Diagnostics,
            exports::{ExportActions, ExportWorker, OwnerReads},
        },
        shelves::Shelves,
        speech::Hearing,
    },
    export::{ExportDesk, ExportJobId, HelperProcess},
    model::time::Time,
};
use kernel::{Acted, Actions, Asked, Host, Reading, ReadingAsked, Readings, Remembered, reasons};
use operations::Access;
use protocol::{Capability, ClientId, JobId, Refusal, RefusalCode, Value, VariantId};
use std::{sync::Arc, time::Duration};

/// Порты движка и то, что держит их работающими.
pub struct EnginePorts {
    pub(super) resources: Arc<MediaResources>,
    pub(super) exports: Arc<ExportActions>,
    pub(super) diagnostics: Arc<Diagnostics>,
    pub(super) works: Works,
    desk: ExportDesk,
    /// Слышит, чем экспорт пополнил общую полку, пока жив.
    _shelf_news: Arc<ShelfNews>,
    /// Есть, только пока экспорты кому-то нести в общую очередь.
    worker: Option<ExportWorker>,
    /// Сколько помощнику экспорта можно молчать.
    silent_export: Duration,
}

impl EnginePorts {
    /// `tools` — чем работают службы, `settings` — что для них выбрал человек, `desk` — очередь экспорта этой программы: у окна и клиентов она одна.
    pub fn new(tools: Tools, settings: Choices, desk: ExportDesk, limits: &ClientSettings) -> Self {
        let workshop = Arc::clone(&tools.workshop);
        let resources = MediaResources::new(Arc::clone(&workshop), limits.of_engine());
        let exports = ExportActions::new(Arc::clone(&workshop), desk.clone());
        // Стол называет внимание: его же слушают и службы.
        let shelf_news = ShelfNews::of_exports(&tools, tools.attention.exports());
        Self {
            resources: Arc::new(resources),
            exports: Arc::new(exports),
            diagnostics: Arc::new(Diagnostics::new(workshop, limits.of_diagnostics())),
            works: Works::new(tools, settings, limits.staff()),
            desk,
            _shelf_news: shelf_news,
            worker: None,
            silent_export: limits.silent_export(),
        }
    }

    /// Порты программы, которая ничего не считает: список коннекторов правят и без движка.
    pub fn absent(settings: Choices) -> anyhow::Result<Self> {
        let limits = ClientSettings::default();
        let runner = HelperProcess::new(Arc::new(|| ()));
        let cache = CacheCare::of("/nonexistent".into());
        let gates = cache.gates().clone();
        let desk = ExportDesk::new(Box::new(runner), limits.exports_kept(), gates);
        let attention = Attention::new(desk.clone());
        let afresh = Afresh::default();
        let tools = Tools {
            ahead: Ahead::new(
                Makers::of_helpers(),
                (KnownProxies::absent(), KnownFrames::absent()),
                Arc::new(NoHome),
                cache.gates(),
                &attention,
            ),
            objects: Objects::new(ObjectMeans::default(), cache.gates()),
            workshop: Arc::new(NoEngine),
            // Каталог при себе, а моделей у такой программы нет: ни одна служба здесь не запускается.
            models: ModelShelf::new(Arc::new(StoredModels::new("/nonexistent".into())?)),
            examine: examine_files(Time::ZERO),
            heard: Default::default(),
            attention,
            drafts: DraftBook::at("/nonexistent".into()),
            media: Media::new(
                Means {
                    fonts: fonts_with(None),
                    cache,
                    cleaner: by_network(),
                    ear: Arc::new(Hearing::default()),
                    bin: Arc::new(|_| Err(std::io::ErrorKind::Unsupported.into())),
                },
                &afresh,
            ),
            afresh,
        };
        Ok(Self::new(tools, settings, desk, &limits))
    }

    /// Можно ли сейчас занимать видеокарту. Окно рассказывает ему о себе.
    pub fn attention(&self) -> &Attention {
        &self.works.tools().attention
    }

    /// Что программа уже услышала в файлах открытого проекта. Остальных инструментов служб окну не дают: диск и видеокарта заняли бы его
    /// поток.
    pub fn heard(&self) -> &Heard {
        &self.works.tools().heard
    }

    /// Что помнят службы, которые готовят и проверяют заранее.
    pub fn ahead(&self) -> &KnownAhead {
        &self.works.tools().ahead.known
    }

    /// Сколько занято в кеше и не пора ли его прибрать.
    pub fn cache(&self) -> &CacheShelf {
        &self.works.tools().media.memory.cache
    }

    /// Что расслышано в речи и чего ещё хотят.
    pub fn speech(&self) -> &Speech {
        &self.works.tools().media.memory.speech
    }

    /// Какие голоса клипов уже чистые.
    pub fn voices(&self) -> &CleanVoices {
        &self.works.tools().media.memory.voices
    }

    /// Почему не читаются файлы, за которыми идут вещи проекта.
    pub fn pages(&self) -> &Followed {
        &self.works.tools().media.memory.pages
    }

    /// Что нашли на картинке поиски, которые ещё идут, и как идут маски.
    pub fn objects(&self) -> &ObjectMemory {
        self.works.tools().objects.memory()
    }

    /// Велит службам взяться за дело заново.
    pub fn afresh(&self) -> &Afresh {
        &self.works.tools().afresh
    }

    /// Чем занята такая работа и в одной ли очереди она с соседкой: это окно говорит человеку, пока он ждёт.
    pub fn works(&self) -> &Works {
        &self.works
    }

    /// Какие бывают модели и какие скачаны: память о них, а не сам диск.
    pub fn known_models(&self) -> &KnownModels {
        self.works.tools().models.known()
    }

    /// Служба моделей сходила на диск. Проверке ждать её поток незачем.
    #[cfg(test)]
    pub(crate) fn look_at_models(&self) {
        self.works.tools().models.look_at_all();
    }

    /// Сессия появляется позже своих портов.
    pub(super) fn serve(&self, host: &Host) {
        self.exports.serve(host);
        self.resources.serve(host);
    }

    /// Начинает делать то, что просят у служб.
    pub fn start_works(&mut self, host: &Host) -> std::io::Result<()> {
        self.works.start(host)
    }

    /// Начинает писать заказанные видео. `owner` — где владелец узнаёт подробности провала.
    pub fn carry_exports(&mut self, host: &Host, owner: OwnerReads) -> std::io::Result<()> {
        self.worker = Some(self.exports.carry(host, owner, self.silent_export)?);
        Ok(())
    }

    /// Работа ядра, которая стоит за строкой списка видео.
    pub fn export_job(&self, export: ExportJobId) -> Option<JobId> {
        self.exports.job_of(export)
    }

    /// О каком чёрном ящике рассказывать.
    pub fn follow(&self, black_box: &BlackBox) {
        self.diagnostics.follow(black_box);
        self.resources.follow(black_box);
    }

    /// Есть ли заказанные видео, которые ещё не кончились.
    pub fn has_exports(&self) -> bool {
        self.exports.has_orders()
    }

    /// Сколько раз помощники экспорта подали голос. Число стоит на месте — экспорт молчит.
    pub fn exports_heard(&self) -> u64 {
        self.desk.queue().heard()
    }

    /// Молчащего помощника экспорта ждут не дольше этого.
    #[cfg(test)]
    pub(crate) const fn hurry_exports(&mut self, patience: Duration) {
        self.silent_export = patience;
    }

    /// Двигает очередь экспорта, как это делал бы её поток, и отвечает, осталась ли в ней работа. Без этого после
    /// [`close`](Self::close) некому добить помощника, который не слышит отмены.
    pub fn is_export_running(&self) -> bool {
        self.desk.advance();
        self.desk.queue().has_work()
    }

    /// Программа собралась закрыться и сейчас будет ждать, пока чужие программы закончат. Кадров и звука они уже не дождутся:
    /// ждущим отказ сразу, начатое бросают. Передумали — [`resume`](Self::resume).
    pub fn pause(&self) {
        self.resources.pause();
    }

    pub fn resume(&self) {
        self.resources.resume();
    }

    /// Отменяет экспорты, останавливает службы, бросает начатый кадр и отпускает видеокарту. Дальше на любую просьбу —
    /// отказ.
    pub fn close(&mut self) {
        self.worker = None;
        self.works.close();
        self.resources.close();
    }
}

/// Считать не на чем.
struct NoEngine;

impl NoEngine {
    fn refusal() -> Refusal {
        Refusal::new(RefusalCode::Unavailable).because(reasons::ENGINE_NOT_HERE)
    }
}

impl Workshop for NoEngine {
    fn kit(&self) -> Result<crate::engine::ports::Kit, Refusal> {
        Err(Self::refusal())
    }

    fn shelves(&self) -> Result<Shelves, Refusal> {
        Err(Self::refusal())
    }

    fn ready(&self) -> Result<(), Refusal> {
        Err(Self::refusal())
    }
}

/// Действия нескольких хозяев одним списком: у ядра порт действий один.
pub(super) struct AllActions(Vec<Arc<dyn Actions>>);

impl AllActions {
    pub fn of(owners: Vec<Arc<dyn Actions>>) -> Self {
        Self(owners)
    }

    fn owner_of(&self, action: &str) -> Result<&dyn Actions, Refusal> {
        let mut owners = self.0.iter();
        let own = owners.find(|owner| owner.list().iter().any(|own| own.id == action));
        own.map(|owner| &**owner).ok_or_else(|| {
            Refusal::new(RefusalCode::UnknownOperation).because(reasons::ACTION_UNKNOWN)
        })
    }
}

impl Actions for AllActions {
    fn list(&self) -> Vec<Capability> {
        self.0.iter().flat_map(|owner| owner.list()).collect()
    }

    fn ready(&self, action: &str) -> Result<(), Refusal> {
        self.owner_of(action)?.ready(action)
    }

    fn variant_of(&self, action: &str, input: &Value) -> Option<VariantId> {
        self.owner_of(action).ok()?.variant_of(action, input)
    }

    fn is_beside_variants(&self, action: &str, input: &Value) -> bool {
        let owner = self.owner_of(action);
        owner.is_ok_and(|owner| owner.is_beside_variants(action, input))
    }

    fn is_about_project(&self, action: &str, input: &Value) -> bool {
        // Чужого здесь нет: остальные действия у самой сессии, а о незнакомом скажут дальше.
        let owner = self.owner_of(action);
        owner.map_or(true, |owner| owner.is_about_project(action, input))
    }

    fn remembered(&self, action: &str) -> Option<Remembered> {
        self.owner_of(action).ok()?.remembered(action)
    }

    fn access(&self, action: &str, input: &Value) -> Result<Vec<Access>, Refusal> {
        self.owner_of(action)?.access(action, input)
    }

    fn access_for(
        &self,
        client: ClientId,
        action: &str,
        input: &Value,
    ) -> Result<Vec<Access>, Refusal> {
        self.owner_of(action)?.access_for(client, action, input)
    }

    fn names_files_later(&self, action: &str) -> bool {
        let owner = self.owner_of(action);
        owner.is_ok_and(|owner| owner.names_files_later(action))
    }

    fn why_absent(&self, action: &str) -> Option<Refusal> {
        self.0.iter().find_map(|owner| owner.why_absent(action))
    }

    fn perform(&self, asked: &Asked, action: &str, input: &Value) -> Result<Acted, Refusal> {
        self.owner_of(action)?.perform(asked, action, input)
    }
}

/// Чтения нескольких хозяев одним списком: порт у ядра и для них один.
pub(super) struct AllReadings(Vec<Arc<dyn Readings>>);

impl AllReadings {
    pub fn of(owners: Vec<Arc<dyn Readings>>) -> Self {
        Self(owners)
    }

    fn owner_of(&self, query: &str) -> Result<&dyn Readings, Refusal> {
        let mut owners = self.0.iter();
        let own = owners.find(|owner| owner.list().iter().any(|own| own.id == query));
        own.map(|owner| &**owner)
            .ok_or_else(|| Refusal::new(RefusalCode::UnknownOperation).with("got", query))
    }
}

impl Readings for AllReadings {
    fn list(&self) -> Vec<Capability> {
        self.0.iter().flat_map(|owner| owner.list()).collect()
    }

    fn ready(&self, query: &str) -> Result<(), Refusal> {
        self.owner_of(query)?.ready(query)
    }

    fn why_absent(&self, query: &str) -> Option<Refusal> {
        self.0.iter().find_map(|owner| owner.why_absent(query))
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        self.owner_of(asked.query)?.read(asked)
    }
}
