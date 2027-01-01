//! Починка пути на монтаже: что и откуда искать заново, если рамку поправили на экране.
use super::{Follower, ObjectOnClip, Project, TrackFor};
use crate::model::{
    ids::{ClipId, MediaId, ObjectId},
    knowledge::Knowledge,
    time::{Time, TimeSpan},
    tracking::{Beginning, MotionPath, Outline, Patch, PathPoint, Pose, Stretch, Trust},
};
use std::hash::{Hash, Hasher};

/// Где чинят, словами файла: от монтажа здесь ничего уже нет.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RepairSpot {
    pub object: ObjectId,
    /// Кадр файла, с которого ищут заново.
    pub drawn_at: Time,
    /// Часть файла, которую видно на монтаже.
    pub watched: TimeSpan,
    /// Куда поставили рамку: относительно первой, на картинке файла. `None` — её не трогали.
    pub moved: Option<Pose>,
}

/// Как починить путь.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackRepair {
    pub object: ObjectId,
    pub stretch: Stretch,
    pub source: MediaId,
    pub drawn_at: Time,
    /// Рамка на этом кадре.
    pub outline: Outline,
    /// Что искать. Часть файла здесь шире куска: по кадрам вокруг него сойдутся стыки.
    pub span: TimeSpan,
    /// Рамка относительно первой: от неё отсчитывают найденное.
    pub start: Pose,
    /// Рамку поставил человек, а не взяли с прежнего пути.
    pub is_placed: bool,
}

/// Что починка заменит: кадры пути вместе с соседними, по которым сходятся стыки, и какие из них человек уже проверил. Хеш — отпечаток до последнего бита.
#[derive(Debug, PartialEq)]
pub struct Replaced<'a> {
    frames: &'a [PathPoint],
    checked: Vec<Time>,
}

impl Hash for Replaced<'_> {
    fn hash<Print: Hasher>(&self, print: &mut Print) {
        for frame in self.frames {
            frame.hash_exactly(print);
        }
        for moment in &self.checked {
            moment.ticks().hash(print);
        }
    }
}

