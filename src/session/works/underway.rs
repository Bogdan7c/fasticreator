//! Работа, которую делают прямо сейчас, глазами службы: чем работать, сколько рассказать, не пора ли бросить.
use super::{
    drafts::{self, DraftFile, FileSeen, LastWord, OverDraft, Place, Placed, Ready, taken},
    helpers::{Helper, Helpers},
    recipe::{self, Order, ReadFile},
    service::{crashed, own_files},
    tools::{Chosen, Tools},
};
use crate::{
    engine::ports::Kit,
    model::{knowledge::Knowledge, project::Project},
};
use kernel::{
    Ear, Frozen, Host, JobRun, NotPublished, ProjectTurn, Pulse, RealPath, Report, Requester,
    StopFlag, Waker, Warrant, reasons,
};
use protocol::{ClientId, InputVersions, JobId, Refusal, RefusalCode, Revision, Right, VariantId};
use std::{
    collections::HashMap,
    path::PathBuf,
    process::Command,
    sync::{
        Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, ThreadId},
    time::{Duration, Instant},
};

/// Чаще этого из тесного цикла не рассказывают. Не настройка: как часто долю слышат клиенты, решает `progress_milliseconds` раздела
/// `[clients]`, а здесь лишь не толкутся у замка ядра.
const LOOP_TELLS_EVERY: Duration = Duration::from_millis(50);
/// Сон конечен, хотя разбудят раньше: новостью или просьбой остановиться.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "первой понадобится службе с чужим потоком")
)]
const ASLEEP: Duration = Duration::from_secs(3_600);

/// Считает нынешние версии входов.
type Inputs<'a> = dyn Fn(&Project, &Knowledge) -> InputVersions + Sync + 'a;
#[cfg(test)]
type Watch<'a> = dyn Fn() + Sync + 'a;

/// Рабочее место, которое ряд даёт работе.
#[derive(Clone, Copy)]
pub(super) struct Desk<'a> {
    pub tools: &'a Tools,
    pub helpers: &'a Helpers,
    /// Сколько ждать того, кто не отвечает.
    pub patience: Duration,
}

/// Шаги расчёта, который о работах ничего не знает: на каждом он спрашивает, не пора ли бросить. Спрашивает — значит, не завис: это и признак жизни.
/// Копии можно раздать потокам одной работы и обратным вызовам.
#[derive(Clone, Debug)]
pub struct Steps {
    stop: StopFlag,
    pulse: Pulse,
}

impl Steps {
    pub(super) fn of(run: &JobRun) -> Self {
        Self {
            stop: run.stop_flag(),
            pulse: run.pulse(),
        }
    }

    /// Стоит двух атомиков: спрашивать можно хоть тысячу раз в секунду.
    pub fn should_stop(&self) -> bool {
        self.pulse.beat();
        self.stop.is_raised()
    }
}

/// Работа в руках у службы. Делиться ею между потоками одной работы можно.
pub struct Underway<'a> {
    host: &'a Host,
    run: &'a JobRun,
    desk: &'a Desk<'a>,
    /// Для какой ветки какого проекта считают. `None` — документ ни при чём.
    about: Option<(ProjectTurn, VariantId)>,
    order: Order<'a>,
    /// Приметы файлов библиотеки среди входов. Снимают их один раз, с первым вопросом о файле.
    sources: OnceLock<Vec<ReadFile>>,
    entered: Mutex<Entered>,
    inputs: &'a Inputs<'a>,
    last_word: &'a LastWord<'a>,
    /// Проверка смотрит, где сейчас исполнитель.
    #[cfg(test)]
    watch: Option<&'a Watch<'a>>,
    looked: Mutex<Looked>,
    is_outdated: AtomicBool,
    is_for_good: AtomicBool,
    /// На паузу ставит одно ожидание, а снимает иногда другое.
    is_paused: AtomicBool,
    /// Слышат только об этой работе. У каждого её потока ухо своё: с общим спящий держал бы его под замком, и второй проспал бы «Стоп».
    ears: Mutex<HashMap<ThreadId, Ear>>,
    pulse: Pulse,
}

/// Чем кончилось ожидание посреди дела.
#[must_use = "на Exporting отпускают файлы, на Stop уходят"]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eyes {
    /// Можно дальше.
    Free,
    /// Начался экспорт. Всё, что держали под замком, отпускают сейчас же.
    Exporting,
    /// Велели остановиться.
    Stop,
}

