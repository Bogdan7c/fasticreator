//! Фрагмент копирования клипов и его атомарная вставка.
//!
//! Буфер хранит модельные копии, а не ссылки на UI или исходные `ClipId`. Поэтому правый клик
//! может пережить удаление исходного клипа, а вставка всё равно создаёт самостоятельные объекты.

use std::collections::BTreeMap;

use crate::model::band::{Band, CopiedMusic};
use crate::model::creative::{EffectKind, Transition};
use crate::model::ids::{ClipId, LinkGroupId, TrackId};
use crate::model::settings::ProjectSettings;
use crate::model::time::{Time, TimeRange};

use super::restore::{FragmentRestore, RestoreError, TransitionRestore};
use super::{Clip, ClipOpError, EditOutcome, LinkPolicy, MediaPlace, Project};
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
    /// Переходы, все клипы которых попали в копию.
    transitions: Vec<Transition>,
    /// Инструменты и ноты скопированных клипов: оригинал могли уже убрать.
    band: Band,
}

#[derive(Debug, Clone, PartialEq)]
struct CopiedClip {
    /// Дорожка, на которую фрагмент возвращается при paste в этом же документе.
    track: TrackId,
    /// Лежал на главной дорожке: в другом монтаже он встанет на его главную.
    from_main: bool,
    /// Полный снимок клипа без права UI менять его поля.
    clip: Clip,
}

/// Клип куска, каким его видно снаружи.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Copied<'a> {
    pub track: TrackId,
    pub from_main: bool,
    pub clip: &'a Clip,
}

impl ClipClipboard {
    /// У кого из скопированных клип `target` перенимает атрибуты: картинка у картинки, звук у звука.
    pub(super) fn sample_for(&self, target: &Clip) -> Option<&Clip> {
        let parts = [EffectTarget::Picture, EffectTarget::Sound];
        let mut samples = self.clips.iter().map(|copied| &copied.clip);
        samples.find(|sample| {
            parts
                .iter()
                .all(|part| sample.accepts_effects_on(*part) == target.accepts_effects_on(*part))
        })
    }

    /// Собирает кусок из записи. Каждый клип проходит те же проверки, что и при открытии проекта, а место ему ищет
    /// уже вставка.
    pub fn restored(parts: FragmentRestore) -> Result<Self, RestoreError> {
        // Клипу нужен проект, только чтобы узнать поток файла, а в куске поток записан всегда.
        let project = Project::new(ProjectSettings::default());
        let clips = parts.clips.into_iter().map(|(track, from_main, clip)| {
            let link = clip.link;
            Ok(CopiedClip {
                track,
                from_main,
                clip: project.build_clip(clip, link)?,
            })
        });
        let transitions = parts.transitions.into_iter().map(|transition| {
            let TransitionRestore {
                id,
                joint,
                duration,
                kind,
            } = transition;
            Transition::new(id, joint, duration, kind)
        });
        Ok(Self {
            anchor: parts.anchor,
            clips: clips.collect::<Result<_, RestoreError>>()?,
            transitions: transitions.collect(),
            band: parts.band,
        })
    }

    pub(crate) const fn anchor(&self) -> Time {
        self.anchor
    }

    pub(crate) fn copied(&self) -> impl Iterator<Item = Copied<'_>> {
        self.clips.iter().map(|copied| Copied {
            track: copied.track,
            from_main: copied.from_main,
            clip: &copied.clip,
        })
    }

    pub(crate) fn transitions(&self) -> &[Transition] {
        &self.transitions
    }

    pub(crate) const fn band(&self) -> &Band {
        &self.band
    }

    /// Эффекты и переходы всех клипов куска.
    pub(crate) fn effect_kinds(&self) -> impl Iterator<Item = &EffectKind> {
        let clips = self.clips.iter().map(|copied| &copied.clip);
        let transitions = self.transitions.iter().map(Transition::kind);
        clips.flat_map(Clip::effect_kinds).chain(transitions)
    }
}

