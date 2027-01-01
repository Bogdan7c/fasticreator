//! Сцена для тестов: ролик, титр над ним и предмет с известным путём.
use super::*;
use crate::model::{
    clip_style::ClipStyle,
    ids::{ClipId, TrackId},
    knowledge::Knowledge,
    media::{MediaKind, MediaSourceSpec, MediaStreams},
    project::{ClipSpec, Project, Speed, TrackKind, TrackingEdit, TrackingOutcome},
    settings::FrameSize,
    shape::{LineEnd, Shape, ShapeKind},
    time::TimeRange,
};

/// Ширина кадра проекта и картинки: доля пути, умноженная на неё, — пиксели проекта.
pub const WIDTH: f32 = 1920.0;
/// Когда предмета не видно, в секундах файла.
pub const HIDDEN: std::ops::Range<f64> = 4.0..5.0;

pub fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

pub struct Scene {
    pub project: Project,
    /// Что о сцене посчитано. Сначала — ничего.
    pub knowledge: Knowledge,
    pub media: MediaId,
    pub video: TrackId,
    /// Ролик: первые десять секунд файла.
    pub clip: ClipId,
    /// Титр на то же время.
    pub title: ClipId,
    pub object: ObjectId,
}

/// Где предмет в момент файла: едет вправо и вниз, растёт и поворачивается.
pub fn pose(at: f64) -> Pose {
    let at = at as f32;
    Pose {
        place: MaskVector::new(-0.2 + 0.03 * at, 0.01 * at),
        scale: 1.0 + 0.1 * at,
        rotation: 3.0 * at,
    }
}

/// Рамка предмета в первом кадре.
pub const OUTLINE: Outline = Outline {
    center: MaskVector::new(-0.2, 0.0),
    size: MaskVector::new(0.1, 0.05),
    rotation: 0.0,
};

/// Двадцать секунд по тридцать кадров. Спрятанный предмет трекер потерял и стоит на месте.
pub fn path() -> MotionPath {
    let points = (0..600).map(|frame| {
        let at = f64::from(frame) / 30.0;
        let is_hidden = HIDDEN.contains(&at);
        let pose = pose(if is_hidden { HIDDEN.start } else { at });
        PathPoint {
            from: seconds(at),
            pose,
            surface: OUTLINE.corners_at(&pose),
            is_surface_sure: true,
            trust: if is_hidden {
                Trust::Hidden
            } else {
                Trust::Sure
            },
        }
    });
    MotionPath::new(points.collect()).unwrap()
}

/// Углы, которые видны, когда предмет в момент `at` отворачивается от камеры правым краем.
pub fn tilted_corners(at: f64) -> Corners {
    let [a, b, c, d] = OUTLINE.corners_at(&pose(at)).0;
    let away = 0.02 * at as f32;
    Corners([a, b.toward(c, away), c.toward(b, away), d])
}

pub fn object_spec(source: MediaId) -> ObjectSpec {
    ObjectSpec {
        name: "Car".to_owned(),
        source,
        drawn_at: Time::ZERO,
        outline: OUTLINE,
        surface: SurfaceFit::default(),
        path: path(),
        checked: Vec::new(),
        made_from: None,
        shown_on: None,
    }
}

impl Scene {
    pub fn new() -> Self {
        let mut project = Project::new(Default::default());
        let knowledge = Knowledge::default();
        let frame = FrameSize::new(WIDTH as u32, 1080).unwrap();
        project.set_settings(project.settings().with_frame_size(frame));
        let spec = MediaSourceSpec::new(
            "car.mp4",
            MediaStreams::only(MediaKind::Video),
            seconds(20.0),
        );
        let spec = spec
            .with_video_frame_size(frame)
            .with_path("/media/car.mp4");
        let media = project.add_source(spec).unwrap();
        let titles = project.add_track(TrackKind::Text, "T1");
        let video = project.add_track(TrackKind::Video, "V1");
        let range = TimeRange::new(seconds(0.0), seconds(10.0)).unwrap();
        let clip = ClipSpec::media("car", media, range, Time::ZERO, Speed::NORMAL);
        let clip = project.add_clip(video, clip).unwrap();
        let title = ClipSpec::text("title", "Hello", range);
        let title = project.add_clip(titles, title).unwrap();
        let added = project.edit_tracking(
            TrackingEdit::Add {
                object: Box::new(object_spec(media)),
                attach: None,
                at: Time::ZERO,
                lay: None,
                when_hidden: crate::model::tracking::WhenHidden::default(),
            },
            &knowledge,
        );
        let Ok(TrackingOutcome::Added(object)) = added else {
            panic!("{added:?}");
        };
        Self {
            project,
            knowledge,
            media,
            video,
            clip,
            title,
            object,
        }
    }

