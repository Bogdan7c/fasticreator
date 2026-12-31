//! Кто заводит помощников и ждёт их.
//!
//! Что помощник делает и что он рассказывает, знает движок, а чей это процесс — нет. Служба заводит его через ряд: зависшего тот убьёт, а сама служба на каждом шаге
//! ожидания подаёт признак жизни и слышит, что её остановили ([`Nurse`]). Помощник, которому самому нужен помощник, ряда не имеет и держит процесс сам
//! ([`Alone`]).
use std::{
    io,
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::atomic::{AtomicBool, Ordering},
};

/// Кто заводит помощника и ждёт его.
pub trait Nurse: Sync {
    /// Заводит процесс. Брошенное значение убивает его и дожидается, пока его не станет.
    fn start(&self, command: &mut Command) -> io::Result<Box<dyn Running>>;

    /// Ещё один шаг ожидания: помощник жив, и ждут его не зря. `false` — ждать больше незачем. Спрашивают много раз в секунду.
    fn keeps_waiting(&self) -> bool;
}

/// Помощник за работой.
pub trait Running {
    /// Его вход. Закрытый вход значит «заканчивай».
    fn take_input(&mut self) -> Option<ChildStdin>;
    fn take_output(&mut self) -> Option<ChildStdout>;
    /// Вышел ли он.
    fn is_over(&mut self) -> io::Result<bool>;
}

/// Ожидание без ряда: процесс держит тот, кто его завёл.
#[derive(Default)]
pub struct Alone<'a> {
    /// Поднят — ждать больше незачем. `None` — ждут до конца.
    cancel: Option<&'a AtomicBool>,
}

impl<'a> Alone<'a> {
    pub const fn until(cancel: &'a AtomicBool) -> Self {
        Self {
            cancel: Some(cancel),
        }
    }
}

impl Nurse for Alone<'_> {
    fn start(&self, command: &mut Command) -> io::Result<Box<dyn Running>> {
        Ok(Box::new(Own(command.spawn()?)))
    }

    fn keeps_waiting(&self) -> bool {
        self.cancel
            .is_none_or(|cancel| !cancel.load(Ordering::Relaxed))
    }
}

/// Процесс, которого не бросают работать без присмотра.
struct Own(Child);

impl Running for Own {
    fn take_input(&mut self) -> Option<ChildStdin> {
        self.0.stdin.take()
    }

    fn take_output(&mut self) -> Option<ChildStdout> {
        self.0.stdout.take()
    }

    fn is_over(&mut self) -> io::Result<bool> {
        Ok(self.0.try_wait()?.is_some())
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        // Тому, кто уже вышел, это не повредит.
        if let Err(error) = self.0.kill().and_then(|()| self.0.wait().map(drop)) {
            eprintln!("Помощник не остановлен: {error}");
        }
    }
}
