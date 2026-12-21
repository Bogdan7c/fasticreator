//! Фрагмент копирования клипов и его атомарная вставка.
//!
//! Буфер хранит модельные копии, а не ссылки на UI или исходные `ClipId`. Поэтому правый клик
//! может пережить удаление исходного клипа, а вставка всё равно создаёт самостоятельные объекты.

use std::collections::BTreeMap;

use crate::model::ids::{ClipId, LinkGroupId, TrackId};
use crate::model::time::{Time, TimeRange};

use super::{Clip, ClipOpError, EditOutcome, Project};
use crate::model::effects::EffectTarget;

/// Независимый фрагмент таймлайна, доступный только через API `Project`.
///
/// Поля закрыты намеренно: внешний слой не может подменить ID или приклеить клип к чужой
/// дорожке. Только владелец документа создаёт фрагмент и вставляет его обратно.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipClipboard {
    /// Самое раннее время копии: вставка выравнивает его по указанной позиции playhead.
    anchor: Time,
    /// Копии клипов вместе с исходными дорожками; порядок стабилен по запросу пользователя.
    clips: Vec<CopiedClip>,
}

#[derive(Debug, Clone, PartialEq)]
struct CopiedClip {
    /// Дорожка, на которую фрагмент возвращается при paste в этом же документе.
    track: TrackId,
    /// Полный снимок клипа без права UI менять его поля.
    clip: Clip,
}

impl Project {
    /// Снимает полный фрагмент выделенных клипов для Copy/Duplicate.
    pub fn copy_clip_fragment(&self, clips: &[ClipId]) -> Result<ClipClipboard, ClipOpError> {
        if clips.is_empty() {
            return Err(ClipOpError::ClipboardEmpty);
        }

        let mut copied = Vec::with_capacity(clips.len());
        for clip_id in clips {
            let Some(track) = self.track_of_clip(*clip_id) else {
                return Err(ClipOpError::ClipNotFound);
            };
            let clip = track.clip(*clip_id).ok_or(ClipOpError::ClipNotFound)?;
            copied.push(CopiedClip {
                track: track.id(),
                clip: clip.clone(),
            });
        }

        let anchor = copied
            .iter()
            .map(|copied| copied.clip.start())
            .min()
            .expect("непустой clipboard обязан иметь начало");
        Ok(ClipClipboard {
            anchor,
            clips: copied,
        })
    }

    /// Вставляет фрагмент атомарно и возвращает только что выданные ID клипов.
    ///
    /// Каждая копия получает новый ID, effect instances получают новые локальные IDs, а старая
    /// link-группа становится новой только если в clipboard есть минимум два её участника.
    /// Так вставленный фрагмент сохраняет внутреннюю связь, но не связывается со своим источником.
    pub fn paste_clip_fragment(
        &mut self,
        fragment: &ClipClipboard,
        at: Time,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        if fragment.clips.is_empty() {
            return Err(ClipOpError::ClipboardEmpty);
        }
        if at.is_negative() {
            return Err(ClipOpError::NegativeTimelineStart);
        }

        // Стадия защищает документ от частичной вставки, если одна дорожка заперта или занята.
        let mut staged = self.clone();
        let pasted = staged.paste_fragment_staged(fragment, at)?;
        *self = staged;
        Ok(pasted)
    }

    /// Делает клипы похожими на скопированный: вид, ключевые кадры, эффекты и стиль текста.
    ///
    /// Картинка перенимает у картинки, звук — у звука. Содержимое, время и скорость не меняются.
    pub fn paste_clip_attributes(
        &mut self,
        fragment: &ClipClipboard,
        clips: &[ClipId],
    ) -> Result<EditOutcome, ClipOpError> {
        let mut outcome = EditOutcome::Unchanged;
        for clip_id in clips {
            let track = self
                .track_of_clip(*clip_id)
                .ok_or(ClipOpError::ClipNotFound)?;
            let target = track.clip(*clip_id).ok_or(ClipOpError::ClipNotFound)?;
            let Some(sample) = fragment
                .clips
                .iter()
                .map(|copied| &copied.clip)
                .find(|sample| {
                    [EffectTarget::Picture, EffectTarget::Sound]
                        .iter()
                        .all(|part| {
                            sample.accepts_effects_on(*part) == target.accepts_effects_on(*part)
                        })
                })
            else {
                continue;
            };
            if track.locked() {
                return Err(ClipOpError::TrackLocked);
            }
            let effects = sample.effects.with_fresh_ids(&mut self.ids);
            let target = self
                .tracks
                .iter_mut()
                .flat_map(|track| &mut track.clips)
                .find(|clip| clip.id == *clip_id)
                .ok_or(ClipOpError::ClipNotFound)?;
            target.style = sample.style.clone();
            target.keyframes = sample.keyframes.clone();
            if target.duration() < sample.duration() {
                target
                    .keyframes
                    .trim_end(target.timeline.duration(), &sample.style);
            }
            target.effects = effects;
            if let (Some(own), Some(copied)) =
                (&mut target.text_presentation, &sample.text_presentation)
            {
                *own = *copied;
            }
            outcome = EditOutcome::Changed;
        }
        Ok(outcome)
    }

