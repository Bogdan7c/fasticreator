//! Поиск потерянного файла: выбранная замена сначала разбирается в фоне и только потом
//! встаёт на место материала. Неподходящую замену называем, проект при этом не меняется.

use std::collections::HashMap;
use std::path::Path;

use super::EditorApp;
use crate::editor::EditorCommand;
use crate::media::payload::SourceReport;
use crate::media::request::MediaPathError;
use crate::media::{MediaEvent, MediaIntent, MediaPath, RequestId};
use crate::model::ids::MediaId;
use crate::model::media::{MediaKind, MediaSource};
use crate::model::project::Project;
use crate::state::client_view::Seat;
use crate::ui::notices;

/// Замены, которые ещё разбираются. Ответы прежнего проекта медиасервис не отдаёт.
#[derive(Debug, Default)]
pub(super) struct Relinks {
    pending: HashMap<RequestId, (MediaId, MediaPath, Seat)>,
}

/// Почему файл не может заменить потерянный.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unfit {
    NoPicture,
    NoSound,
    /// Картинка вместо видео или наоборот.
    OtherKind,
    /// Клипы монтажа берут материал дальше, чем кончается файл.
    TooShort,
}

impl Unfit {
    const fn reason(self) -> &'static str {
        match self {
            Self::NoPicture => "it has no picture.",
            Self::NoSound => "it has no sound.",
            Self::OtherKind => "a still image and a video cannot replace each other.",
            Self::TooShort => "it is shorter than the part used in the project.",
        }
    }
}

impl EditorApp {
    pub(super) fn request_relink(&mut self, media: MediaId, file: &Path) {
        let path = match MediaPath::new(&file.to_string_lossy()) {
            Ok(path) => path,
            // Диалог вернул пустой путь: выбирать нечего.
            Err(MediaPathError::Empty) => {
                self.state.notify("No file was chosen.");
                return;
            }
        };
        let intent = MediaIntent::AnalyzeSource { path: path.clone() };
        match self.media.submit(intent, self.media_clock) {
            Ok(request) => {
                let seat = self.controller.seat();
                self.relinks.pending.insert(request, (media, path, seat));
            }
            Err(error) => self.state.notify(notices::media_submit_text(error)),
        }
    }

    /// `true` — событие было про замену файла и уже обработано.
    pub(super) fn follow_relink_event(&mut self, event: &MediaEvent) -> bool {
        let Some((media, path, seat)) = self.relinks.pending.remove(&event.request()) else {
            return false;
        };
        match event {
            MediaEvent::SourceAnalyzed { report, .. } => self.relink((media, seat), &path, report),
            MediaEvent::Failed { error, .. } => {
                let notice = notices::import_failure_notice(path.file_name(), *error);
                self.state.notify(notice);
            }
            // Отменённый разбор ничего не меняет.
            _ => {}
        }
        true
    }

    fn relink(&mut self, (media, seat): (MediaId, Seat), path: &MediaPath, report: &SourceReport) {
        // Файл у всех монтажей общий, а вот ветку, где его искали, могли и закрыть.
        let Ok(document) = self.controller.read_near(seat) else {
            return;
        };
        // Пока файл разбирался, материал могли убрать из проекта.
        let Some(source) = document.media_source(media) else {
            return;
        };
        if let Err(unfit) = check(&document, source, report) {
            let file = path.file_name();
            let notice = format!("{file} cannot replace this media: {}", unfit.reason());
            self.state.notify(notice);
            return;
        }
        let path = path.as_str().to_owned();
        let command = EditorCommand::RelinkMediaSource { media, path };
        match self.controller.apply_beside_gesture(seat, command) {
            Ok(outcome) => {
                // Файл только что прочитан: он на месте, пометку о потере снимаем.
                self.save.mark_source_relinked(media);
                self.follow_change(outcome.change());
                // Файл вернулся на прежнее место: документ тот же, но миниатюру пора просить снова.
                let source = self.controller.document().media_source(media);
                if let Some(content) = source.map(MediaSource::content_key) {
                    self.library_media.forget_failure(content);
                }
                self.state.notify("Media relinked.");
            }
            Err(error) => self.state.notify(notices::refused_text(&error)),
        }
    }
}

/// Хватит ли файла всем клипам, которые берут этот материал.
fn check(document: &Project, source: &MediaSource, report: &SourceReport) -> Result<(), Unfit> {
    if source.is_still() != report.is_still() {
        return Err(Unfit::OtherKind);
    }
    let clips = document.clips_everywhere();
    for clip in clips.filter(|clip| clip.media_source() == Some(source.id())) {
        match clip.stream() {
            MediaKind::Video if !report.streams().video => return Err(Unfit::NoPicture),
            MediaKind::Audio if !report.streams().audio => return Err(Unfit::NoSound),
            _ => {}
        }
        // Картинка годится для клипа любой длины.
        if !report.is_still() && !clip.fits_material(report.duration()) {
            return Err(Unfit::TooShort);
        }
    }
    // Клипов может и не быть, но карточка обещает потоки, которые нужны будущим клипам.
    let (had, has) = (source.streams(), report.streams());
    if had.video && !has.video {
        return Err(Unfit::NoPicture);
    }
    if had.audio && !has.audio {
        return Err(Unfit::NoSound);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::media::{MediaSourceSpec, MediaStreams};
    use crate::model::project::{ClipSpec, Speed, TrackKind};
    use crate::model::settings::ProjectSettings;
    use crate::model::time::{Time, TimeRange};
    use crate::test_support::DirectEdits;

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).unwrap()
    }

    /// Десятисекундное видео, из которого монтаж берёт первые четыре секунды.
    fn project() -> (Project, MediaId) {
        let mut project = Project::new(ProjectSettings::default());
        let streams = MediaStreams::only(MediaKind::Video);
        let media = project
            .add_source(MediaSourceSpec::new("lost.mp4", streams, seconds(10.0)))
            .unwrap();
        let track = project.add_track(TrackKind::Video, "V1");
        let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
        let spec = ClipSpec::media("lost.mp4", media, range, Time::ZERO, Speed::NORMAL);
        project.add_clip(track, spec).unwrap();
        (project, media)
    }

    #[test]
    fn a_replacement_must_cover_what_the_clips_use() {
        let (project, media) = project();
        let source = project.media_source(media).unwrap();
        let size = ProjectSettings::default().frame_size();
        let video = |length| SourceReport::of(MediaKind::Video, seconds(length)).with_video(size);
        let verdict = |report| check(&project, source, &report);
        assert_eq!(verdict(video(4.0)), Ok(()));
        assert_eq!(verdict(video(3.0)), Err(Unfit::TooShort));
        assert_eq!(
            verdict(SourceReport::of(MediaKind::Audio, seconds(10.0)).with_audio()),
            Err(Unfit::NoPicture)
        );
    }
}