/// Файлы заказчика, которые уже открывали. По ним, как и по остальному, узнают готовое после падения, поэтому первый же вопрос о нём список закрывает.
#[derive(Default)]
struct Entered {
    files: Vec<ReadFile>,
    is_closed: bool,
    /// Служба открывала файл и после этого.
    is_late: bool,
}

/// Когда в последний раз смотрели по сторонам.
struct Looked {
    told_at: Option<Instant>,
    /// Последняя версия проекта, для которой входы сверены.
    revision: Revision,
}

impl<'a> Underway<'a> {
    pub(super) fn new(
        (host, run): (&'a Host, &'a JobRun),
        desk: &'a Desk<'a>,
        (about, order): (Option<(ProjectTurn, VariantId)>, Order<'a>),
        inputs: &'a Inputs<'a>,
        last_word: &'a LastWord<'a>,
    ) -> Self {
        Self {
            ears: Mutex::new(HashMap::from([(thread::current().id(), run.ear())])),
            pulse: run.pulse(),
            host,
            run,
            desk,
            about,
            order,
            sources: OnceLock::new(),
            entered: Mutex::default(),
            inputs,
            last_word,
            #[cfg(test)]
            watch: None,
            looked: Mutex::new(Looked {
                told_at: None,
                // Документ мог уйти вперёд, пока работа стояла в очереди: первый же взгляд это заметит.
                revision: run.input().map_or(Revision(0), |input| input.revision),
            }),
            is_outdated: AtomicBool::new(false),
            is_for_good: AtomicBool::new(false),
            is_paused: AtomicBool::new(false),
        }
    }

    /// Дальше о каждом шаге исполнителя узнаёт `watch`.
    #[cfg(test)]
    pub(super) const fn watched_by(mut self, watch: &'a Watch<'a>) -> Self {
        self.watch = Some(watch);
        self
    }

    /// Служба о чём-то спросила или что-то сказала: мимо этого места проходит работа любой из них. В самой программе здесь ничего нет.
    #[inline]
    fn steps_on(&self) {
        #[cfg(test)]
        self.watch.iter().for_each(|watch| watch());
    }

    pub fn tools(&self) -> &Tools {
        self.steps_on();
        self.desk.tools
    }

    /// Все ветки открытого проекта в этот самый миг. Для дела с файлом, которого вернуть нельзя: держит ли его проект, спрашивают вплотную к делу, а не в миг просьбы ([`About::BesideOpen`](super::craft::About::BesideOpen)).
    pub fn open_documents(&self) -> Vec<Frozen> {
        self.host.everywhere().documents
    }

    /// Настройки, какими они были в миг просьбы. Сменили их, пока работа ждала очереди или шла, — это уже для следующей.
    pub const fn settings(&self) -> &Chosen {
        self.order.settings
    }

    /// Видеокарта, нейросети и полки. Кадры файлов улучшают так, как просили в миг заказа. Берут комплект один раз на работу.
    pub fn kit(&self) -> Result<Kit, Refusal> {
        let kit = self.tools().workshop.kit()?;
        Ok(Kit {
            shelves: kit.shelves.improving(self.order.settings.looks),
            ..kit
        })
    }

    /// Для какого проекта она. `None` — ни для какого.
    pub fn project(&self) -> Option<ProjectTurn> {
        self.about.map(|(project, _)| project)
    }

    /// Номер этой работы.
    pub fn job(&self) -> JobId {
        self.run.id()
    }

    /// Кто просил эту работу. `None` — никто: редактор взялся за неё сам.
    pub fn customer(&self) -> Option<(ClientId, Requester)> {
        self.host.customer_of(self.run)
    }

    /// Разрешение, на котором идёт эта работа: продолжают её на нём же. `None` — права уже не действуют.
    pub fn warrant(&self) -> Option<Warrant> {
        self.host.warrant_of(self.run)
    }

    /// Флаг для расчёта, который о работах ничего не знает: поднят — отменили, отобрали право, открыли другой проект, программа
    /// заканчивает или устарел вход.
    pub fn stop_flag(&self) -> StopFlag {
        self.run.stop_flag()
    }

    pub fn should_stop(&self) -> bool {
        self.steps_on();
        self.run.should_stop()
    }

    /// Расчёт сделал ещё один шаг, хотя доли от этого не прибавилось. Замка ядра здесь нет.
    pub fn step(&self) {
        self.steps_on();
        self.pulse.beat();
    }

    /// То же для расчёта, который о работах не знает, и для обратных вызовов: [`Steps`].
    pub fn steps(&self) -> Steps {
        Steps::of(self.run)
    }

    /// Файл, который назвал заказчик: куда на самом деле ведёт путь и пускают ли его туда. Открывать и называть в правке дальше надо ответ, а не
    /// присланное: ссылку могли и перевести. Диск может зависнуть здесь, но держит он только этот поток.
    ///
    /// Всё, что читают, открывают раньше первого [`draft`](Self::draft) и [`made_before`](Self::made_before): дальше список прочитанного закрыт, и это отказ. Иначе файл
    /// остался бы в пометке без одного из своих исходников, и после падения сделанное из прежнего сошло бы за нынешнее.
    pub fn enter(&self, right: Right, path: &str) -> Result<RealPath, Refusal> {
        self.steps_on();
        let real = self.host.enter_file(self.run, right, path)?;
        if right == Right::ReadFiles {
            let read = ReadFile::at(real.as_path());
            let mut entered = lock(&self.entered);
            if entered.is_closed {
                entered.is_late = true;
                eprintln!(
                    "{} открывает файл уже после первого черновика",
                    self.order.service
                );
                return Err(crashed());
            }
            entered.files.push(read);
        }
        Ok(real)
    }

    /// Открывала ли служба файл слишком поздно. Отказ она могла и проглотить, а проверка входов — нет.
    #[cfg(test)]
    pub(super) fn has_entered_late(&self) -> bool {
        lock(&self.entered).is_late
    }

    /// Открывала ли служба хоть один файл заказчика.
    #[cfg(test)]
    pub(super) fn has_entered(&self) -> bool {
        !lock(&self.entered).files.is_empty()
    }

    /// Из чего и как делают файл для этого места. С этого мига список прочитанного закрыт.
    fn made_for(&self, place: &Place) -> String {
        let sources = self
            .sources
            .get_or_init(|| recipe::look_at(self.order.files));
        let mut entered = lock(&self.entered);
        entered.is_closed = true;
        recipe::words(&self.order, (sources, &entered.files), place)
    }

    /// Заводит черновик файла рядом с местом, где он будет. Из чего и как его делают, образец знает сам: просьба, настройки, входы, прочитанные файлы. По этому повтор
    /// того же заказа узнает файл, который прежний запуск поставил, а принять не успел ([`made_before`](Self::made_before)).
    pub fn draft(&self, place: Place) -> Result<DraftFile, Refusal> {
        self.steps_on();
        let steps = Some(self.steps());
        let made_for = self.made_for(&place);
        self.tools().drafts.draft(place, &made_for, steps)
    }

    /// Черновик файла, который встанет поверх лежащего. Согласие на замену должно быть в самой просьбе: заказчик вернул во входе вид того, что лежит на этом месте
    /// ([`FileSeen`]). Находит его образец, а не служба. Согласия нет, или лежит там уже другое — отказ, в котором нынешний вид. Не было там ничего — это обычный
    /// [`draft`](Self::draft) на [`Place::Exactly`].
    pub fn draft_over(&self, place: PathBuf) -> Result<OverDraft, Refusal> {
        let lies = FileSeen::at(&place);
        let agreed = lies.filter(|seen| self.order.origin.agrees_to_replace(seen));
        let agreed = agreed.ok_or_else(|| taken(&place))?;
        let steps = Some(self.steps());
        self.tools().drafts.draft_over(place, agreed, steps)
    }

    /// Файл, который для того же самого места уже сделали. Спрашивают раньше, чем браться за долгое: заодно запоминают, какими были исходники, пока их ещё не прочли.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "первой понадобится службе, которая пишет файлы")
    )]
    pub fn made_before(&self, place: &Place) -> Option<Ready> {
        let steps = self.steps();
        let made_for = self.made_for(place);
        self.tools().drafts.made_before(&made_for, Some(&steps))
    }

    /// Запускает помощника — отдельный процесс. Не услышит он просьбы остановиться — его убьёт ряд, вместе со всеми, кого он завёл сам.
    pub fn help(&self, command: &mut Command) -> Result<Helper, Refusal> {
        self.desk.helpers.start(command).map_err(|error| {
            eprintln!("Помощник не запустился: {error}");
            Refusal::new(RefusalCode::Failed)
                .because(reasons::HELPER_NOT_STARTED)
                .with("why", error.kind().to_string())
        })
    }

    /// Ставит часть готового на место, не дожидаясь конца: одну модель из двух, минуту из часа. Входы и отмену сверяют здесь же, и если готовое уже
    /// не нужно, черновики исчезают, а ответ — отказ, с которым остаётся уйти. Поставленное остаётся, чем бы работа ни кончилась. Велели остановиться,
    /// пока оно вставало, — об этом скажет следующий вопрос.
    pub fn publish(&self, drafts: Vec<Ready>) -> Result<(), Refusal> {
        own_files(self.host, self.run, &drafts);
        let begin = || self.host.begin_publishing(self.run, self.inputs);
        let next = || self.host.begin_next_file(self.run);
        let done = drafts::publish(drafts, begin, next, self.last_word);
        match done {
            Err(NotPublished::Outdated) => {
                self.leave_outdated();
                Err(left())
            }
            Err(NotPublished::Stopped) => {
                // Остановить могли и посреди переезда.
                self.host.end_publishing(self.run);
                Err(left())
            }
            Err(NotPublished::Refused(why)) => {
                self.host.end_publishing(self.run);
                Err(why)
            }
            Ok(placed) => {
                Placed::keep_all(placed);
                self.host.end_publishing(self.run);
                Ok(())
            }
        }
    }

    /// Дальше дело, которого назад не взять, и делает его сама служба: переименует файл, отдаст его в корзину. Право, входы и отмену ядро сверяет сейчас, под одним замком, а с этого
    /// мига конец у работы тот, который она назовёт сама. Без этого просьба, снятая под самый конец, звалась бы отменённой, хотя файла уже нет. Диск после этого спрашивают ещё не раз, поэтому перед самим
    /// шагом — [`last_word`](Self::last_word).
    pub fn begin_for_good(&self) -> Result<(), Refusal> {
        let begun = self.host.begin_publishing(self.run, self.inputs);
        self.is_for_good.store(begun.is_ok(), Ordering::Release);
        begun.map_err(|refused| match refused {
            NotPublished::Outdated => {
                self.leave_outdated();
                left()
            }
            NotPublished::Stopped => left(),
            NotPublished::Refused(why) => why,
        })
    }

    /// Последний вопрос перед шагом, которого назад не взять: не сняли ли просьбу и не отозвали ли право, пока отвечал диск. Сам он диска не касается, поэтому всё, о чём спрашивают диск, — раньше него, а сразу после —
    /// шаг.
    pub fn last_word(&self) -> Result<(), Refusal> {
        (self.last_word)().map_err(|_| left())
    }

    /// Сделана такая доля, от нуля до единицы. Заодно смотрит, не устарел ли вход: досчитывать ненужное незачем.
    pub fn report(&self, share: f32) {
        self.steps_on();
        let report = Report {
            progress: Some(share),
            memory_bytes: 0,
        };
        self.host.report_job(self.run, report);
        self.look_at_inputs();
    }

    /// То же из тесного цикла: лишнее пропускает, но признаком жизни остаётся каждый вызов.
    pub fn report_in_loop(&self, share: f32) {
        self.step();
        let now = Instant::now();
        let is_soon = {
            let mut looked = lock(&self.looked);
            let is_soon = looked
                .told_at
                .is_some_and(|told| now.duration_since(told) < LOOP_TELLS_EVERY);
            if !is_soon {
                looked.told_at = Some(now);
            }
            is_soon
        };
        if !is_soon {
            self.report(share);
        }
    }

    /// Будит эту работу из чужого потока: у расчёта, который идёт в стороне, есть новости.
    pub fn waker(&self) -> Waker {
        self.run.waker()
    }

    /// Кончилась ли та работа. Её исполнитель при этом мог и не уйти: завис вместе с диском.
    pub(super) fn is_over(&self, job: JobId) -> bool {
        self.host.is_job_over(job)
    }

    /// Сколько ждать того, кто не отвечает.
    pub(super) const fn patience(&self) -> Duration {
        self.desk.patience
    }

    /// Спит, пока не разбудит [`waker`](Self::waker) или не велят остановиться. Проснуться может и зря. Сон — это молчание: тот, кого ждут, обязан хоть
    /// изредка рассказывать о себе, иначе работу сочтут зависшей.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "первой понадобится службе с чужим потоком")
    )]
    pub fn wait_for_news(&self) {
        self.wait_for_news_within(ASLEEP);
    }

    /// То же, но не дольше. `false` — вышел срок, и никто не звонил.
    pub fn wait_for_news_within(&self, at_most: Duration) -> bool {
        self.should_stop() || self.sleep(at_most)
    }

    fn sleep(&self, at_most: Duration) -> bool {
        let here = thread::current().id();
        let ear = lock(&self.ears).remove(&here);
        let (ear, has_news) = match ear {
            Some(mut ear) => {
                let has_news = ear.wait_for_news(at_most);
                (ear, has_news)
            }
            // Здесь этот поток ещё не спал, и звонил ли кто-нибудь до сих пор, ему не узнать: пусть сперва посмотрит на дело.
            None => (self.run.ear(), true),
        };
        lock(&self.ears).insert(here, ear);
        has_news
    }

    /// Спит, пока видеокарту не станет можно занять надолго: показ и экспорт кончились, а рука спокойна дольше `pause`. Работа тем временем
    /// стоит на паузе, и заказчик это видит. `false` — велели остановиться.
    pub fn wait_until_free(&self, pause: Duration) -> bool {
        let attention = &self.tools().attention;
        let _woken = attention.wakes(self.waker());
        loop {
            // Пока спали, человек мог поправить то самое: дожидаться видеокарты ради прежнего незачем.
            self.look_at_inputs();
            if self.should_stop() {
                return false;
            }
            let Some(asleep) = attention.ask_again_in(pause) else {
                return self.resume();
            };
            self.pause();
            self.sleep(asleep);
        }
    }

    /// Спит, пока видеокарта нужна глазам: идёт показ или ждут кадра. Работа тем временем на паузе, а начатое у неё в руках: так ждут посреди дела, между двумя
    /// кадрами. Начался экспорт — возвращается сразу, хотя бы глаза и ждали: файлы, в которые писать может кто-то один, к этому мигу надо отпустить, их откроет он.
    /// Дальше ждут уже в [`wait_until_free`](Self::wait_until_free), пауза у обоих ожиданий одна.
    pub fn wait_for_eyes(&self) -> Eyes {
        let attention = &self.tools().attention;
        let _woken = attention.wakes(self.waker());
        loop {
            self.look_at_inputs();
            if self.should_stop() {
                return Eyes::Stop;
            }
            if attention.is_exporting() {
                return Eyes::Exporting;
            }
            let Some(asleep) = attention.eyes_wait_for() else {
                return if self.resume() {
                    Eyes::Free
                } else {
                    Eyes::Stop
                };
            };
            self.pause();
            // Себя среди ждущих записали раньше, чем спросили: звонок об экспорте, который начался с тех пор, сну уже не помешает — он кончится сразу.
            self.sleep(asleep);
        }
    }

    fn pause(&self) {
        if !self.is_paused.load(Ordering::Acquire) && self.host.pause_job(self.run).is_ok() {
            self.is_paused.store(true, Ordering::Release);
        }
    }

    /// `false` — велели остановиться, может быть, в этот самый миг.
    fn resume(&self) -> bool {
        let was_paused = self.is_paused.swap(false, Ordering::AcqRel);
        let is_ours = !was_paused || self.host.resume_job(self.run).is_ok();
        is_ours && !self.should_stop()
    }

    /// Взялась ли служба за дело, которого назад не взять.
    pub(super) fn is_for_good(&self) -> bool {
        self.is_for_good.load(Ordering::Acquire)
    }

    pub(super) fn is_outdated(&self) -> bool {
        self.is_outdated.load(Ordering::Acquire)
    }

    /// Вышла новая версия — сверяет входы. Стали другими — велит расчёту остановиться.
    pub(super) fn look_at_inputs(&self) {
        let Some((project, variant)) = self.about else {
            return;
        };
        let latest = self.host.revision();
        if std::mem::replace(&mut lock(&self.looked).revision, latest) == latest {
            return;
        }
        // Проекта или ветки уже нет — о том, чем кончить, ядро знает само.
        let Ok(frozen) = self.host.frozen(project, variant) else {
            return;
        };
        let current = (self.inputs)(&frozen.document, &frozen.knowledge);
        if !self.run.is_still_about(&current) {
            self.leave_outdated();
        }
    }

    /// Вход уже другой: досчитывать незачем.
    fn leave_outdated(&self) {
        self.is_outdated.store(true, Ordering::Release);
        self.run.give_up();
    }
}

/// Работу остановили. Почему, ядро знает само.
pub fn left() -> Refusal {
    Refusal::new(RefusalCode::Cancelled)
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}