    fn paste_fragment_staged(
        &mut self,
        fragment: &ClipClipboard,
        at: Time,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        let mut group_members = BTreeMap::<LinkGroupId, usize>::new();
        for copied in &fragment.clips {
            if let Some(group) = copied.clip.link() {
                *group_members.entry(group).or_default() += 1;
            }
        }

        let mut group_remap = BTreeMap::<LinkGroupId, LinkGroupId>::new();
        let mut pasted = Vec::with_capacity(fragment.clips.len());
        for copied in &fragment.clips {
            let offset = copied
                .clip
                .start()
                .checked_sub(fragment.anchor)
                .expect("clipboard anchor не может быть позже собственного клипа");
            let start = at
                .checked_add(offset)
                .map_err(|_| ClipOpError::TimelineOutOfRange)?;
            let end = start
                .checked_add(copied.clip.duration())
                .map_err(|_| ClipOpError::TimelineOutOfRange)?;

            let mut duplicated = copied.clip.clone();
            duplicated.id = self.ids.clip();
            duplicated.timeline = TimeRange::new(start, end).expect(
                "проверенные неотрицательные границы clipboard обязаны образовать диапазон",
            );
            duplicated.effects = duplicated.effects.with_fresh_ids(&mut self.ids);
            duplicated.link = match copied.clip.link() {
                Some(group) if group_members.get(&group).copied().unwrap_or_default() > 1 => {
                    Some(*group_remap.entry(group).or_insert_with(|| self.ids.group()))
                }
                // Скопированный без партнёра клип не должен продолжать связь с исходным проектом.
                Some(_) | None => None,
            };

            // Проверка размещения идентична обычной интерактивной вставке на главную дорожку.
            match self.plan_insert(
                copied.track,
                self.media_kind_of(&duplicated)?,
                duplicated.start(),
                duplicated.duration(),
            ) {
                super::placement::Placement::Free => {}
                super::placement::Placement::Blocked { by } => {
                    return Err(ClipOpError::SpotTaken { by });
                }
                super::placement::Placement::Refused(error) => return Err(error),
            }
            let pasted_id = self.insert_prepared_clip(copied.track, duplicated)?;
            pasted.push(pasted_id);
        }
        Ok(pasted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::media::MediaKind;
    use crate::model::project::{ClipSpec, Project, Speed, TrackKind};
    use crate::model::settings::ProjectSettings;

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).expect("тестовое время представимо")
    }

    fn range(start: f64, end: f64) -> TimeRange {
        TimeRange::new(seconds(start), seconds(end)).expect("тестовый диапазон корректен")
    }

    #[test]
    fn paste_generates_new_ids_and_remaps_only_internal_link_group() {
        let mut project = Project::new(ProjectSettings::default());
        let video_track = project.add_track(TrackKind::Video, "V1");
        let audio_track = project.add_track(TrackKind::Audio, "A1");
        let video = project
            .add_media_source("picture.mp4", MediaKind::Video, seconds(30.0))
            .expect("источник видео добавляется");
        let audio = project
            .add_media_source("voice.wav", MediaKind::Audio, seconds(30.0))
            .expect("источник звука добавляется");
        let video_clip = project
            .add_clip(
                video_track,
                ClipSpec::media(
                    "picture.mp4",
                    video,
                    range(1.0, 3.0),
                    Time::ZERO,
                    Speed::NORMAL,
                ),
            )
            .expect("видеоклип добавляется");
        let audio_clip = project
            .add_clip(
                audio_track,
                ClipSpec::media(
                    "voice.wav",
                    audio,
                    range(1.0, 3.0),
                    Time::ZERO,
                    Speed::NORMAL,
                )
                // Клип обязан явно выбрать существующий звуковой поток источника.
                .with_stream(MediaKind::Audio),
            )
            .expect("аудиоклип добавляется");
        project
            .link_clips(&[video_clip, audio_clip])
            .expect("пара связывается");
        let original_group = project.clip(video_clip).unwrap().link().unwrap();

        let fragment = project
            .copy_clip_fragment(&[video_clip, audio_clip])
            .expect("фрагмент копируется");
        let pasted = project
            .paste_clip_fragment(&fragment, seconds(8.0))
            .expect("фрагмент вставляется");

        assert_eq!(pasted.len(), 2);
        assert_ne!(pasted[0], video_clip);
        assert_ne!(pasted[1], audio_clip);
        let video_copy = project.clip(pasted[0]).unwrap();
        let audio_copy = project.clip(pasted[1]).unwrap();
        let copied_group = video_copy.link().expect("внутренняя связь перенесена");
        assert_eq!(audio_copy.link(), Some(copied_group));
        assert_ne!(copied_group, original_group);
        assert_eq!(video_copy.start(), seconds(8.0));
        assert_eq!(audio_copy.start(), seconds(8.0));
    }

    #[test]
    fn paste_is_atomic_when_destination_track_is_locked() {
        let mut project = Project::new(ProjectSettings::default());
        let track = project.add_track(TrackKind::Video, "V1");
        let source = project
            .add_media_source("picture.mp4", MediaKind::Video, seconds(30.0))
            .expect("источник добавляется");
        let clip = project
            .add_clip(
                track,
                ClipSpec::media(
                    "picture.mp4",
                    source,
                    range(1.0, 3.0),
                    Time::ZERO,
                    Speed::NORMAL,
                ),
            )
            .expect("клип добавляется");
        let fragment = project.copy_clip_fragment(&[clip]).unwrap();
        project
            .set_track_state(track, super::super::TrackState::Lock(true))
            .expect("дорожка блокируется");
        let before = project.clone();

        assert_eq!(
            project.paste_clip_fragment(&fragment, seconds(8.0)),
            Err(ClipOpError::TrackLocked)
        );
        assert_eq!(project, before);
    }
}
