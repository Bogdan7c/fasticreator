//! Починка пути на монтаже: что и откуда искать заново, если рамку поправили на экране.
use super::{ObjectOnClip, Project, TrackPlace};
use crate::model::{
    ids::{ClipId, ObjectId},
    mask::{MaskAnchor, MaskPlane},
    time::{Time, TimeSpan},
    tracking::{MotionPath, Outline, Patch, Pose, Stretch, Trust},
};

/// Как починить путь.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackRepair {
    pub object: ObjectId,
    pub stretch: Stretch,
    /// Откуда искать. Часть файла здесь шире куска: по кадрам вокруг него сойдутся стыки.
    pub place: TrackPlace,
    /// Поправленная рамка относительно первой.
    start: Pose,
}

impl Project {
    /// Кусок пути вокруг момента монтажа `at`, который чинят. `None` — предмета на клипе нет или
    /// клип в этот момент не на экране.
    pub fn stretch_to_repair(&self, clip: ClipId, object: ObjectId, at: Time) -> Option<Stretch> {
        let clip = self.clip(clip).filter(|clip| self.is_trackable(clip))?;
        let object = self.tracked_objects().get(object)?;
        let is_here = clip.timeline().contains(at) && clip.media_source() == Some(object.source());
        is_here.then(|| {
            let watched = clip.source_range();
            object.path().stretch_at(clip.frame_moment_at(at), watched)
        })
    }

    /// `moved` — куда поставили рамку в кадре проекта; `None` — её не трогали.
    pub fn track_repair(
        &self,
        clip: ClipId,
        object: ObjectId,
        at: Time,
        moved: Option<Pose>,
    ) -> Option<TrackRepair> {
        let stretch = self.stretch_to_repair(clip, object, at)?;
        let known = self.tracked_objects().get(object)?;
        let shown = self.object_on_clip(clip, known.path(), known.outline())?;
        let drawn_at = shown.clip().frame_moment_at(at);
        let start = match moved {
            Some(moved) => shown.pose_on_picture(at, &moved),
            None => known.path().pose_at(drawn_at),
        };
        let first = known.outline();
        let outline = Outline {
            center: start.place,
            size: first.size.times(start.scale),
            rotation: first.rotation + start.rotation,
        };
        // Уверенный путь поправили рукой: стыковать его с прежним незачем.
        let span = match stretch.trust {
            Some(Trust::Sure) => stretch.span,
            _ => known.path().with_neighbours(stretch.span),
        };
        outline.is_sound().then_some(TrackRepair {
            object,
            stretch,
            place: TrackPlace {
                clip,
                source: known.source(),
                drawn_at,
                outline,
                span: TimeSpan::new(
                    span.start().min(drawn_at),
                    span.end().max(Time::from_ticks(drawn_at.ticks() + 1)),
                ),
            },
            start,
        })
    }

    /// Путь предмета вместе с тем, что нашла починка. `None` — предмета уже нет.
    pub fn repaired_path(&self, repair: &TrackRepair, found: &MotionPath) -> Option<MotionPath> {
        let known = self.tracked_objects().get(repair.object)?;
        known.path().mended(Patch {
            span: repair.stretch.span,
            found,
            start: repair.start,
            width: known.outline().size.x,
        })
    }
}

impl ObjectOnClip<'_> {
    /// Положение из кадра проекта на картинке файла: обратное к [`Self::pose_at`].
    fn pose_on_picture(&self, at: Time, pose: &Pose) -> Pose {
        let look = self.clip().shown_style_at(at, &self.sights);
        let pose = MaskPlane::new(MaskAnchor::Clip, &look).pose_on(pose);
        Pose {
            place: pose.place.times(1.0 / self.picture_width),
            ..pose
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        keyframe::StyleParameter,
        mask::MaskVector,
        tracking::{
            PathPoint,
            scene::{HIDDEN, Scene, WIDTH, pose, seconds},
        },
    };

    #[test]
    fn a_box_moved_on_a_scaled_clip_lands_on_the_picture() {
        let mut scene = Scene::new();
        let mut style = scene.project.clip(scene.clip).unwrap().style().clone();
        StyleParameter::Scale.write(&mut style, 50.0);
        StyleParameter::ScaleY.write(&mut style, 50.0);
        StyleParameter::PositionX.write(&mut style, 100.0);
        scene.project.set_clip_style(scene.clip, style).unwrap();
        let at = seconds(4.5);
        let known = pose(4.5);
        let on_screen = Pose {
            place: known
                .place
                .times(WIDTH / 2.0)
                .plus(MaskVector::new(100.0, 0.0)),
            scale: known.scale / 2.0,
            rotation: known.rotation,
        };
        let repair = scene
            .project
            .track_repair(scene.clip, scene.object, at, Some(on_screen))
            .unwrap();
        let outline = repair.place.outline;
        let away = outline.center.minus(known.place);
        assert!(away.x.hypot(away.y) < 1e-4, "{away:?}");
        assert!((outline.size.x - 0.1 * known.scale).abs() < 1e-4);
        assert!((outline.rotation - known.rotation).abs() < 1e-3);
        // Искать надо закрытый кусок и по кадру вокруг него.
        assert_eq!(repair.stretch.span.start(), seconds(HIDDEN.start));
        assert!(repair.place.span.start() < seconds(HIDDEN.start));
        assert!(repair.place.span.end() > seconds(HIDDEN.end));
    }

    #[test]
    fn a_repair_is_sewn_into_the_path_the_document_has_now() {
        let mut scene = Scene::new();
        let at = seconds(4.5);
        let moved = Pose {
            place: pose(4.5).place.times(WIDTH),
            ..pose(4.5)
        };
        let repair = scene
            .project
            .track_repair(scene.clip, scene.object, at, Some(moved))
            .unwrap();
        let found = (119..152).map(|frame| {
            let at = f64::from(frame) / 30.0;
            PathPoint {
                from: seconds(at),
                pose: Pose {
                    place: pose(at).place,
                    scale: pose(at).scale / pose(4.5).scale,
                    rotation: pose(at).rotation - pose(4.5).rotation,
                },
                trust: Trust::Sure,
            }
        });
        let found = MotionPath::new(found.collect()).unwrap();
        let path = scene.project.repaired_path(&repair, &found).unwrap();
        for at in [4.0, 4.5, 4.9] {
            let away = path.pose_at(seconds(at)).place.minus(pose(at).place);
            assert!(away.x.hypot(away.y) < 1e-4, "{at}");
        }
        let object = scene.object;
        let remove = super::super::TrackingEdit::Remove { object };
        scene.project.edit_tracking(remove).unwrap();
        assert!(scene.project.repaired_path(&repair, &found).is_none());
        let nothing = scene
            .project
            .track_repair(scene.clip, object, at, Some(moved));
        assert!(nothing.is_none());
    }

    #[test]
    fn nothing_is_repaired_away_from_the_clip() {
        let scene = Scene::new();
        let stretch = |at| {
            scene
                .project
                .stretch_to_repair(scene.clip, scene.object, seconds(at))
        };
        assert!(stretch(2.0).is_some());
        assert!(stretch(12.0).is_none());
        let on_title = scene
            .project
            .stretch_to_repair(scene.title, scene.object, seconds(2.0));
        assert!(on_title.is_none());
    }
}
