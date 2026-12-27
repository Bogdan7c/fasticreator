//! Физика впрок: запись по просьбе человека, её ход и то, что уже лежит на диске.
use super::EditorApp;
use crate::{
    editor::DocumentRevision,
    engine::solids::{KeepPlace, KeepReport, KeptStanding, folder_beside},
    state::kept_physics::{KeptPhysicsPlace, KeptPhysicsView},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError, channel},
    },
};

/// Что было известно, когда диск смотрели последний раз: без перемен его не трогают.
type Seen = (Option<DocumentRevision>, u64);

#[derive(Default)]
pub(super) struct PhysicsDesk {
    /// Запись, которая идёт сейчас, и файлы, которые после неё не нужны.
    running: Option<(KeepPlace, Arc<KeepReport>, Vec<PathBuf>)>,
    /// Открыли другой проект: закреплённое прежнего ему не принадлежит.
    pub(super) is_other_document: bool,
    /// Файл проекта, рядом с которым ищут посчитанное.
    project: Option<PathBuf>,
    /// Закреплённое, которое едет за проектом под новым именем.
    copying: Option<Receiver<io::Result<()>>>,
    standing: KeptStanding,
    seen: Option<Seen>,
    problem: Option<String>,
}

impl PhysicsDesk {
    fn view(&self) -> KeptPhysicsView {
        let working = self.running.as_ref().map(|(place, report, _)| {
            let place = match place {
                KeepPlace::Cache => KeptPhysicsPlace::Cache,
                KeepPlace::Project => KeptPhysicsPlace::Project,
            };
            (place, report.share())
        });
        KeptPhysicsView {
            is_project_saved: self.project.is_some(),
            working,
            is_prepared: self.standing.is_prepared,
            kept: self.standing.kept,
            is_outdated: !self.standing.outdated.is_empty(),
            problem: self.problem.clone(),
        }
    }

    /// Файл проекта сменился. Сохранённый под другим именем забирает закреплённое с собой: файлы бывают в гигабайты, и
    /// окно их копирования не ждёт.
    fn move_to(
        &mut self,
        project: Option<&Path>,
        is_same_document: bool,
        wake: impl FnOnce() + Send + 'static,
    ) {
        let before = std::mem::replace(&mut self.project, project.map(Path::to_owned));
        self.seen = None;
        self.problem = None;
        // Прежнее копирование, если оно ещё идёт, закончит само: следующему файлу оно не мешает.
        self.copying = None;
        let (Some(before), Some(project), true) = (before, project, is_same_document) else {
            return;
        };
        let [from, to] = [&before, project].map(folder_beside);
        if from == to || !from.is_dir() {
            return;
        }
        let (done, copied) = channel();
        let copy = move || {
            // Не забрали ответ — значит, открыт уже другой проект.
            let _ = done.send(copy_kept(&from, &to));
            wake();
        };
        let thread = std::thread::Builder::new().name("fasticreator-copy-physics".into());
        match thread.spawn(copy) {
            Ok(_) => self.copying = Some(copied),
            Err(error) => self.problem = Some(error.to_string()),
        }
    }

    /// Скопировалось ли закреплённое. `None` — нечему или ещё идёт.
    fn copied(&mut self) -> Option<io::Result<()>> {
        let outcome = match self.copying.as_ref()?.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(io::Error::other("copying has stopped")),
            Ok(outcome) => outcome,
        };
        self.copying = None;
        Some(outcome)
    }
}

/// Копирует закреплённое в папку нового файла. Чужого и уже лежащего там не трогает.
fn copy_kept(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for file in fs::read_dir(from)? {
        let file = file?.path();
        let Some(name) = file.file_name() else {
            continue;
        };
        let target = to.join(name);
        if file.is_file() && !target.exists() {
            // Под настоящим именем лежит только целое.
            let draft = to.join(format!("{}-part", name.display()));
            fs::copy(&file, &draft)?;
            fs::rename(&draft, &target)?;
        }
    }
    Ok(())
}

/// Удаляет файлы, а с последним — и опустевшую папку.
fn remove(files: &[PathBuf]) -> io::Result<()> {
    for file in files {
        match fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        if let Some(folder) = file.parent()
            && fs::read_dir(folder).is_ok_and(|mut left| left.next().is_none())
        {
            fs::remove_dir(folder)?;
        }
    }
    Ok(())
}

impl EditorApp {
    /// Следит за файлом проекта, за идущей записью и за тем, что лежит на диске.
    pub(super) fn follow_kept_physics(&mut self, context: &egui::Context) {
        let project = self.save.location().map(Path::to_owned);
        if self.physics.project != project {
            // Документ тот же, если это не открытие другого файла: тогда его забирают с собой.
            let is_same = !std::mem::take(&mut self.physics.is_other_document);
            let context = context.clone();
            let wake = move || context.request_repaint();
            self.physics.move_to(project.as_deref(), is_same, wake);
            self.playback.look_for_kept_beside(project.as_deref());
        }
        if let Some(outcome) = self.physics.copied() {
            self.physics.problem = outcome.err().map(|error| error.to_string());
            self.playback.take_kept_physics();
        }
        if let Some((_, report, outdated)) = &self.physics.running {
            if let Some(outcome) = report.outcome() {
                let removed =
                    outcome.and_then(|()| remove(outdated).map_err(|error| error.to_string()));
                self.physics.problem = removed.err();
                self.physics.running = None;
                self.playback.take_kept_physics();
            } else {
                context.request_repaint_after(self.config.background.poll_interval);
            }
        }
        let seen = self.playback.physics_edition();
        if self.physics.seen != Some(seen) {
            self.physics.standing = self.playback.kept_physics();
            self.physics.seen = Some(seen);
        }
        self.state.kept_physics = self.physics.view();
    }

    pub(super) fn keep_physics(&mut self, place: KeepPlace) {
        if self.physics.running.is_some() {
            return;
        }
        self.physics.problem = None;
        match self.playback.keep_physics(
            (self.controller.document(), self.controller.knowledge()),
            place,
        ) {
            Ok(report) => {
                let outdated = match place {
                    KeepPlace::Cache => Vec::new(),
                    KeepPlace::Project => self.physics.standing.outdated.clone(),
                };
                self.physics.running = Some((place, report, outdated));
            }
            Err(reason) => self.physics.problem = Some(reason),
        }
    }

    /// Убирает закреплённое за проектом: дальше физику снова считает этот компьютер.
    pub(super) fn forget_kept_physics(&mut self) {
        let mut files = self.physics.standing.outdated.clone();
        files.extend(self.physics.standing.own.clone());
        self.physics.problem = remove(&files).err().map(|error| error.to_string());
        self.playback.take_kept_physics();
    }
}

#[cfg(test)]
#[path = "physics_desk_tests.rs"]
mod tests;
