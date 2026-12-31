//! Картинка частиц прямо с диска: файл ввозится в проект и сразу становится частицей.
//!
//! Разбор файла идёт в фоне, поэтому выбранное ждёт, пока он не станет источником проекта.
use super::{EditorApp, file_requests::UseOf, row_desk::media_at};
use crate::{
    drawings::is_drawing,
    editor::{EditorCommand, ParticlesEdit},
    library::ImportStatus,
    model::ids::ClipId,
    state::client_view::Seat,
    ui::notices,
};
use std::path::{Path, PathBuf};

/// Файл, который разбирают ради частиц этого клипа.
#[derive(Debug)]
pub(super) struct AwaitedPicture {
    clip: ClipId,
    /// Откуда о ней просили: пока файл разбирают, человек может открыть другой монтаж.
    seat: Seat,
    file: PathBuf,
}

impl EditorApp {
    /// Человек выбрал файл для частиц клипа `clip`.
    pub(super) fn import_particle_picture(&mut self, clip: ClipId, file: &Path) {
        // Рисунок становится графикой, а графику частицы берут с таймлайна.
        if is_drawing(file) {
            self.bring_files(&[file.to_owned()], UseOf::AnotherThing);
            self.state.notify(notices::DRAWING_FOR_PARTICLES);
            return;
        }
        if media_at(self.controller.document(), file).is_none() {
            self.bring_files(&[file.to_owned()], UseOf::AnotherThing);
        }
        self.awaited_picture = Some(AwaitedPicture {
            clip,
            seat: self.controller.seat(),
            file: file.to_owned(),
        });
        self.follow_particle_picture();
    }

    /// Раз в кадр: файл разобрали — он становится картинкой частиц. Отказ объяснил сам ввоз.
    pub(super) fn follow_particle_picture(&mut self) {
        let Some(AwaitedPicture { clip, seat, file }) = &self.awaited_picture else {
            return;
        };
        let (clip, seat) = (*clip, *seat);
        if let Some(media) = media_at(self.controller.document(), file) {
            self.awaited_picture = None;
            let edit = ParticlesEdit::Media(media);
            let command = EditorCommand::EditParticles { clip, edit };
            // Файл разобрался сам, а рука тем временем может тянуть что угодно.
            let done = self.controller.apply_beside_gesture(seat, command);
            self.follow_outcome(done);
            self.sync_playback_plan();
            return;
        }
        let mut jobs = self.imports.jobs().iter();
        let is_on_its_way = jobs.any(|job| {
            Path::new(job.path().as_str()) == file
                && !matches!(job.status(), ImportStatus::Failed { .. })
        });
        if !is_on_its_way {
            self.awaited_picture = None;
        }
    }
}
