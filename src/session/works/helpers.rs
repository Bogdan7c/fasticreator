//! Помощники: отдельные процессы, которыми работает служба.
//!
//! Поток, зависший внутри системы, можно только бросить, а процесс — убить. Поэтому процесс служба заводит через ряд
//! ([`Underway::help`](super::underway::Underway::help)): велели остановиться, а помощник не слышит — его убивают вместе со всеми, кого он сам завёл, и
//! поток, который его ждал, возвращается к делу.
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
    /// Работа кончена, и новых ей не заводят: поток мог не услышать этого и просить следующего.
    is_over: bool,
}

impl Helpers {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn start(&self, command: &mut Command) -> io::Result<Helper> {
        // Под замком: иначе помощник родился бы сразу после того, как всех убили.
        let mut known = self.known();
        if known.is_over {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let helper = Helper::start(command)?;
        known.groups.retain(|own| own.strong_count() > 0);
        known.groups.push(Arc::downgrade(&helper.group));
        Ok(helper)
    }

    /// Убивает всех, кто ещё работает, и больше не заводит. `false` — никого и не было.
    pub fn kill_all(&self) -> bool {
        let known: Vec<_> = {
            let mut known = self.known();
            known.is_over = true;
            std::mem::take(&mut known.groups)
        };
        let alive = known.iter().filter_map(Weak::upgrade);
        alive.map(|group| group.kill()).count() > 0
    }
}
