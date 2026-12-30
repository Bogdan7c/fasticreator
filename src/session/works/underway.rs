//! Работа, которую делают прямо сейчас, глазами службы: чем работать, сколько рассказать, не пора ли бросить.
use super::{
    drafts::{self, Draft},
    tools::Tools,
};
use crate::model::{knowledge::Knowledge, project::Project};
use kernel::{Ear, Host, JobRun, NotPublished, ProjectTurn, RealPath, Report, StopFlag, Waker};
use protocol::{InputVersions, Refusal, RefusalCode, Revision, Right, VariantId};
use std::{
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Чаще этого из тесного цикла не рассказывают. Не настройка: как часто долю слышат клиенты, решает `progress_milliseconds` раздела
/// `[clients]`, а здесь лишь не толкутся у замка ядра.
const LOOP_TELLS_EVERY: Duration = Duration::from_millis(50);
/// Сон конечен, хотя разбудят раньше: новостью или просьбой остановиться.
const ASLEEP: Duration = Duration::from_secs(3_600);

/// Считает нынешние версии входов.
type Inputs<'a> = dyn Fn(&Project, &Knowledge) -> InputVersions + Sync + 'a;

/// Работа в руках у службы. Делиться ею между потоками одной работы можно.
pub struct Underway<'a> {
    host: &'a Host,
    run: &'a JobRun,
    tools: &'a Tools,
    /// Для какой ветки какого проекта считают. `None` — документ ни при чём.
    about: Option<(ProjectTurn, VariantId)>,
    inputs: &'a Inputs<'a>,
    looked: Mutex<Looked>,
    is_outdated: AtomicBool,
    ear: Mutex<Ear>,
    waker: Waker,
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
        tools: &'a Tools,
        about: Option<(ProjectTurn, VariantId)>,
        inputs: &'a Inputs<'a>,
    ) -> Self {
        let ear = host.ear_for_executors();
        Self {
            waker: ear.waker(),
            ear: Mutex::new(ear),
            host,
            run,
            tools,
            about,
            inputs,
            looked: Mutex::new(Looked {
                told_at: None,
                // Документ мог уйти вперёд, пока работа стояла в очереди: первый же взгляд это заметит.
                revision: run.input().map_or(Revision(0), |input| input.revision),
            }),
            is_outdated: AtomicBool::new(false),
        }
    }

    pub const fn tools(&self) -> &Tools {
        self.tools
    }

    /// Флаг для расчёта, который о работах ничего не знает: поднят — отменили, отобрали право, открыли другой проект, программа
    /// заканчивает или устарел вход.
    pub fn stop_flag(&self) -> StopFlag {
        self.run.stop_flag()
    }

    pub fn should_stop(&self) -> bool {
        self.run.should_stop()
    }

    /// Файл, который назвал заказчик: куда на самом деле ведёт путь и пускают ли его туда. Открывать и называть в правке дальше надо ответ, а не
    /// присланное: ссылку могли и перевести. Диск может зависнуть здесь, но держит он только этот поток.
    pub fn enter(&self, right: Right, path: &str) -> Result<RealPath, Refusal> {
        self.host.enter_file(self.run, right, path)
    }

    /// Ставит часть готового на место, не дожидаясь конца: одну модель из двух, минуту из часа. Входы и отмену сверяют здесь же, и если готовое уже
    /// не нужно, черновики исчезают, а ответ — отказ, с которым остаётся уйти. Вышло — работа идёт дальше, и отменить её снова можно.
    pub fn publish(&self, drafts: Vec<Box<dyn Draft>>) -> Result<(), Refusal> {
        let done = drafts::publish(drafts, || self.host.begin_publishing(self.run, self.inputs));
        match done {
            Err(NotPublished::Outdated) => {
                self.leave_outdated();
                Err(left())
            }
            Err(NotPublished::Stopped) => Err(left()),
            Err(NotPublished::Refused(why)) => {
                self.host.end_publishing(self.run);
                Err(why)
            }
            Ok(()) => {
                self.host.end_publishing(self.run);
                Ok(())
            }
        }
    }

    /// Сделана такая доля, от нуля до единицы. Заодно смотрит, не устарел ли вход: досчитывать ненужное незачем.
    pub fn report(&self, share: f32) {
        let report = Report {
            progress: Some(share),
            memory_bytes: 0,
        };
        self.host.report_job(self.run, report);
        self.look_at_inputs();
    }

    /// То же из тесного цикла: лишнее пропускает.
    pub fn report_in_loop(&self, share: f32) {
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
        self.waker.clone()
    }

    /// Спит, пока не разбудит [`waker`](Self::waker) или не велят остановиться. Проснуться может и зря.
    pub fn wait_for_news(&self) {
        if !self.should_stop() {
            lock(&self.ear).wait_for_news(ASLEEP);
        }
    }

    /// Спит, пока видеокарту не станет можно занять надолго: показ и экспорт кончились, а рука спокойна дольше `pause`. Работа тем временем
    /// стоит на паузе, и заказчик это видит. `false` — велели остановиться.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "первой понадобится службе, которая считает впрок")
    )]
    pub fn wait_until_free(&self, pause: Duration) -> bool {
        let mut is_paused = false;
        loop {
            // Пока спали, человек мог поправить то самое: дожидаться видеокарты ради прежнего незачем.
            self.look_at_inputs();
            if self.should_stop() {
                return false;
            }
            let Some(asleep) = self.tools.attention.ask_again_in(pause) else {
                // Остановить могли и в этот миг: тогда об этом скажет следующий взгляд на флаг.
                let is_ours = !is_paused || self.host.resume_job(self.run).is_ok();
                return is_ours && !self.should_stop();
            };
            is_paused = is_paused || self.host.pause_job(self.run).is_ok();
            lock(&self.ear).wait_for_news(asleep);
        }
    }

    pub(super) fn is_outdated(&self) -> bool {
        self.is_outdated.load(Ordering::Acquire)
    }

    /// Вышла новая версия — сверяет входы. Стали другими — велит расчёту остановиться.
    fn look_at_inputs(&self) {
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
pub(super) fn left() -> Refusal {
    Refusal::new(RefusalCode::Cancelled)
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}