impl Project {
    /// Снимает полный фрагмент выделенных клипов для Copy/Duplicate.
    #[expect(clippy::expect_used, reason = "пустой буфер отсеян раньше")]
    pub fn copy_clip_fragment(&self, clips: &[ClipId]) -> Result<ClipClipboard, ClipOpError> {
        if clips.is_empty() {
            return Err(ClipOpError::ClipboardEmpty);
        }

        let clips = self.with_members(clips);
        let mut copied = Vec::with_capacity(clips.len());
        for clip_id in &clips {
            let Some(track) = self.track_of_clip(*clip_id) else {
                return Err(ClipOpError::ClipNotFound);
            };
            let clip = track.clip(*clip_id).ok_or(ClipOpError::ClipNotFound)?;
            copied.push(CopiedClip {
                track: track.id(),
                from_main: self.is_main_track(track.id()),
                clip: clip.clone(),
            });
        }

        let anchor = copied
            .iter()
            .map(|copied| copied.clip.start())
            .min()
            .expect("непустой clipboard обязан иметь начало");
        let transitions = self.transitions().iter();
        let transitions = transitions
            .filter(|item| item.joint().clips().all(|clip| clips.contains(&clip)))
            .cloned()
            .collect();
        let played = copied.iter().filter_map(|one| one.clip.performance());
        let band = self.band.only(played);
        Ok(ClipClipboard {
            anchor,
            clips: copied,
            transitions,
            band,
        })
    }

    /// Вставляет фрагмент атомарно и возвращает только что выданные ID клипов.
    ///
    /// Занятое место главной дорожки раздвигается, как при вставке из библиотеки. Клипы других
    /// дорожек, которым места не нашлось, встают на свободную: копия не прячет чужой клип.
    ///
    /// Каждая копия получает новый ID, effect instances получают новые локальные IDs, а старая
    /// link-группа становится новой только если в clipboard есть минимум два её участника.
    /// Так вставленный фрагмент сохраняет внутреннюю связь, но не связывается со своим источником.
    pub(crate) fn paste_clip_fragment(
        &mut self,
        fragment: &ClipClipboard,
        at: Time,
        links: LinkPolicy,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        if fragment.clips.is_empty() {
            return Err(ClipOpError::ClipboardEmpty);
        }
        if at.is_negative() {
            return Err(ClipOpError::NegativeTimelineStart);
        }

        // Стадия защищает документ от частичной вставки, если одна дорожка заперта или занята.
        let mut staged = self.clone();
        let pasted = staged.paste_fragment_staged(fragment, at, links)?;
        *self = staged;
        Ok(pasted)
    }

