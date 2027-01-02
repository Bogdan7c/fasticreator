//! Диск под файлом проекта: ломается, зависает и чинится, пока живут окна.
use super::{super::*, CopiesDisk, HELD_AT_MOST};
use crate::project_file::WriteError;
use std::{
    path::Path,
    sync::{Arc, Condvar, Mutex},
    time::Instant,
};

/// Диск под файлом проекта: его ломают и заставляют ждать.
#[derive(Clone, Default)]
pub(super) struct Disk(Arc<(Mutex<State>, Condvar)>);

#[derive(Clone, Copy, Default)]
pub(super) struct State {
    pub is_broken: bool,
    pub is_held: bool,
    /// Столько следующих записей диск не ответит вовсе.
    pub hangs_next: usize,
    /// Столько записей он не отпускает сейчас.
    pub hanging: usize,
    /// Кого не отпускал — отпустил.
    pub lets_go: bool,
}

impl Disk {
    pub fn now(&self) -> State {
        *self.0.0.lock().unwrap()
    }

    pub fn becomes(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.0.0.lock().unwrap());
        self.0.1.notify_all();
    }
}

/// Тот же диск, каким его видит одна программа. Она кончилась — кончилась и её запись, которой диск так и не ответил: лечь позже ей уже некому.
pub(super) struct DiskOfProgram {
    pub disk: Disk,
    pub program: CopiesDisk,
}

impl ProjectWriter for DiskOfProgram {
    fn write(
        &self,
        path: &Path,
        bytes: &[u8],
        grounds: Grounds<'_>,
    ) -> Result<SystemTime, WriteError> {
        if !self.waits_out_the_silence() {
            return self.disk.takes(&self.program, path, bytes, grounds);
        }
        let done = self.disk.takes(&self.program, path, bytes, grounds);
        self.disk.becomes(|now| now.hanging -= 1);
        done
    }
}

impl DiskOfProgram {
    /// Запись, которой диск не отвечает, пока не отпустит. `false` — он отвечает.
    fn waits_out_the_silence(&self) -> bool {
        let (state, changed) = &*self.disk.0;
        let mut now = state.lock().unwrap();
        if now.hangs_next == 0 {
            return false;
        }
        now.hangs_next -= 1;
        now.hanging += 1;
        while !now.lets_go {
            if self.program.is_dead() {
                now.hanging -= 1;
                drop(now);
                std::panic::resume_unwind(Box::new("программа кончилась"));
            }
            now = changed
                .wait_timeout(now, Duration::from_millis(1))
                .unwrap()
                .0;
        }
        true
    }
}

impl Disk {
    fn takes(
        &self,
        program: &CopiesDisk,
        path: &Path,
        bytes: &[u8],
        grounds: Grounds<'_>,
    ) -> Result<SystemTime, WriteError> {
        let (state, changed) = &*self.0;
        let until = Instant::now() + HELD_AT_MOST;
        let mut now = state.lock().unwrap();
        while now.is_held && Instant::now() < until {
            if program.is_dead() {
                drop(now);
                std::panic::resume_unwind(Box::new("программа кончилась"));
            }
            let soon = Duration::from_millis(1);
            now = changed.wait_timeout(now, soon).unwrap().0;
        }
        let is_broken = now.is_broken;
        drop(now);
        if is_broken {
            return Err(WriteError::Write {
                path: path.to_owned(),
                kind: std::io::ErrorKind::StorageFull,
            });
        }
        AtomicProjectWriter::new().write(path, bytes, grounds)
    }
}
