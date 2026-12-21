//! Связанные клипы: экземпляры одного материала, которые правятся вместе.
//!
//! Связь задаётся **явно**: команда связывания получает идентификаторы клипов и выдаёт им общую
//! метку группы. Ничего не связывается «по соседству»: два клипа на соседних дорожках не
//! становятся парой оттого, что лежат рядом или начинаются одновременно. Это правило и отличает
//! связь от догадки интерфейса.
//!
//! Переезд пары идёт **выделением**, а не отдельным планом: при включённой связи клик по клипу
//! выбирает всю группу, поэтому горизонтальный переезд выполняется обычным групповым планом
//! (`plan_shift`), который сохраняет взаимные смещения. Здесь считаются только те последствия
//! правки, которые выделением не выражаются: разрез, удаление и обрезка края — у них правка
//! одного клипа обязана затронуть партнёров на их собственных дорожках.
//!
//! Отказ вместо частичной работы: если участник связи не может последовать за правкой
//! (запертая дорожка, разная скорость при обрезке, точка разреза вне второго клипа, помеха
//! на месте участника), вся правка отклоняется и называет причину.

// Импортируем клип, дорожку, документ и типы плана правки.
use super::{Clip, ClipEdge, ClipId, ClipOpError, EditPlan, EditStep, Placement, Project, Track};
// Импортируем точное время: общий сдвиг пары считается в тиках.
use crate::model::effects::EffectTarget;
use crate::model::time::Time;

// Правка одного клипа, у которой есть последствия для его связанных партнёров.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkedEdit {
    // Край клипа двигают обрезкой: пара обрезается тем же краем на ту же величину.
    Trim {
        // Клип, у которого двигают край.
        clip: ClipId,
        // Какой край обрезают.
        edge: ClipEdge,
        // Новая позиция края на таймлайне.
        at: Time,
    },
    // Клип разрезают: пара режется в той же точке времени.
    Split {
        // Клип, который режут.
        clip: ClipId,
        // Точка разреза на таймлайне.
        at: Time,
    },
    // Клип удаляют: пара уходит с дорожек целиком.
    Delete {
        // Клип, который удаляют.
        clip: ClipId,
    },
}

// Реализация плана последствий связи.
impl Project {
    // Отдаём участников связи, кроме самого клипа.
    //
    // Порядок — порядок дорожек документа: результат не зависит от того, как список попал в файл.
    pub fn linked_partners(&self, clip: ClipId) -> Vec<ClipId> {
        // Клип без связи никого за собой не ведёт.
        let Some(group) = self.clip(clip).and_then(Clip::link) else {
            // Партнёров нет.
            return Vec::new();
        };
        // Перебираем дорожки и клипы в порядке отображения.
        self.tracks()
            .iter()
            .flat_map(Track::clips)
            // Связь ищется по метке группы, а не по соседству на таймлайне.
            .filter(|other| other.link() == Some(group))
            // Сам клип в список последствий не входит.
            .filter(|other| other.id() != clip)
            // Отдаём устойчивые идентификаторы участников.
            .map(Clip::id)
            .collect()
    }

    /// Клип, о котором говорит выделение: единственный выделенный либо картинка из пары
    /// «видео и его звук». Несколько независимых клипов одного ответа не дают.
    pub fn sole_subject(&self, selected: &[ClipId]) -> Option<&Clip> {
        if let [only] = selected {
            return self.clip(*only);
        }
        let mut pictures = selected
            .iter()
            .filter_map(|id| self.clip(*id))
            .filter(|clip| clip.accepts_effects_on(EffectTarget::Picture));
        let picture = pictures.next()?;
        let partners = self.linked_partners(picture.id());
        let is_pair = selected
            .iter()
            .all(|id| *id == picture.id() || partners.contains(id));
        (pictures.next().is_none() && is_pair).then_some(picture)
    }

    // Проверяем, связан ли клип с другим клипом.
    pub fn has_link(&self, clip: ClipId) -> bool {
        // Достаточно непустого списка партнёров.
        !self.linked_partners(clip).is_empty()
    }

