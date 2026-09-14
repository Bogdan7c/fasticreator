//! Удаление клипа: связанная пара и магнит главной дорожки.
//!
//! Удаление — единственная правка, которая всегда меняет состав таймлайна, поэтому у неё
//! два последствия: связанный клип уходит с дорожки целиком, а хвост главной дорожки закрывает
//! образовавшуюся дыру. Оба последствия описываются одним планом и уходят **одной группой**:
//! документ применяет её целиком или не применяет вовсе.
//!
//! Если хотя бы одно последствие невозможно (участник связи на запертой дорожке, хвост не
//! помещается), удаление отклоняется и называет причину. Молча удалить половину пары нельзя:
//! пользователь не увидел бы, что произошло.

// Импортируем действия интерфейса: команды уходят владельцу документа.
use crate::editor::{EditorAction, EditorCommand};
// Импортируем причину отказа модели: её объясняют словами.
use crate::model::project::ClipOpError;
// Импортируем план правки, его шаги, правку связи и правку главной дорожки.
use crate::model::project::{EditPlan, EditStep, LinkPolicy, LinkedEdit, RippleEdit, RipplePlan};
// Импортируем документ: по нему считаются последствия удаления.
use crate::model::project::Project;
// Импортируем устойчивый идентификатор клипа.
use crate::model::ids::ClipId;
// Импортируем режимы монтажа: магнит включается кнопкой тулбара.
use crate::ui::timeline::gesture::EditModes;
// Импортируем перевод шагов плана в одну команду группы.
use crate::ui::timeline::gesture::group_command_for_steps;
// Импортируем намерения панели таймлайна.
use crate::ui::timeline::TimelineAction;

// Итог планирования удаления: что отправить и что сказать пользователю.
#[derive(Debug, Clone, PartialEq)]
pub struct DeleteOutcome {
    // Намерения панели: пусто, если удаление отклонено.
    pub actions: Vec<TimelineAction>,
    // Причина отказа модели: её объясняют словами.
    pub refusal: Option<ClipOpError>,
    // Удаление отклонено занятым местом, а не моделью.
    pub blocked: bool,
}

// Планируем удаление клипа вместе с его последствиями.
pub fn delete_clip(
    // Документ: по нему считаются хвост дорожки и связанная пара.
    document: &Project,
    // Клип, который удаляют.
    clip: ClipId,
    // Режимы монтажа: магнит главной дорожки и связь клипов.
    modes: EditModes,
) -> DeleteOutcome {
    // Магнит главной дорожки: хвост закрывает дыру от удалённого клипа.
    let magnet = if modes.magnet {
        // Спрашиваем магнит: он сам скажет, относится ли правка к нему.
        document.ripple_plan(
            // Магнит закрывает дыру от удалённого клипа.
            RippleEdit::Delete { clip },
            // Политика связи: выключенная связь оставляет партнёров хвоста на месте.
            LinkPolicy::of(modes.linked),
        )
    } else {
        // Магнит выключен: хвост дорожки остаётся на месте.
        RipplePlan::NotApplicable
    };
    // Разбираем ответ магнита.
    let plan = match magnet {
        // Магнит взял правку: план состоит из шагов.
        RipplePlan::Applied(plan) => plan,
        // Магнит не про эту правку: удаляется только сам клип.
        RipplePlan::NotApplicable => EditPlan::Steps(vec![EditStep::Delete {
            // Клип, который удаляют.
            clip,
        }]),
    };
    // Разбираем план магнита: он может отказать целиком.
    let mut steps = match plan {
        // Место занято: удаление с магнитом невозможно.
        EditPlan::Blocked { .. } => {
            // Отдаём отказ по месту.
            return DeleteOutcome {
                // Команд не будет.
                actions: Vec::new(),
                // Причина — место, а не модель.
                refusal: None,
                // Пользователю скажем словами про конфликт.
                blocked: true,
            };
        }
        // Правка невозможна: причина та же, что у команды.
        EditPlan::Refused(error) => {
            // Отдаём причину отказа.
            return DeleteOutcome {
                // Команд не будет.
                actions: Vec::new(),
                // Причину объяснят словами.
                refusal: Some(error),
                // Модель отказала по своей причине.
                blocked: false,
            };
        }
        // Шаги магнита посчитаны.
        EditPlan::Steps(steps) => steps,
    };
    // Связанная пара удаляется вместе с клипом: половина пары не должна остаться на дорожке.
    if modes.linked {
        // Считаем последствия удаления для участников связи.
        match document.plan_partner_edits(LinkedEdit::Delete { clip }) {
            // Участник связи не может уйти: вся правка отклоняется.
            EditPlan::Blocked { .. } => {
                // Отдаём отказ по месту.
                return DeleteOutcome {
                    // Команд не будет.
                    actions: Vec::new(),
                    // Причина — место, а не модель.
                    refusal: None,
                    // Пользователю скажем словами про конфликт.
                    blocked: true,
                };
            }
            // Участник связи отказал по причине модели.
            EditPlan::Refused(error) => {
                // Отдаём причину отказа.
                return DeleteOutcome {
                    // Команд не будет.
                    actions: Vec::new(),
                    // Причину объяснят словами.
                    refusal: Some(error),
                    // Модель отказала по своей причине.
                    blocked: false,
                };
            }
            // Шаги участников связи идут после удаления самого клипа.
            EditPlan::Steps(partner_steps) => steps.extend(partner_steps),
        }
    }
    // Отдаём команды: шаги плана уходят одним действием.
    DeleteOutcome {
        // Шаги переводится в команды документа.
        actions: vec![TimelineAction::Document(EditorAction::Command(
            commands_of(&steps),
        ))],
        // Объяснять нечего: удаление прошло.
        refusal: None,
        // Место не помешало.
        blocked: false,
    }
}