impl Project {
    /// Прежний кусок пути на месте починки. Стал другим хоть один кадр — найденное ляжет уже не на то, что видел человек, когда просил. `None` — предмета нет.
    pub fn replaced_by(&self, repair: &TrackRepair) -> Option<Replaced<'_>> {
        let known = self.tracked_objects().get(repair.object)?;
        let span = repair.stretch.span;
        let checked = known.checked().iter().copied();
        Some(Replaced {
            frames: known
                .path()
                .points_within(known.path().with_neighbours(span)),
            checked: checked
                .filter(|at| span.start() <= *at && *at < span.end())
                .collect(),
        })
    }

    /// То же обо всём пути: его ищут заново целиком.
    pub fn replaced_whole(&self, object: ObjectId) -> Option<Replaced<'_>> {
        let known = self.tracked_objects().get(object)?;
        Some(Replaced {
            frames: known.path().points(),
            checked: known.checked().to_vec(),
        })
    }

    /// Кадр файла в момент монтажа `at` и часть файла, которую клип показывает. `None` — предмета на клипе нет или клип в этот момент не на экране.
    fn watched_at(&self, clip: ClipId, object: ObjectId, at: Time) -> Option<(Time, TimeSpan)> {
        let clip = self.clip(clip).filter(|clip| self.is_trackable(clip))?;
        let object = self.tracked_objects().get(object)?;
        let is_here = clip.timeline().contains(at) && clip.media_source() == Some(object.source());
        is_here.then(|| (clip.frame_moment_at(at), clip.source_range()))
    }

    /// Кусок пути вокруг момента монтажа `at`, который чинят.
    pub fn stretch_to_repair(&self, clip: ClipId, object: ObjectId, at: Time) -> Option<Stretch> {
        let (moment, watched) = self.watched_at(clip, object, at)?;
        let object = self.tracked_objects().get(object)?;
        Some(object.path().stretch_at(moment, watched, object.checked()))
    }

    /// Где чинить, если на монтаже смотрят на момент `at`. `moved` — куда поставили рамку в кадре проекта; `None` — её не трогали.
    pub fn spot_to_repair(
        &self,
        clip: ClipId,
        object: ObjectId,
        at: Time,
        moved: Option<Pose>,
        knowledge: &Knowledge,
    ) -> Option<RepairSpot> {
        let (drawn_at, watched) = self.watched_at(clip, object, at)?;
        let known = self.tracked_objects().get(object)?;
        let shown = self.object_on_clip(clip, known.path(), known.outline(), knowledge)?;
        Some(RepairSpot {
            object,
            drawn_at,
            watched,
            moved: moved.map(|moved| shown.pose_on_picture(at, &moved)),
        })
    }

    /// Что искать, чтобы это место починить. `None` — предмета уже нет или рамка негодная.
    pub fn track_repair(&self, spot: &RepairSpot) -> Option<TrackRepair> {
        let &RepairSpot {
            object,
            drawn_at,
            watched,
            moved,
        } = spot;
        let known = self.tracked_objects().get(object)?;
        let stretch = known.path().stretch_at(drawn_at, watched, known.checked());
        let start = moved.unwrap_or_else(|| known.path().pose_at(drawn_at));
        let first = known.outline();
        let outline = Outline {
            center: start.place,
            size: first.size.times(start.scale),
            rotation: first.rotation + start.rotation,
        };
        let around = known.path().with_neighbours(stretch.span);
        let span = match stretch.trust {
            // Уверенный путь поправили рукой: начало с прежним стыковать незачем, а конец сойдётся
            // с кадром, который человек уже проверил.
            Some(Trust::Sure) => TimeSpan::new(stretch.span.start(), around.end()),
            _ => around,
        };
        outline.is_sound().then_some(TrackRepair {
            object,
            stretch,
            source: known.source(),
            drawn_at,
            outline,
            span: TimeSpan::new(
                span.start().min(drawn_at),
                span.end().max(Time::from_ticks(drawn_at.ticks() + 1)),
            ),
            start,
            is_placed: moved.is_some(),
        })
    }

    /// Плохие места предмета на монтаже рядом с выделенным клипом: моменты, с которых они
    /// начинаются, по порядку.
    pub fn troubles_near(&self, near: ClipId, object: ObjectId) -> Vec<Time> {
        let known = self.clip(near).zip(self.tracked_objects().get(object));
        let Some((own, known)) = known else {
            return Vec::new();
        };
        let hosts = if own.media_source() == Some(known.source()) {
            vec![own]
        } else {
            self.clips_to_track(TrackFor::Follower(Follower::Clip(near)))
        };
        let spans = known
            .path()
            .troubles(self.is_surface_used(object), known.checked());
        let hosts = hosts
            .into_iter()
            .filter(|clip| clip.media_source() == Some(known.source()));
        let mut found: Vec<Time> = hosts
            .flat_map(|clip| {
                let shown = clip.source_range();
                spans.iter().filter_map(move |span| {
                    let start = span.start().max(shown.start());
                    let end = Time::from_ticks(span.end().min(shown.end()).ticks() - 1);
                    // У обратного хода плохое место начинается с последнего кадра.
                    let (first, last) = (clip.timeline_time_of(start), clip.timeline_time_of(end));
                    (start <= end).then(|| first.min(last).max(clip.start()))
                })
            })
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Путь предмета вместе с тем, что нашла починка. `None` — предмета уже нет.
    pub fn repaired_path(&self, repair: &TrackRepair, found: &MotionPath) -> Option<MotionPath> {
        let known = self.tracked_objects().get(repair.object)?;
        let patch = Patch {
            span: repair.stretch.span,
            found,
            start: repair.start,
            outline: known.outline(),
            beginning: match repair.stretch.trust {
                Some(Trust::Sure) => Beginning::Placed,
                _ => Beginning::Joined,
            },
        };
        known.path().mended(patch, repair.drawn_at)
    }
}

