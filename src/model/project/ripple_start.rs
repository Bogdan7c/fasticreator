//! Подрезка начала клипа с магнитом главной дорожки.
//!
//! Клип остаётся на своём месте, уходит материал из его начала, а всё, что стоит после,
//! подъезжает на освободившееся время. Обратная правка достаёт материал и отодвигает хвост.
//! Так работают и клавиша «Trim start to playhead», и Final Cut.

use super::ripple::RipplePlan;
use super::{ClipEdge, ClipOpError, EditPlan, EditStep, LinkPolicy, PlannedClip, Project};
use crate::model::ids::ClipId;
use crate::model::time::Time;

impl Project {
    /// `at` — куда тянут начало клипа, если считать от его места до жеста.
    ///
    /// План считается каждый кадр от снимка, а документ к этому времени уже подрезан
    /// прошлым кадром. Поэтому шаги описывают разницу между тем, что уже сделано, и целью.
    pub(super) fn ripple_trim_start(
        &self,
        clip: ClipId,
        at: Time,
        snapshot: &[PlannedClip],
        links: LinkPolicy,
    ) -> RipplePlan {
        let Some(track) = self.track_of_clip(clip) else {
            return RipplePlan::Applied(EditPlan::Refused(ClipOpError::ClipNotFound));
        };
        if !self.is_main_track(track.id()) {
            return RipplePlan::NotApplicable;
        }
        let plan = match self.steps_of_start_trim(clip, at, snapshot, links) {
            Ok(steps) => EditPlan::Steps(steps),
            Err(error) => EditPlan::Refused(error),
        };
        RipplePlan::Applied(plan)
    }

    fn steps_of_start_trim(
        &self,
        clip: ClipId,
        at: Time,
        snapshot: &[PlannedClip],
        links: LinkPolicy,
    ) -> Result<Vec<EditStep>, ClipOpError> {
        let track = self.track_of_clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        let current = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        let before = snapshot
            .iter()
            .find(|planned| planned.clip == clip)
            .ok_or(ClipOpError::ClipNotFound)?;
        // Сколько убрать с начала всего и сколько из этого уже убрано прошлыми кадрами.
        let removed = at.ticks().saturating_sub(before.start.ticks());
        let already = before
            .duration
            .ticks()
            .saturating_sub(current.duration().ticks());
        let left = removed.saturating_sub(already);

        // Хвост встаёт на новое место вместе со своими связанными клипами.
        let shift = Time::from_ticks(-removed);
        let mut moved = vec![clip];
        if links.keeps_partners() {
            moved.extend(self.linked_partners(clip));
        }
        let mut tail_moves = Vec::new();
        for planned in self.tail_of_snapshot(snapshot, track.id(), before.start, &[clip]) {
            tail_moves.push(EditStep::Move {
                clip: planned.clip,
                to_track: track.id(),
                start: shifted(planned.start, shift.ticks()),
            });
            moved.push(planned.clip);
            self.push_linked_moves(
                &mut tail_moves,
                &mut moved,
                planned.clip,
                shift,
                snapshot,
                links,
            )?;
        }

        // Сам клип и его пара: материал уходит с начала, место на дорожке прежнее.
        let mut pair = vec![(clip, track.id(), before.start)];
        if links.keeps_partners() {
            for partner in self.linked_partners(clip) {
                let track = self
                    .track_of_clip(partner)
                    .ok_or(ClipOpError::ClipNotFound)?;
                if track.locked() {
                    return Err(ClipOpError::LinkedTrackLocked);
                }
                let same_speed = self
                    .clip(partner)
                    .is_some_and(|partner| partner.speed() == current.speed());
                if !same_speed {
                    return Err(ClipOpError::LinkedTrimUnsupported);
                }
                let start = snapshot
                    .iter()
                    .find(|planned| planned.clip == partner)
                    .ok_or(ClipOpError::ClipNotFound)?
                    .start;
                pair.push((partner, track.id(), start));
            }
        }

        // Порядок шагов таков, что на главной дорожке клипы ни в какой момент не наезжают
        // друг на друга: при укорачивании сначала освобождаем место, при удлинении раздвигаем.
        let mut steps = Vec::new();
        if left >= 0 {
            for (clip, _, start) in &pair {
                steps.push(trim_start(*clip, shifted(*start, left)));
            }
            for (clip, to_track, start) in &pair {
                steps.push(EditStep::Move {
                    clip: *clip,
                    to_track: *to_track,
                    start: *start,
                });
            }
            steps.extend(tail_moves);
        } else {
            steps.extend(tail_moves.into_iter().rev());
            for (clip, to_track, start) in &pair {
                steps.push(EditStep::Move {
                    clip: *clip,
                    to_track: *to_track,
                    start: shifted(*start, -left),
                });
            }
            for (clip, _, start) in &pair {
                steps.push(trim_start(*clip, *start));
            }
        }
        self.rehearse(&steps)?;
        Ok(steps)
    }

