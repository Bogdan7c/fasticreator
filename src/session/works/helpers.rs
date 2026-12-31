//! Помощники: отдельные процессы, которыми работает служба.
//!
//! Поток, зависший внутри системы, можно только бросить, а процесс — убить. Поэтому процесс служба заводит через ряд
//! ([`Underway::help`](super::underway::Underway::help)): велели остановиться, а помощник не слышит — его убивают вместе со всеми, кого он сам завёл, и
//! поток, который его ждал, возвращается к делу.
//!
//! Программу могли убить и саму, и тогда убивать помощников некому. Поэтому каждый обязан уйти, когда закрылся его вход: стоит он на чём угодно, а поток, который
//! этот вход слушает, цел.
use std::{
    io,
    process::{Child, ChildStdin, ChildStdout, Command, ExitStatus},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

/// Как часто смотреть, вышел ли помощник. Звонка об этом у системы нет.
const LOOKS_EVERY: Duration = Duration::from_millis(10);

/// Помощник за работой. Бросили — его больше нет.
///
/// Просить его остановиться по-хорошему — дело службы: закрыть [`input`](Self::input). Так же он узнаёт, что программы не стало.
pub struct Helper {
    group: Arc<Group>,
    pub input: Option<ChildStdin>,
    pub output: Option<ChildStdout>,
}

impl Helper {
    fn start(command: &mut Command) -> io::Result<Self> {
        // Своя группа: убить её — значит убить и всех, кого помощник завёл.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(command, 0);
        let mut child = command.spawn()?;
        Ok(Self {
            input: child.stdin.take(),
            output: child.stdout.take(),
            group: Arc::new(Group(Mutex::new(Leader {
                process: child,
                is_gone: false,
            }))),
        })
    }

    /// Вышел ли он. Кого завёл сам и не прибрал, тех уже нет.
    pub fn is_over(&self) -> io::Result<Option<ExitStatus>> {
        self.group.leader().is_over()
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.group.kill();
        // Убитого дожидаются: иначе он остался бы в списке процессов.
        while matches!(self.is_over(), Ok(None)) {
            std::thread::sleep(LOOKS_EVERY);
        }
    }
}

/// Процесс и те, кого он завёл.
struct Group(Mutex<Leader>);

struct Leader {
    process: Child,
    /// Его уже нет, и номер его группы система вправе отдать другому.
    is_gone: bool,
}

impl Group {
    fn leader(&self) -> MutexGuard<'_, Leader> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn kill(&self) {
        let mut leader = self.leader();
        if !leader.is_gone {
            leader.kill_group();
        }
    }
}

impl Leader {
    fn is_over(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = self.process.try_wait()?;
        if status.is_some() && !self.is_gone {
            // Сразу вслед за выходом: пока в группе есть хоть кто-то, номер её система никому не отдаст.
            self.kill_group();
            self.is_gone = true;
        }
        Ok(status)
    }

    fn kill_group(&mut self) {
        #[cfg(unix)]
        {
            use rustix::process::{Pid, Signal, kill_process_group};
            if let Some(group) = i32::try_from(self.process.id())
                .ok()
                .and_then(Pid::from_raw)
            {
                // В группе никого — убивать некого.
                let _ = kill_process_group(group, Signal::KILL);
            }
        }
        if let Err(error) = self.process.kill() {
            eprintln!("Помощник не остановлен: {error}");
        }
    }
}

/// Помощники одной работы. Держит их служба, а ряд знает, кого убить.
#[derive(Default)]
pub(super) struct Helpers(Mutex<Known>);

#[derive(Default)]
struct Known {
    groups: Vec<Weak<Group>>,
    /// Новых больше не заводят: поток мог не услышать, что его остановили, и просить следующего.
    is_closed: bool,
}

impl Helpers {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn start(&self, command: &mut Command) -> io::Result<Helper> {
        self.start_with(|| Helper::start(command))
    }

    fn start_with(&self, launch: impl FnOnce() -> io::Result<Helper>) -> io::Result<Helper> {
        if self.known().is_closed {
            return Err(io::ErrorKind::Interrupted.into());
        }
        // Без замка: программа лежит на диске, а он мог и зависнуть. Держало бы это и того, кто пришёл всех убить.
        let helper = launch()?;
        let mut known = self.known();
        if known.is_closed {
            // Всех уже убили, а этот опоздал: уходит и он.
            drop(known);
            drop(helper);
            return Err(io::ErrorKind::Interrupted.into());
        }
        known.groups.retain(|own| own.strong_count() > 0);
        known.groups.push(Arc::downgrade(&helper.group));
        Ok(helper)
    }

    /// Новых больше не заводить. Кто работает, пусть кончает сам.
    pub fn close(&self) {
        self.known().is_closed = true;
    }

    /// Убивает всех, кто ещё работает, и больше не заводит. `false` — никого и не было.
    pub fn kill_all(&self) -> bool {
        let known: Vec<_> = {
            let mut known = self.known();
            known.is_closed = true;
            std::mem::take(&mut known.groups)
        };
        let alive = known.iter().filter_map(Weak::upgrade);
        alive.map(|group| group.kill()).count() > 0
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::session::works::fake::Gate;
    use std::{sync::mpsc, time::Instant};

    /// Дольше этого здесь ничего не ждут.
    const PATIENCE: Duration = Duration::from_secs(20);

    fn is_alive(process: u32) -> bool {
        let state = std::fs::read_to_string(format!("/proc/{process}/stat"));
        state.is_ok_and(|state| !state.contains(") Z "))
    }

    /// Программа помощника лежит на мёртвом диске, и система никак его не запустит. Того, кто пришёл всех убить, это не держит, а помощник, который родился
    /// позже, не живёт.
    #[test]
    fn a_launch_that_hangs_holds_nobody() {
        let helpers = Arc::<Helpers>::default();
        let gate = Gate::default();
        let (told, heard) = mpsc::channel();
        let launching = {
            let (helpers, gate) = (Arc::clone(&helpers), gate.clone());
            std::thread::spawn(move || {
                let started = helpers.start_with(|| {
                    gate.pass();
                    let helper = Helper::start(Command::new("sleep").arg("600"))?;
                    told.send(helper.group.leader().process.id()).unwrap();
                    Ok(helper)
                });
                started.map(drop).map_err(|error| error.kind())
            })
        };
        gate.wait_for_work();
        let (killed, was_killed) = mpsc::channel();
        std::thread::spawn(move || killed.send(helpers.kill_all()));
        let found = was_killed.recv_timeout(PATIENCE);
        assert_eq!(found, Ok(false), "убийцу держит запуск");
        gate.open();
        let late = heard.recv_timeout(PATIENCE).unwrap();
        let started = launching.join().unwrap();
        assert_eq!(started, Err(io::ErrorKind::Interrupted));
        let deadline = Instant::now() + PATIENCE;
        while is_alive(late) {
            assert!(Instant::now() < deadline, "опоздавший помощник живёт");
            std::thread::sleep(LOOKS_EVERY);
        }
    }
}
