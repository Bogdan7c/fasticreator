//! Единый план разреза клипа для инструмента, shortcut и контекстного меню.
//!
//! UI может по-разному выбрать `ClipId`, но правила linked-монтажа не зависят от источника
//! ввода. Этот модуль рассчитывает именно документные действия, не меняя ни выделение,
//! ни активный инструмент, ни сам `Project`.

use crate::editor::EditorAction;
use crate::editor::EditorCommand;
use crate::model::ids::ClipId;
use crate::model::project::{ClipOpError, EditPlan, EditStep, LinkedEdit, Project};
use crate::model::time::Time;

/// Результат расчёта разреза: либо одна атомарная команда, либо точная причина отказа.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SplitOutcome {
    /// Команды владельцу документа; у отказа список пуст.
    pub actions: Vec<EditorAction>,
    /// Модельная причина, которую UI показывает пользователю.
    pub refusal: Option<ClipOpError>,
    /// Партнёру связанной группы не хватило места.
    pub blocked: bool,
}

/// Режет клип, а при включённой связи — вместе с его парой.
pub(crate) fn split_clip(document: &Project, clip: ClipId, at: Time, linked: bool) -> SplitOutcome {
    let mut clips = vec![clip];
    if linked && document.has_link(clip) {
        match document.plan_partner_edits(LinkedEdit::Split { clip, at }) {
            EditPlan::Steps(partners) => {
                clips.extend(partners.iter().filter_map(|step| match step {
                    EditStep::Split { clip, .. } => Some(*clip),
                    _ => None,
                }))
            }
            EditPlan::Blocked { .. } => {
                return SplitOutcome {
                    actions: Vec::new(),
                    refusal: None,
                    blocked: true,
                };
            }
            EditPlan::Refused(error) => {
                return SplitOutcome {
                    actions: Vec::new(),
                    refusal: Some(error),
                    blocked: false,
                };
            }
        }
    }
    SplitOutcome {
        actions: vec![EditorAction::Command(EditorCommand::SplitClips {
            clips,
            at,
        })],
        refusal: None,
        blocked: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::media::MediaKind;
    use crate::model::project::{ClipSpec, Speed, TrackKind};
    use crate::model::settings::ProjectSettings;
    use crate::model::time::TimeRange;

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).expect("тестовые секунды представимы")
    }

    #[test]
    fn linked_split_is_one_grouped_command_for_every_input_source() {
        let mut project = Project::new(ProjectSettings::default());
        let video_track = project.add_track(TrackKind::Video, "V1");
        let audio_track = project.add_track(TrackKind::Audio, "A1");
        let video = project
            .add_media_source("picture.mp4", MediaKind::Video, seconds(20.0))
            .expect("видео добавляется");
        let audio = project
            .add_media_source("voice.wav", MediaKind::Audio, seconds(20.0))
            .expect("звук добавляется");
        let range = TimeRange::new(seconds(0.0), seconds(4.0)).expect("интервал верен");
        let video_clip = project
            .add_clip(
                video_track,
                ClipSpec::media("picture.mp4", video, range, Time::ZERO, Speed::NORMAL),
            )
            .expect("видеоклип добавляется");
        let audio_clip = project
            .add_clip(
                audio_track,
                ClipSpec::media("voice.wav", audio, range, Time::ZERO, Speed::NORMAL)
                    .with_stream(MediaKind::Audio),
            )
            .expect("аудиоклип добавляется");
        project
            .link_clips(&[video_clip, audio_clip])
            .expect("клипы связываются");

        let outcome = split_clip(&project, video_clip, seconds(2.0), true);

        assert_eq!(
            outcome.actions,
            [EditorAction::Command(EditorCommand::SplitClips {
                clips: vec![video_clip, audio_clip],
                at: seconds(2.0),
            })]
        );
        assert_eq!(outcome.refusal, None);
        assert!(!outcome.blocked);
    }
}
