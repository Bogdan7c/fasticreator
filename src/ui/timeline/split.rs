//! Единый план разреза клипа для инструмента, shortcut и контекстного меню.
//!
//! UI может по-разному выбрать `ClipId`, но правила linked-монтажа не зависят от источника
//! ввода. Этот модуль рассчитывает именно документные действия, не меняя ни выделение,
//! ни активный инструмент, ни сам `Project`.

use crate::editor::EditorAction;
#[cfg(test)]
use crate::editor::EditorCommand;
use crate::model::ids::ClipId;
use crate::model::project::{ClipOpError, EditPlan, EditStep, LinkedEdit, Project};
use crate::model::time::Time;
use crate::ui::timeline::gesture::{actions_for_steps, group_command_for_steps};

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

/// Планирует разрез одного клипа или всей его linked-группы в точке playhead.
///
/// При включённой связи все участники должны пройти расчёт до выдачи команды. Поэтому ни
/// shortcut, ни меню не могут разрезать только половину пары, когда второй клип заблокирован.
pub(crate) fn split_clip(document: &Project, clip: ClipId, at: Time, linked: bool) -> SplitOutcome {
    let edit = LinkedEdit::Split { clip, at };
    if linked && document.has_link(clip) {
        return linked_edit(document, edit);
    }
    SplitOutcome {
        actions: actions_for_steps(&[own_step(edit)]),
        refusal: None,
        blocked: false,
    }
}

// Собираем одну групповой команду с участниками связи.
fn linked_edit(document: &Project, edit: LinkedEdit) -> SplitOutcome {
    let own = own_step(edit);
    match document.plan_partner_edits(edit) {
        EditPlan::Steps(partner_steps) => {
            let mut steps = Vec::with_capacity(partner_steps.len() + 1);
            steps.push(own);
            steps.extend(partner_steps);
            SplitOutcome {
                actions: vec![EditorAction::Command(group_command_for_steps(&steps))],
                refusal: None,
                blocked: false,
            }
        }
        EditPlan::Blocked { .. } => SplitOutcome {
            actions: Vec::new(),
            refusal: None,
            blocked: true,
        },
        EditPlan::Refused(error) => SplitOutcome {
            actions: Vec::new(),
            refusal: Some(error),
            blocked: false,
        },
    }
}

// Разрез — единственный публичный сценарий этого модуля, но шаг всё равно типизирован:
// `group_command_for_steps` сохраняет одну запись истории и для одного, и для двух клипов.
fn own_step(edit: LinkedEdit) -> EditStep {
    match edit {
        LinkedEdit::Split { clip, at } => EditStep::Split { clip, at },
        LinkedEdit::Trim { .. } | LinkedEdit::Delete { .. } => {
            unreachable!("planner разреза получает только LinkedEdit::Split")
        }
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

        assert_eq!(outcome.actions.len(), 1);
        assert!(matches!(
            outcome.actions.as_slice(),
            [EditorAction::Command(EditorCommand::Group { .. })]
        ));
        assert_eq!(outcome.refusal, None);
        assert!(!outcome.blocked);
    }
}
