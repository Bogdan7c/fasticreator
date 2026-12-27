//! Разрез нескольких клипов в одной точке с сохранением связей и переходов.

use super::{ClipOpError, LinkPolicy, Project};
use crate::model::ids::{ClipId, LinkGroupId};
use crate::model::time::Time;

impl Project {
    /// Режет те из названных клипов (со связью — и их пары), внутри которых лежит точка `at`,
    /// и отдаёт правые половины.
    ///
    /// Связанные клипы, разрезанные вместе, остаются связаны по обе стороны разреза, но левая
    /// и правая пары между собой независимы: их можно двигать и удалять отдельно. Пара, которая
    /// целиком стоит правее разреза, остаётся с правой половиной.
    pub(crate) fn split_clips(
        &mut self,
        clips: &[ClipId],
        at: Time,
        links: LinkPolicy,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        // Клочок короче кадра на экране — вспышка, поэтому почти у края лезвие не режет.
        let frame = self.settings.frame_rate().frame_duration().ticks();
        let mut whole = self.with_partners(clips, links);
        whole.retain(|clip| {
            self.clip(*clip).is_some_and(|clip| {
                at.ticks() - clip.start().ticks() >= frame
                    && clip.end().ticks() - at.ticks() >= frame
            })
        });
        self.split_anywhere(&whole, at, links)
    }

    /// То же без оглядки на длину частей: вырезание само убирает лишний клочок.
    pub(super) fn split_anywhere(
        &mut self,
        clips: &[ClipId],
        at: Time,
        links: LinkPolicy,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        let mut crossed = self.with_partners(clips, links);
        crossed.retain(|clip| {
            self.clip(*clip)
                .is_some_and(|clip| clip.start() < at && at < clip.end())
        });
        if crossed.is_empty() {
            return Err(ClipOpError::SplitPointOutsideClip);
        }
        let mut right_parts: Vec<(Option<LinkGroupId>, ClipId)> = Vec::with_capacity(crossed.len());
        for clip in crossed {
            let group = self.clip(clip).and_then(super::Clip::link);
            right_parts.push((group, self.split_clip(clip, at)?));
        }
        let mut relinked: Vec<LinkGroupId> = Vec::new();
        for (group, _) in &right_parts {
            let Some(group) = group.filter(|group| !relinked.contains(group)) else {
                continue;
            };
            relinked.push(group);
            let mut together: Vec<ClipId> = right_parts
                .iter()
                .filter(|(other, _)| *other == Some(group))
                .map(|(_, right)| *right)
                .collect();
            if links == LinkPolicy::PreserveLinks {
                let clips = self.tracks().iter().flat_map(|track| track.clips());
                let beside = clips.filter(|clip| clip.link() == Some(group) && clip.start() >= at);
                together.extend(beside.map(super::Clip::id));
            }
            if together.len() > 1 {
                self.link_clips(&together)?;
            }
        }
        Ok(right_parts.into_iter().map(|(_, right)| right).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::creative::EffectKind;
    use crate::model::effects::BuiltInEffect;
    use crate::model::media::{MediaSourceSpec, MediaStreams};
    use crate::model::project::{ClipSpec, MediaPlace, NewTrackPlace, Speed};
    use crate::model::time::TimeRange;

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).unwrap()
    }

    /// Видео со звуком с нуля до восьмой секунды.
    fn linked_pair() -> (Project, [ClipId; 2]) {
        let mut project = Project::new(Default::default());
        let streams = MediaStreams {
            video: true,
            audio: true,
        };
        let media = project
            .add_source(
                MediaSourceSpec::new("talk.mp4", streams, seconds(20.0)).with_path("/tmp/talk.mp4"),
            )
            .unwrap();
        let range = TimeRange::new(Time::ZERO, seconds(8.0)).unwrap();
        let spec = ClipSpec::media("talk.mp4", media, range, Time::ZERO, Speed::NORMAL);
        let inserted = project
            .insert_media(spec, MediaPlace::NewTrack(NewTrackPlace::Bottom))
            .unwrap();
        let pair = [inserted.main.clip, inserted.sound.unwrap().clip];
        (project, pair)
    }

    #[test]
    fn halves_become_two_independent_pairs() {
        let (mut project, [video, sound]) = linked_pair();
        let rights = project
            .split_clips(&[video], seconds(3.0), LinkPolicy::PreserveLinks)
            .unwrap();
        assert_eq!(project.linked_partners(video), [sound]);
        assert_eq!(project.linked_partners(rights[0]), [rights[1]]);
        let mut again = project
            .split_clips(&rights, seconds(5.0), LinkPolicy::IgnoreLinks)
            .unwrap();
        assert_eq!(project.linked_partners(again.remove(0)), again);
    }

    #[test]
    fn partner_right_of_the_cut_stays_with_the_right_half() {
        let (mut project, [video, sound]) = linked_pair();
        // Звук начинается раньше картинки, и разрез картинку не задевает.
        project
            .trim_clip(video, crate::model::project::ClipEdge::Start, seconds(2.0))
            .unwrap();
        let rights = project
            .split_clips(&[sound], seconds(1.0), LinkPolicy::PreserveLinks)
            .unwrap();
        assert_eq!(project.linked_partners(video), rights);
        assert!(!project.has_link(sound));
    }

    #[test]
    fn splitting_only_the_picture_leaves_its_new_half_unlinked() {
        let (mut project, [video, sound]) = linked_pair();
        let rights = project
            .split_clips(&[video], seconds(3.0), LinkPolicy::IgnoreLinks)
            .unwrap();
        assert_eq!(project.linked_partners(video), [sound]);
        assert!(!project.has_link(rights[0]));
    }

    #[test]
    fn split_project_with_effects_opens_again() {
        let (mut project, [video, sound]) = linked_pair();
        let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
        project.add_clip_effect(video, blur).unwrap();
        project
            .split_clips(&[video, sound], seconds(3.0), LinkPolicy::IgnoreLinks)
            .unwrap();
        let saved = crate::project_file::encode(&project).unwrap();
        assert_eq!(crate::project_file::decode(&saved).unwrap(), project);
    }

    #[test]
    fn transition_stays_at_its_cut_when_the_clip_before_it_is_split() {
        let (mut project, [video, _]) = linked_pair();
        let next = project
            .split_clips(&[video], seconds(6.0), LinkPolicy::IgnoreLinks)
            .unwrap()[0];
        let fade = crate::test_support::transition("cross_dissolve");
        project
            .add_transition(crate::test_support::cut(video, next), seconds(1.0), fade)
            .unwrap();
        let middle = project
            .split_clips(&[video], seconds(3.0), LinkPolicy::IgnoreLinks)
            .unwrap()[0];
        let [transition] = project.transitions() else {
            panic!("transition is lost");
        };
        assert_eq!(transition.joint(), crate::test_support::cut(middle, next));
    }
}