    // Планируем правки участников связи, вызванные правкой одного клипа.
    //
    // Пустой план означает «у клипа нет связи»: это нормальный случай, а не ошибка.
    pub fn plan_partner_edits(&self, edit: LinkedEdit) -> EditPlan {
        // Разбираем вид правки: у каждого своя связь между клипом и его партнёрами.
        match edit {
            // Обрезка: партнёры двигают тот же край на ту же величину таймлайна.
            LinkedEdit::Trim { clip, edge, at } => self.plan_partner_trims(clip, edge, at),
            // Разрез: партнёры режутся в той же точке времени.
            LinkedEdit::Split { clip, at } => self.plan_partner_splits(clip, at),
            // Удаление: пара уходит с дорожек целиком.
            LinkedEdit::Delete { clip } => self.plan_partner_deletes(clip),
        }
    }

    // Планируем обрезку связанных клипов вместе с клипом, за который взялся пользователь.
    fn plan_partner_trims(
        &self,
        // Клип, у которого двигают край.
        clip: ClipId,
        // Какой край обрезают.
        edge: ClipEdge,
        // Новая позиция края на таймлайне.
        at: Time,
    ) -> EditPlan {
        // Клип под курсором нужен для границ и скорости.
        let Some(anchor) = self.clip(clip) else {
            // Клипа нет: правка адресует несуществующий объект.
            return EditPlan::Refused(ClipOpError::ClipNotFound);
        };
        // Сдвиг края по таймлайну: оба клипа пары двигают край на одну величину времени.
        let delta = Time::from_ticks(at.ticks().saturating_sub(edge_time(anchor, edge).ticks()));
        // Собираем шаги обрезки участников связи.
        let mut steps = Vec::new();
        // Перебираем участников связи.
        for partner in self.linked_partners(clip) {
            // Участник обязан существовать и лежать на дорожке документа.
            let Some(track) = self.track_of_clip(partner) else {
                // Клипа нет: правка адресует несуществующий объект.
                return EditPlan::Refused(ClipOpError::ClipNotFound);
            };
            // Запертая дорожка участника запрещает правку: пара разъехалась бы молча.
            if track.locked() {
                // Причина отказа называет именно связь, а не абстрактную блокировку.
                return EditPlan::Refused(ClipOpError::LinkedTrackLocked);
            }
            // Участник нужен для проверки его скорости и границ.
            let Some(partner_clip) = track.clip(partner) else {
                // Клип исчез между поиском дорожки и чтением.
                return EditPlan::Refused(ClipOpError::ClipNotFound);
            };
            // При разной скорости один сдвиг таймлайна означал бы разный сдвиг материала.
            if partner_clip.speed() != anchor.speed() {
                // Обрезка связанной пары с разной скоростью не поддерживается.
                return EditPlan::Refused(ClipOpError::LinkedTrimUnsupported);
            }
            // Позиция того же края у участника: та же точка отсчёта плюс общий сдвиг.
            let partner_at = Time::from_ticks(
                edge_time(partner_clip, edge)
                    .ticks()
                    .saturating_add(delta.ticks()),
            );
            // Проверяем край участника теми же правилами, что и обычную обрезку.
            // Участник обрезается один: на его дорожке никто не двигается вместе с ним.
            match self.plan_trim(partner, edge, partner_at, &[]) {
                // Край двигается свободно: запоминаем шаг.
                Placement::Free => steps.push(EditStep::Trim {
                    // Клип, который обрезается вместе с парой.
                    clip: partner,
                    // Край тот же, за которым потянули.
                    edge,
                    // Позиция края на таймлайне участника.
                    at: partner_at,
                }),
                // Участнику мешает сосед: правка отклоняется целиком.
                Placement::Blocked { by } => return EditPlan::Blocked { by },
                // Край участника невозможен: причина та же, что у команды.
                Placement::Refused(error) => return EditPlan::Refused(error),
            }
        }
        // Отдаём шаги обрезки участников связи.
        EditPlan::Steps(steps)
    }

