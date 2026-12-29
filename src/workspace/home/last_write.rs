//! Последняя запись настроек: одна попытка, и диска ждут не дольше срока. О неудаче говорят тому, кто читает терминал, а несохранённого
//! нигде больше не хранят: вернуть его при следующем запуске значило бы затереть то, что человек выбрал позже.
use super::SettingsHome;
use crate::{
    ending::{DISK_ANSWERS_WITHIN, HURRIED_PLACE_ANSWERS_WITHIN},
    session::project::in_time,
    terminal::say,
    workspace::{WorkspaceError, complaint_line},
};
use std::{io::ErrorKind, path::Path, time::Instant};

impl SettingsHome {
    /// С этого мига чужим программам отвечают отказом: записать их просьбу уже некому. О том, что приняли раньше, рассказывают
    /// сразу, пока связь с ними есть.
    pub fn stop_accepting(&self) {
        self.known().is_ending = true;
        self.tell();
    }

    /// Программа остаётся: человек передумал или его работе не нашлось места.
    pub fn accept_again(&self) {
        self.known().is_ending = false;
    }

    /// Пишет в файл всё, что ещё ждёт своего срока. Зовут, когда окна на экране уже нет, а проект записан. `false` — не вышло.
    pub fn write_last(&self, is_hurried: &dyn Fn() -> bool) -> bool {
        let began = Instant::now();
        // Торопят — ждут меньше, но не вовсе: исправному диску довольно и этого.
        let patience = || match is_hurried() {
            true => HURRIED_PLACE_ANSWERS_WITHIN,
            false => DISK_ANSWERS_WITHIN,
        };
        let is_over = || began.elapsed() >= patience();
        let home = self.clone();
        let written = in_time(&is_over, move || home.write_all()).unwrap_or_else(|| {
            Err(WorkspaceError::Write {
                path: self.0.store.path().map(Path::to_owned).unwrap_or_default(),
                kind: ErrorKind::TimedOut,
            })
        });
        if let Err(why) = &written {
            let why = complaint_line(why);
            say(format_args!(
                "{why} The program is closing, so the last changes are lost."
            ));
        }
        written.is_ok()
    }

    /// Пишет, пока не ляжет всё: за время записи могла выйти ещё одна перемена.
    fn write_all(&self) -> Result<(), WorkspaceError> {
        while !self.known().unwritten.is_empty() {
            self.write_now()?;
        }
        Ok(())
    }
}