    /// Тот же предмет, но он ещё и отворачивается от камеры.
    pub fn tilting() -> Self {
        let mut scene = Self::new();
        let mut points = path().points().to_vec();
        for (frame, point) in points.iter_mut().enumerate() {
            point.surface = tilted_corners(frame as f64 / 30.0);
        }
        let mend = TrackingEdit::Mend {
            object: scene.object,
            path: MotionPath::new(points).unwrap(),
            checked: None,
        };
        scene.project.edit_tracking(mend, &scene.knowledge).unwrap();
        scene
    }

    /// Привязывает титр к предмету в момент `at`.
    pub fn follow_from(&mut self, at: f64, change: impl FnOnce(&mut Follow)) {
        use crate::model::project::Follower;
        let follower = Follower::Clip(self.title);
        let at = seconds(at);
        let follow = self
            .project
            .follow_from_here(follower, self.object, at, &self.knowledge);
        let mut follow = follow.unwrap();
        follow.smoothing = 0.0;
        change(&mut follow);
        let edit = TrackingEdit::Follow {
            clip: self.title,
            follow: Some(follow),
            seen_at: at,
        };
        self.project.edit_tracking(edit, &self.knowledge).unwrap();
    }

    /// Стрелка поверх ролика, от левой части кадра к его середине.
    pub fn add_arrow(&mut self) -> ClipId {
        let track = self.project.add_track(TrackKind::Text, "Lines");
        let range = TimeRange::new(seconds(0.0), seconds(10.0)).unwrap();
        let frame = self.project.settings().frame_size();
        let from = MaskVector::new(-600.0, 200.0);
        let shape = Shape::between(ShapeKind::Arrow, frame, from, MaskVector::ZERO);
        let (shape, middle) = shape.centered();
        let mut style = ClipStyle::default();
        style.put_middle(middle);
        let spec = ClipSpec::shape(shape, range).with_style(style);
        self.project.add_clip(track, spec).unwrap()
    }

    /// Привязывает конец линии к предмету в момент `at`.
    pub fn hold_end(&mut self, clip: ClipId, end: LineEnd, at: f64) {
        use crate::model::project::Follower;
        let at = seconds(at);
        let follower = Follower::LineEnd { clip, end };
        let follow = self
            .project
            .follow_from_here(follower, self.object, at, &self.knowledge);
        let follow = Follow {
            smoothing: 0.0,
            ..follow.unwrap()
        };
        let edit = TrackingEdit::HoldEnd {
            clip,
            end,
            follow: Some(follow),
            seen_at: at,
        };
        self.project.edit_tracking(edit, &self.knowledge).unwrap();
    }

    /// Где конец линии стоит в кадре.
    pub fn end_at(&self, clip: ClipId, end: LineEnd, at: f64) -> MaskVector {
        let sights = self.project.sights_of(clip, &self.knowledge);
        let clip = self.project.clip(clip).unwrap();
        let at = seconds(at);
        let own = clip.shape().unwrap().end_at(end, clip.local_time(at));
        let shifts = clip.held_ends_at(at, &sights).shifts;
        let place = own.plus(shifts.ends[end as usize]);
        clip.shown_style_at(at, &sights).on_frame(place)
    }

    /// Вид титра на экране.
    pub fn title_at(&self, at: f64) -> crate::model::clip_style::ClipStyle {
        let sights = self.project.sights_of(self.title, &self.knowledge);
        let title = self.project.clip(self.title).unwrap();
        title.shown_style_at(seconds(at), &sights)
    }
}