    /// Проверяет шаги на копии документа: правка проходит целиком либо не начинается.
    fn rehearse(&self, steps: &[EditStep]) -> Result<(), ClipOpError> {
        let mut copy = self.clone();
        for step in steps {
            match *step {
                EditStep::Move {
                    clip,
                    to_track,
                    start,
                } => copy.move_clip(clip, to_track, start).map(drop)?,
                EditStep::Trim { clip, edge, at } => {
                    copy.trim_clip(clip, edge, at).map(drop)?;
                }
            }
        }
        Ok(())
    }
}

fn trim_start(clip: ClipId, at: Time) -> EditStep {
    EditStep::Trim {
        clip,
        edge: ClipEdge::Start,
        at,
    }
}

fn shifted(time: Time, ticks: i64) -> Time {
    Time::from_ticks(time.ticks().saturating_add(ticks))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::media::MediaKind;
    use crate::model::project::ripple::RippleEdit;
    use crate::model::project::{ClipSpec, Speed, TrackKind};
    use crate::model::settings::ProjectSettings;
    use crate::model::time::TimeRange;

    fn secs(value: i64) -> Time {
        Time::try_from_secs_f64(value as f64).unwrap()
    }

    /// Два клипа встык на главной дорожке, у первого есть связанный звук.
    fn montage() -> (Project, [ClipId; 3]) {
        let mut project = Project::new(ProjectSettings::default());
        let video = project.add_track(TrackKind::Video, "V1");
        let audio = project.add_track(TrackKind::Audio, "A1");
        let film = project
            .add_media_source("Film.mp4", MediaKind::Video, secs(60))
            .unwrap();
        let voice = project
            .add_media_source("Voice.wav", MediaKind::Audio, secs(60))
            .unwrap();
        let mut add = |track, media, kind, from, to| {
            let timeline = TimeRange::new(secs(from), secs(to)).unwrap();
            let spec = ClipSpec::media("clip", media, timeline, secs(5), Speed::NORMAL);
            project.add_clip(track, spec.with_stream(kind)).unwrap()
        };
        let first = add(video, film, MediaKind::Video, 0, 10);
        let second = add(video, film, MediaKind::Video, 10, 20);
        let sound = add(audio, voice, MediaKind::Audio, 0, 10);
        project.link_clips(&[first, sound]).unwrap();
        (project, [first, second, sound])
    }

    fn drag_start_to(project: &mut Project, clip: ClipId, at: Time, snapshot: &[PlannedClip]) {
        let edit = RippleEdit::Trim {
            clip,
            edge: ClipEdge::Start,
            at,
            edge_before: secs(0),
            snapshot,
        };
        let plan = project.ripple_plan(edit, LinkPolicy::PreserveLinks);
        let RipplePlan::Applied(EditPlan::Steps(steps)) = plan else {
            panic!("правка возможна: {plan:?}");
        };
        for step in steps {
            match step {
                EditStep::Move {
                    clip,
                    to_track,
                    start,
                } => drop(project.move_clip(clip, to_track, start).unwrap()),
                EditStep::Trim { clip, edge, at } => {
                    project.trim_clip(clip, edge, at).unwrap();
                }
            }
        }
    }

    fn spans(project: &Project, clips: &[ClipId]) -> Vec<(i64, i64)> {
        let seconds = |time: Time| time.ticks() / secs(1).ticks();
        clips
            .iter()
            .map(|clip| project.clip(*clip).unwrap())
            .map(|clip| (seconds(clip.start()), seconds(clip.end())))
            .collect()
    }

    /// Мышь ведут туда и обратно: каждый кадр считается от начала жеста, ошибка не копится.
    #[test]
    fn start_trim_keeps_the_clip_in_place_and_pulls_the_tail() {
        let (mut project, clips) = montage();
        let snapshot = project.clip_snapshot();
        drag_start_to(&mut project, clips[0], secs(2), &snapshot);
        assert_eq!(spans(&project, &clips), [(0, 8), (8, 18), (0, 8)]);
        drag_start_to(&mut project, clips[0], secs(6), &snapshot);
        assert_eq!(spans(&project, &clips), [(0, 4), (4, 14), (0, 4)]);
        // Обратно и дальше прежнего начала: из источника достаётся запас.
        drag_start_to(&mut project, clips[0], secs(-3), &snapshot);
        assert_eq!(spans(&project, &clips), [(0, 13), (13, 23), (0, 13)]);
        drag_start_to(&mut project, clips[0], secs(0), &snapshot);
        assert_eq!(spans(&project, &clips), [(0, 10), (10, 20), (0, 10)]);
    }

    #[test]
    fn start_trim_stops_where_the_material_begins() {
        let (project, clips) = montage();
        let snapshot = project.clip_snapshot();
        let edit = RippleEdit::Trim {
            clip: clips[0],
            edge: ClipEdge::Start,
            at: secs(-6),
            edge_before: secs(0),
            snapshot: &snapshot,
        };
        assert!(matches!(
            project.ripple_plan(edit, LinkPolicy::PreserveLinks),
            RipplePlan::Applied(EditPlan::Refused(_))
        ));
    }
}