impl ObjectOnClip<'_> {
    /// Положение из кадра проекта на картинке файла: обратное к [`Self::pose_at`].
    fn pose_on_picture(&self, at: Time, pose: &Pose) -> Pose {
        self.picture_at(at).pose_to_picture(pose)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        keyframe::StyleParameter,
        mask::MaskVector,
        tracking::scene::{HIDDEN, OUTLINE, Scene, WIDTH, pose, seconds},
    };
    use std::hash::DefaultHasher;

    /// Рамку предмета сцены поставили сюда, и место просят починить.
    fn repair_of(scene: &Scene, at: Time, moved: Pose) -> Option<TrackRepair> {
        let (project, known) = (&scene.project, Knowledge::default());
        let spot = project.spot_to_repair(scene.clip, scene.object, at, Some(moved), &known)?;
        project.track_repair(&spot)
    }

    #[test]
    fn a_box_moved_on_a_scaled_clip_lands_on_the_picture() {
        let mut scene = Scene::new();
        let mut style = scene.project.clip(scene.clip).unwrap().style().clone();
        StyleParameter::Scale.write(&mut style, 50.0);
        StyleParameter::ScaleY.write(&mut style, 50.0);
        StyleParameter::PositionX.write(&mut style, 100.0);
        scene
            .project
            .set_clip_style(scene.clip, style, &Knowledge::default())
            .unwrap();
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
        let repair = repair_of(&scene, at, on_screen).unwrap();
        let outline = repair.outline;
        let away = outline.center.minus(known.place);
        assert!(away.x.hypot(away.y) < 1e-4, "{away:?}");
        assert!((outline.size.x - 0.1 * known.scale).abs() < 1e-4);
        assert!((outline.rotation - known.rotation).abs() < 1e-3);
        // Искать надо закрытый кусок и по кадру вокруг него.
        assert_eq!(repair.stretch.span.start(), seconds(HIDDEN.start));
        assert!(repair.span.start() < seconds(HIDDEN.start));
        assert!(repair.span.end() > seconds(HIDDEN.end));
    }

    #[test]
    fn a_repair_is_sewn_into_the_path_the_document_has_now() {
        let mut scene = Scene::new();
        let at = seconds(4.5);
        let moved = Pose {
            place: pose(4.5).place.times(WIDTH),
            ..pose(4.5)
        };
        let repair = repair_of(&scene, at, moved).unwrap();
        let found = (119..152).map(|frame| {
            let at = f64::from(frame) / 30.0;
            PathPoint {
                from: seconds(at),
                pose: Pose {
                    place: pose(at).place,
                    scale: pose(at).scale / pose(4.5).scale,
                    rotation: pose(at).rotation - pose(4.5).rotation,
                },
                surface: OUTLINE.corners_at(&pose(at)),
                is_surface_sure: true,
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
        scene
            .project
            .edit_tracking(remove, &Knowledge::default())
            .unwrap();
        assert!(scene.project.repaired_path(&repair, &found).is_none());
        assert!(repair_of(&scene, at, moved).is_none());
    }

    /// Заменяемое — это кадры самого куска и по одному с краёв. Правка любого из них меняет отпечаток, а кадры в стороне к починке не относятся.
    #[test]
    fn what_a_repair_replaces_is_known_to_a_frame() {
        let scene = Scene::new();
        let at = seconds(4.5);
        let repair = repair_of(&scene, at, pose(4.5)).unwrap();
        let print = |project: &Project| {
            let mut print = DefaultHasher::new();
            project.replaced_by(&repair).unwrap().hash(&mut print);
            print.finish()
        };
        let before = print(&scene.project);
        // Кадр `moved` сдвинули, кадр `checked` проверили.
        let after = |moved: Option<f64>, checked: Option<f64>| {
            let known = scene.project.tracked_objects().get(scene.object).unwrap();
            let mut points = known.path().points().to_vec();
            if let Some(moved) = moved {
                let index = points.partition_point(|point| point.from < seconds(moved));
                points[index].pose.place.y += 0.1;
            }
            let mend = super::super::TrackingEdit::Mend {
                object: scene.object,
                path: MotionPath::new(points).unwrap(),
                checked: checked.map(seconds),
            };
            let mut project = scene.project.clone();
            project.edit_tracking(mend, &Knowledge::default()).unwrap();
            print(&project)
        };
        assert_eq!(after(Some(2.0), Some(2.0)), before, "в стороне");
        assert_ne!(after(Some(4.5), None), before);
        assert_ne!(after(Some(HIDDEN.end), None), before, "первый за куском");
        assert_ne!(after(None, Some(4.5)), before, "кадр проверили");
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