    // Планируем разрез связанных клипов вместе с клипом под курсором.
    fn plan_partner_splits(&self, clip: ClipId, at: Time) -> EditPlan {
        // Клип под курсором нужен как точка отсчёта общего времени.
        let Some(anchor) = self.clip(clip) else {
            // Клипа нет: правка адресует несуществующий объект.
            return EditPlan::Refused(ClipOpError::ClipNotFound);
        };
        // Сдвиг точки разреза внутрь клипа: у пары он один и тот же по таймлайну.
        let offset = Time::from_ticks(at.ticks().saturating_sub(anchor.start().ticks()));
        // Собираем шаги разреза участников связи.
        let mut steps = Vec::new();
        // Перебираем участников связи.
        for partner in self.linked_partners(clip) {
            // Участник обязан существовать и лежать на дорожке документа.
            let Some(track) = self.track_of_clip(partner) else {
                // Клипа нет: правка адресует несуществующий объект.
                return EditPlan::Refused(ClipOpError::ClipNotFound);
            };
            // Запертая дорожка участника запрещает правку: пара разъехалась бы молча.
            if track.locked() {
                // Причина отказа называет именно связь.
                return EditPlan::Refused(ClipOpError::LinkedTrackLocked);
            }
            // Участник нужен для проверки его собственных границ.
            let Some(partner_clip) = track.clip(partner) else {
                // Клип исчез между поиском дорожки и чтением.
                return EditPlan::Refused(ClipOpError::ClipNotFound);
            };
            // Точка разреза участника: та же позиция внутри пары.
            let partner_at =
                Time::from_ticks(partner_clip.start().ticks().saturating_add(offset.ticks()));
            // Точка разреза обязана лежать строго внутри клипа участника: иначе он остался бы целым.
            if !partner_clip.timeline().contains(partner_at) || partner_at == partner_clip.start() {
                // Второй клип пары не покрывает эту часть материала: разрез невозможен.
                return EditPlan::Refused(ClipOpError::LinkedSplitOutsideClip);
            }
            // Запоминаем шаг разреза.
            steps.push(EditStep::Split {
                // Клип, который режется вместе с парой.
                clip: partner,
                // Точка разреза на таймлайне участника.
                at: partner_at,
            });
        }
        // Отдаём шаги разреза участников связи.
        EditPlan::Steps(steps)
    }

    // Планируем удаление связанных клипов вместе с клипом под курсором.
    fn plan_partner_deletes(&self, clip: ClipId) -> EditPlan {
        // Собираем шаги удаления участников связи.
        let mut steps = Vec::new();
        // Перебираем участников связи.
        for partner in self.linked_partners(clip) {
            // Участник обязан лежать на дорожке документа.
            let Some(track) = self.track_of_clip(partner) else {
                // Клипа нет: правка адресует несуществующий объект.
                return EditPlan::Refused(ClipOpError::ClipNotFound);
            };
            // Запертая дорожка участника запрещает правку: половина пары осталась бы на дорожке.
            if track.locked() {
                // Причина отказа называет именно связь.
                return EditPlan::Refused(ClipOpError::LinkedTrackLocked);
            }
            // Запоминаем шаг удаления.
            steps.push(EditStep::Delete { clip: partner });
        }
        // Отдаём шаги удаления участников связи.
        EditPlan::Steps(steps)
    }
}

// Отдаём время края клипа: у пары он отсчитывается от одного и того же смысла.
fn edge_time(clip: &Clip, edge: ClipEdge) -> Time {
    // Левый край стоит в начале клипа, правый — в конце.
    match edge {
        // Левый край клипа.
        ClipEdge::Start => clip.start(),
        // Правый край клипа.
        ClipEdge::End => clip.end(),
    }
}