// Переводим шаги плана в команду группы.
//
// Группа команд применяется документом целиком: удаление клипа, хвост дорожки и уход связанной
// пары — это одна правка пользователя, поэтому и запись истории будет одна.
fn commands_of(steps: &[EditStep]) -> EditorCommand {
    // Один шаг остаётся своей командой, несколько собираются в группу.
    group_command_for_steps(steps)
}

// Тесты плана удаления: связь и магнит собираются в одну группy команд.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля удаления.
    use super::*;
    // Импортируем точное время: интервалы теста задаются в секундах.
    use crate::model::time::Time;
    // Импортируем описание клипа и скорость: документ теста собирается настоящими командами.
    use crate::model::media::MediaKind;
    use crate::model::project::{ClipSpec, Speed, TrackKind};
    use crate::model::settings::ProjectSettings;
    use crate::model::time::TimeRange;

    // Секунды теста в точное время документа.
    fn secs(value: f64) -> Time {
        // Ошибка перевода означает ошибку теста.
        Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
    }

    // Документ с двумя связанными парами: ролики на главной дорожке, голоса на звуковой.
    fn two_linked_pairs() -> (Project, Vec<ClipId>, Vec<ClipId>) {
        // Документ с настройками по умолчанию.
        let mut project = Project::new(ProjectSettings::default());
        // Видеодорожка становится главной: на ней два ролика.
        let video = project.add_track(TrackKind::Video, "V1");
        // Звуковая дорожка несёт голоса.
        let audio = project.add_track(TrackKind::Audio, "A1");
        // Материалы длятся дольше проекта.
        let video_source = project
            .add_media_source("Shot.mp4", MediaKind::Video, secs(30.0))
            .expect("источник теста добавляется");
        // Звуковой материал.
        let audio_source = project
            .add_media_source("Voice.wav", MediaKind::Audio, secs(30.0))
            .expect("источник теста добавляется");
        // Собираем две пары по две секунды.
        let mut videos = Vec::new();
        let mut voices = Vec::new();
        for index in 0..2 {
            // Начало пары на таймлайне.
            let start = index as f64 * 2.0;
            // Интервал пары: две секунды.
            let span = TimeRange::new(secs(start), secs(start + 2.0)).expect("интервал верен");
            // Ролик на главной дорожке.
            videos.push(
                project
                    .add_clip(
                        video,
                        ClipSpec::media("Shot.mp4", video_source, span, Time::ZERO, Speed::NORMAL),
                    )
                    .expect("клип теста добавляется"),
            );
            // Голос под роликом.
            voices.push(
                project
                    .add_clip(
                        audio,
                        ClipSpec::media("Voice.wav", audio_source, span, Time::ZERO, Speed::NORMAL)
                            .with_stream(MediaKind::Audio),
                    )
                    .expect("клип теста добавляется"),
            );
            // Связываем пару явной командой.
            project
                .link_clips(&[videos[index], voices[index]])
                .expect("пара связывается");
        }
        // Возвращаем документ и обе пары.
        (project, videos, voices)
    }

    // Режимы теста: магнит и связь включаются по надобности.
    fn modes(magnet: bool, linked: bool) -> EditModes {
        // Собираем режимы кадра.
        EditModes {
            // Прилипание на удаление не влияет.
            snapping: false,
            // Магнит решает, поедет ли хвост дорожки.
            magnet,
            // Связь решает, уйдёт ли второй клип пары.
            linked,
            // Порог прилипания не участвует.
            snap_threshold_px: 0.0,
        }
    }

    // Разбираем команды плана: группа частей или одна команда.
    fn commands(outcome: &DeleteOutcome) -> Vec<EditorCommand> {
        // Берём единственное намерение плана.
        match outcome.actions.first() {
            // Группа команд несёт все шаги правки.
            Some(TimelineAction::Document(EditorAction::Command(EditorCommand::Group(parts)))) => {
                parts.clone()
            }
            // Одиночная команда — это шаг без группы.
            Some(TimelineAction::Document(EditorAction::Command(only))) => vec![only.clone()],
            // Плана нет: команд тоже нет.
            _ => Vec::new(),
        }
    }

    // Проверяем, что удаление с магнитом и связью увозит хвост вместе с его партнёрами.
    #[test]
    fn delete_moves_the_tail_together_with_its_linked_partners() {
        // Документ с двумя связанными парами.
        let (project, videos, voices) = two_linked_pairs();
        // Удаляем первый ролик: связь и магнит включены.
        let outcome = delete_clip(&project, videos[0], modes(true, true));
        // Объяснять нечего: правка посчитана.
        assert!(outcome.refusal.is_none() && !outcome.blocked);
        // Разбираем команды плана.
        let commands = commands(&outcome);
        // Удаляются оба клипа пары: и ролик, и его голос.
        assert!(commands.contains(&EditorCommand::DeleteClip { clip: videos[0] }));
        assert!(commands.contains(&EditorCommand::DeleteClip { clip: voices[0] }));
        // Хвост закрывает дыру вместе со своим голосом: пара не расходится по времени.
        let video_track = project
            .track_of_clip(videos[1])
            .map(|track| track.id())
            .expect("дорожка ролика есть");
        let audio_track = project
            .track_of_clip(voices[1])
            .map(|track| track.id())
            .expect("дорожка голоса есть");
        assert!(
            commands.contains(&EditorCommand::MoveClip {
                clip: videos[1],
                to_track: video_track,
                start: secs(0.0),
            }),
            "ролик хвоста не поехал на освободившееся место: {commands:?}"
        );
        assert!(
            commands.contains(&EditorCommand::MoveClip {
                clip: voices[1],
                to_track: audio_track,
                start: secs(0.0),
            }),
            "голос хвоста разошёлся со своим роликом: {commands:?}"
        );
    }

    // Проверяем, что без магнита хвост остаётся на месте, а связь всё равно уходит парой.
    #[test]
    fn delete_without_the_magnet_only_takes_the_pair() {
        // Документ с двумя связанными парами.
        let (project, videos, voices) = two_linked_pairs();
        // Удаляем первый ролик: магнит выключен, связь включена.
        let outcome = delete_clip(&project, videos[0], modes(false, true));
        // Разбираем команды плана.
        let commands = commands(&outcome);
        // Уходят оба клипа пары.
        assert!(commands.contains(&EditorCommand::DeleteClip { clip: videos[0] }));
        assert!(commands.contains(&EditorCommand::DeleteClip { clip: voices[0] }));
        // Хвост никто не двигает: без магнита соседи остаются на месте.
        assert!(
            !commands
                .iter()
                .any(|command| matches!(command, EditorCommand::MoveClip { .. })),
            "без магнита хвост поехал: {commands:?}"
        );
    }
}