    /// Делает клипы похожими на скопированный: вид, ключевые кадры, эффекты и стиль текста.
    ///
    /// Картинка перенимает у картинки, звук — у звука. Содержимое, время и скорость не меняются.
    pub(crate) fn paste_clip_attributes(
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
            let Some(sample) = fragment.sample_for(target) else {
                continue;
            };
            if track.locked() {
                return Err(ClipOpError::TrackLocked);
            }
            let effects = sample.effects.with_fresh_ids(&mut self.ids);
            let masks = sample.masks.with_fresh_ids(&mut self.ids);
            let motions = sample.motions.with_fresh_ids(&mut self.ids);
            let target = self.clip_mut(*clip_id).ok_or(ClipOpError::ClipNotFound)?;
            target.style = sample.style.clone();
            target.keyframes = sample.keyframes.clone();
            target.effects = effects;
            target.masks = masks;
            target.copies.clone_from(&sample.copies);
            if target.can_have_body() && sample.can_have_body() {
                target.physics.clone_from(&sample.physics);
            }
            // Буквы меряют движение кеглем, а картинки — кадром: между собой они не меняются.
            let subjects = (target.motion_subject(), sample.motion_subject());
            let is_alike = subjects.0 == subjects.1
                || matches!(subjects, (Some(own), Some(copied)) if own.is_picture() && copied.is_picture());
            if is_alike {
                target.accept_motions(motions);
            }
            target.follow = sample.follow;
            target.blur = sample.blur;
            target.steadiness = sample
                .steadiness
                .and_then(|copied| target.steadied_as(copied));
            if target.has_own_voice() && sample.has_own_voice() {
                target.voice_care = sample.voice_care;
            }
            if let (Some(own), Some(copied)) =
                (&mut target.text_presentation, &sample.text_presentation)
            {
                own.dress_like(copied);
            }
            if target.duration() < sample.duration() {
                target.keep_animation(Time::ZERO, target.duration());
            }
            // Ручка, которую у образца вела его же ручка, пойдёт за своей.
            let itself = target.clone();
            target.move_leads(&[(sample.clone(), itself)]);
            outcome = EditOutcome::Changed;
        }
        Ok(outcome)
    }

    /// Переносит на клипы одни правки картинки: цвет, эффекты, их маски, папки и ключи. Прежние
    /// правки картинки заменяются, остальное у клипа не меняется.
    ///
    /// Правки становятся собственными: общая правка потянула бы за собой клипы, с которых её
    /// скопировали.
    pub(crate) fn paste_clip_effects(
        &mut self,
        fragment: &ClipClipboard,
        clips: &[ClipId],
    ) -> Result<EditOutcome, ClipOpError> {
        let mut samples = fragment.clips.iter().map(|copied| &copied.clip);
        let sample = samples.find(|clip| clip.accepts_effects_on(EffectTarget::Picture));
        let copied = sample.map(|clip| clip.effects.only(EffectTarget::Picture).unshared());
        let Some(copied) = copied.filter(|stack| !stack.instances().is_empty()) else {
            return Err(ClipOpError::NoEffectsCopied);
        };
        let mut outcome = EditOutcome::Unchanged;
        for clip_id in clips {
            let track = self.track_of_clip(*clip_id);
            let track = track.ok_or(ClipOpError::ClipNotFound)?;
            let target = track.clip(*clip_id).ok_or(ClipOpError::ClipNotFound)?;
            // Вместе с картинкой выделен и её звук: ему правки картинки не нужны.
            if !target.accepts_effects_on(EffectTarget::Picture) {
                continue;
            }
            if track.locked() {
                return Err(ClipOpError::TrackLocked);
            }
            let mut effects = copied.with_fresh_ids(&mut self.ids);
            let target = self.clip_mut(*clip_id).ok_or(ClipOpError::ClipNotFound)?;
            effects.keep_animation(Time::ZERO, target.duration());
            target.effects = effects.followed_by(&target.effects.only(EffectTarget::Sound));
            outcome = EditOutcome::Changed;
        }
        Ok(outcome)
    }

    #[expect(
        clippy::expect_used,
        reason = "место буфера и концы клипа проверены строками выше"
    )]
    fn paste_fragment_staged(
        &mut self,
        fragment: &ClipClipboard,
        at: Time,
        links: LinkPolicy,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        let mut group_members = BTreeMap::<LinkGroupId, usize>::new();
        for copied in &fragment.clips {
            if let Some(group) = copied.clip.link() {
                *group_members.entry(group).or_default() += 1;
            }
        }

        let transitions = self.remembered_transitions();
        self.open_main_track_for(fragment, at, links)?;

        let mut group_remap = BTreeMap::<LinkGroupId, LinkGroupId>::new();
        let mut music = CopiedMusic::default();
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
            duplicated.become_another(&mut self.ids);
            self.give_own_music([&mut duplicated], &fragment.band, &mut music);
            duplicated.timeline = TimeRange::new(start, end).expect(
                "проверенные неотрицательные границы clipboard обязаны образовать диапазон",
            );
            duplicated.link = match copied.clip.link() {
                Some(group) if group_members.get(&group).copied().unwrap_or_default() > 1 => {
                    Some(*group_remap.entry(group).or_insert_with(|| self.ids.group()))
                }
                // Скопированный без партнёра клип не должен продолжать связь с исходным проектом.
                Some(_) | None => None,
            };

            let track = self.track_for_paste(self.home_of(copied), &duplicated)?;
            let pasted_id = self.insert_prepared_clip(track, duplicated)?;
            pasted.push(pasted_id);
        }
        self.revive_transitions(&transitions);
        self.paste_transitions(fragment, &pasted);
        let copies = fragment.clips.iter().map(|copied| copied.clip.clone());
        let copies: Vec<_> = copies.zip(pasted.iter().copied()).collect();
        self.move_leads_to_copies(&copies);
        let copy_of = |parent| {
            let mut known = copies.iter();
            known.find_map(|(own, copy)| (own.id() == parent).then_some(*copy))
        };
        for clip in self.clips_where(|clip| pasted.contains(&clip.id)) {
            clip.move_parents(copy_of);
            clip.move_matte(copy_of);
            clip.move_beside(copy_of);
        }
        Ok(pasted)
    }

    /// Копии клипов получают копии своих переходов. Соседи могли разъехаться по дорожкам, и тогда
    /// соединять уже нечего.
    fn paste_transitions(&mut self, fragment: &ClipClipboard, pasted: &[ClipId]) {
        let copy_of = |clip: ClipId| {
            let mut copied = fragment.clips.iter();
            let index = copied.position(|copied| copied.clip.id() == clip)?;
            pasted.get(index).copied()
        };
        for source in &fragment.transitions {
            let joint = source.joint().moved(copy_of);
            let joint = joint.filter(|joint| self.has_room_for(*joint, source.duration()));
            if let Some(joint) = joint {
                let (id, duration) = (self.ids.transition(), source.duration());
                let copy = Transition::new(id, joint, duration, source.kind().clone());
                self.transitions_mut().push(copy);
            }
        }
    }

    /// Дорожка, на которую клип просится: прежняя, а в другом монтаже — такая же по роли.
    fn home_of(&self, copied: &CopiedClip) -> TrackId {
        match self.main_track() {
            Some(main) if copied.from_main && self.track(copied.track).is_none() => main,
            _ => copied.track,
        }
    }

    /// Раздвигает главную дорожку под её часть фрагмента, если свободного места не хватает.
    fn open_main_track_for(
        &mut self,
        fragment: &ClipClipboard,
        at: Time,
        links: LinkPolicy,
    ) -> Result<(), ClipOpError> {
        let Some(main) = self.main_track() else {
            return Ok(());
        };
        let spans = fragment
            .clips
            .iter()
            .filter(|copied| self.home_of(copied) == main)
            .map(|copied| (copied.clip.start(), copied.clip.end()));
        let Some((start, end)) = spans.reduce(|all, next| (all.0.min(next.0), all.1.max(next.1)))
        else {
            return Ok(());
        };
        // Начало вставки: то же смещение от начала фрагмента, что и у оригинала.
        let place = |time: Time| {
            time.checked_sub(fragment.anchor)
                .and_then(|offset| at.checked_add(offset))
                .map_err(|_| ClipOpError::TimelineOutOfRange)
        };
        let range = TimeRange::new(place(start)?, place(end)?)
            .map_err(|_| ClipOpError::TimelineOutOfRange)?;
        let is_free = self
            .track(main)
            .is_some_and(|track| track.is_free_at(range));
        if is_free {
            return Ok(());
        }
        self.open_space(main, range.start(), range.duration(), links)
    }

    /// Дорожка для копии: прежняя, а если её удалили или место занято — свободная или новая.
    fn track_for_paste(&mut self, home: TrackId, copy: &Clip) -> Result<TrackId, ClipOpError> {
        let kind = self.seating_of(copy)?.home();
        if let Some(track) = self.track(home) {
            if track.locked() {
                return Err(ClipOpError::TrackLocked);
            }
            if track.is_free_at(copy.timeline) {
                return Ok(home);
            }
        }
        let place = if copy.is_adjustment() {
            self.layer_place(copy.stream(), copy.timeline, None)?
        } else {
            self.free_place(kind, copy.timeline)
        };
        match place {
            MediaPlace::Track(track) => Ok(track),
            MediaPlace::NewTrack(place) => self.add_track_at(kind, place),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::media::MediaKind;
    use crate::model::project::TrackKind;
    use crate::model::project::{ClipSpec, Speed};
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
            .paste_clip_fragment(&fragment, seconds(8.0), LinkPolicy::PreserveLinks)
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
    fn copy_of_an_overlay_does_not_hide_the_original() {
        let mut project = Project::new(ProjectSettings::default());
        let titles = project.add_track(TrackKind::Text, "T1");
        project.add_track(TrackKind::Video, "V1");
        let title = ClipSpec::text("Title", "Hello", range(1.0, 3.0));
        let original = project.add_clip(titles, title).unwrap();
        let fragment = project.copy_clip_fragment(&[original]).unwrap();
        let mut paste_at = |at| {
            let pasted = project
                .paste_clip_fragment(&fragment, seconds(at), LinkPolicy::PreserveLinks)
                .unwrap();
            project.track_of_clip(pasted[0]).unwrap().id()
        };
        // Свободное место рядом — та же дорожка, занятое — новая дорожка титров.
        assert_eq!(paste_at(5.0), titles);
        let above = paste_at(2.0);
        assert_ne!(above, titles);
        assert_eq!(project.track(above).unwrap().kind(), TrackKind::Text);
        assert_eq!(project.tracks()[0].id(), above);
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
            project.paste_clip_fragment(&fragment, seconds(8.0), LinkPolicy::PreserveLinks),
            Err(ClipOpError::TrackLocked)
        );
        assert_eq!(project, before);
    }
}