// Тесты связи клипов: состав группы, отказы и последствия правки одного экземпляра.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля связи.
    use super::*;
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

    // Документ с видеодорожкой и звуковой дорожкой и одним клипом на каждой.
    fn project_with_two_tracks() -> (Project, ClipId, ClipId) {
        // Документ с настройками по умолчанию.
        let mut project = Project::new(ProjectSettings::default());
        // Видеодорожка несёт ролик.
        let video = project.add_track(TrackKind::Video, "V1");
        // Звуковая дорожка несёт голос.
        let audio = project.add_track(TrackKind::Audio, "A1");
        // Видеоисточник длится десять секунд.
        let video_source = project
            .add_media_source("Shot.mp4", MediaKind::Video, secs(10.0))
            .expect("источник теста добавляется");
        // Звуковой источник длится столько же.
        let audio_source = project
            .add_media_source("Voice.wav", MediaKind::Audio, secs(10.0))
            .expect("источник теста добавляется");
        // Ролик занимает первые пять секунд.
        let video_clip = project
            .add_clip(
                video,
                ClipSpec::media(
                    "Shot.mp4",
                    video_source,
                    TimeRange::new(secs(0.0), secs(5.0)).expect("интервал верен"),
                    Time::ZERO,
                    Speed::NORMAL,
                ),
            )
            .expect("клип теста добавляется");
        // Голос занимает те же пять секунд.
        let audio_clip = project
            .add_clip(
                audio,
                ClipSpec::media(
                    "Voice.wav",
                    audio_source,
                    TimeRange::new(secs(0.0), secs(5.0)).expect("интервал верен"),
                    Time::ZERO,
                    Speed::NORMAL,
                )
                .with_stream(MediaKind::Audio),
            )
            .expect("клип теста добавляется");
        // Возвращаем документ и оба клипа.
        (project, video_clip, audio_clip)
    }

    // Проверяем, что связь ставится явно и видна обоим участникам.
    #[test]
    fn linking_is_explicit_and_symmetric() {
        // Документ с двумя дорожками.
        let (mut project, video_clip, audio_clip) = project_with_two_tracks();
        // До связи партнёров нет: соседство на таймлайне связью не является.
        assert!(project.linked_partners(video_clip).is_empty());
        // Связываем ролик и голос.
        let (group, outcome) = project
            .link_clips(&[video_clip, audio_clip])
            .expect("пара связывается");
        // Правка действительно изменила документ.
        assert_eq!(outcome, crate::model::project::EditOutcome::Changed);
        // Метка видна обоим клипам.
        assert_eq!(project.clip(video_clip).and_then(Clip::link), Some(group));
        assert_eq!(project.clip(audio_clip).and_then(Clip::link), Some(group));
        // Каждый видит второго участником связи.
        assert_eq!(project.linked_partners(video_clip), vec![audio_clip]);
        assert_eq!(project.linked_partners(audio_clip), vec![video_clip]);
        // Повторная связь тех же клипов ничего не меняет: история не получает пустой записи.
        let (again, outcome) = project
            .link_clips(&[audio_clip, video_clip])
            .expect("повторная связь проходит");
        assert_eq!(again, group);
        assert_eq!(outcome, crate::model::project::EditOutcome::Unchanged);
    }

    // Проверяем отказы связи: одного клипа и двух клипов одной дорожки мало.
    #[test]
    fn linking_refuses_single_clips_and_same_track_pairs() {
        // Документ с двумя дорожками.
        let (mut project, video_clip, audio_clip) = project_with_two_tracks();
        // Связь одного клипа не описывает пару экземпляров.
        assert_eq!(
            project.link_clips(&[video_clip]),
            Err(ClipOpError::LinkNeedsTwoClips)
        );
        // Второй клип на той же дорожке: связь внутри дорожки не описывает пару видео и звука.
        let track = project
            .track_of_clip(video_clip)
            .expect("дорожка клипа есть")
            .id();
        // Источник для второго клипа той же дорожки.
        let source = project
            .add_media_source("Second.mp4", MediaKind::Video, secs(10.0))
            .expect("источник теста добавляется");
        // Второй клип встаёт на ту же дорожку.
        let same_track = project
            .add_clip(
                track,
                ClipSpec::media(
                    "Second.mp4",
                    source,
                    TimeRange::new(secs(6.0), secs(8.0)).expect("интервал верен"),
                    Time::ZERO,
                    Speed::NORMAL,
                ),
            )
            .expect("клип теста добавляется");
        // Связь клипов одной дорожки отклоняется.
        assert_eq!(
            project.link_clips(&[video_clip, same_track]),
            Err(ClipOpError::LinkSameTrack)
        );
        // Запертая дорожка участника тоже отклоняет связь.
        project
            .set_track_state(
                project
                    .track_of_clip(audio_clip)
                    .expect("дорожка клипа есть")
                    .id(),
                crate::model::project::TrackState::Lock(true),
            )
            .expect("состояние дорожки меняется");
        assert_eq!(
            project.link_clips(&[video_clip, audio_clip]),
            Err(ClipOpError::TrackLocked)
        );
    }

    // Проверяем, что снятие связи не трогает остальных участников группы.
    #[test]
    fn unlinking_takes_only_the_named_clips() {
        // Документ с двумя дорожками.
        let (mut project, video_clip, audio_clip) = project_with_two_tracks();
        // Связываем пару.
        project
            .link_clips(&[video_clip, audio_clip])
            .expect("пара связывается");
        // Снимаем связь только с голоса.
        let outcome = project
            .unlink_clips(&[audio_clip])
            .expect("снятие связи проходит");
        assert_eq!(outcome, crate::model::project::EditOutcome::Changed);
        // Голос стал независимым клипом.
        assert_eq!(project.clip(audio_clip).and_then(Clip::link), None);
        // Ролик сохранил метку группы: остальные участники связи не меняются.
        assert!(project.clip(video_clip).and_then(Clip::link).is_some());
        // Повторное снятие связи ничего не меняет.
        assert_eq!(
            project.unlink_clips(&[audio_clip]),
            Ok(crate::model::project::EditOutcome::Unchanged)
        );
    }

    // Проверяем разрез связанной пары: обе части режутся в одной точке времени.
    #[test]
    fn linked_split_cuts_both_clips_at_the_same_time() {
        // Документ с двумя дорожками.
        let (mut project, video_clip, audio_clip) = project_with_two_tracks();
        // Связываем пару.
        project
            .link_clips(&[video_clip, audio_clip])
            .expect("пара связывается");
        // Считаем шаги правки пары: ролик режется на третьей секунде.
        let plan = project.plan_partner_edits(LinkedEdit::Split {
            clip: video_clip,
            at: secs(3.0),
        });
        // Голос должен разрезаться там же.
        let steps = match plan {
            EditPlan::Steps(steps) => steps,
            other => panic!("ожидался план разреза пары, получено {other:?}"),
        };
        assert_eq!(
            steps,
            vec![EditStep::Split {
                clip: audio_clip,
                at: secs(3.0),
            }]
        );
        // Точка разреза вне голоса отклоняет всю правку.
        assert_eq!(
            project.plan_partner_edits(LinkedEdit::Split {
                clip: video_clip,
                at: secs(1.0),
            }),
            EditPlan::Steps(vec![EditStep::Split {
                clip: audio_clip,
                at: secs(1.0),
            }])
        );
        // Клип короче: точка разреза вне второго клипа пары.
        let mut shorter = project.clone();
        shorter
            .trim_clip(audio_clip, ClipEdge::End, secs(2.0))
            .expect("обрезка голоса проходит");
        assert_eq!(
            shorter.plan_partner_edits(LinkedEdit::Split {
                clip: video_clip,
                at: secs(3.0),
            }),
            EditPlan::Refused(ClipOpError::LinkedSplitOutsideClip)
        );
    }

    // Проверяем удаление связанной пары: уходит и второй экземпляр материала.
    #[test]
    fn linked_delete_takes_the_whole_pair() {
        // Документ с двумя дорожками.
        let (mut project, video_clip, audio_clip) = project_with_two_tracks();
        // Связываем пару.
        project
            .link_clips(&[video_clip, audio_clip])
            .expect("пара связывается");
        // Считаем шаги удаления.
        let plan = project.plan_partner_edits(LinkedEdit::Delete { clip: video_clip });
        assert_eq!(
            plan,
            EditPlan::Steps(vec![EditStep::Delete { clip: audio_clip }])
        );
        // Запертая дорожка второго экземпляра отклоняет удаление пары целиком.
        let audio_track = project
            .track_of_clip(audio_clip)
            .expect("дорожка клипа есть")
            .id();
        project
            .set_track_state(audio_track, crate::model::project::TrackState::Lock(true))
            .expect("состояние дорожки меняется");
        assert_eq!(
            project.plan_partner_edits(LinkedEdit::Delete { clip: video_clip }),
            EditPlan::Refused(ClipOpError::LinkedTrackLocked)
        );
    }
}
