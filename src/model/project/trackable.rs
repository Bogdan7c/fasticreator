//! Поиск предмета на монтаже: на каком клипе его обвели, где эта рамка на картинке файла и какую
//! часть файла смотреть. И обратно: где найденный предмет в кадре проекта.
use super::{Clip, ClipMotion, ClipSights, Follower, Project};
use crate::model::{
    ids::{ClipId, MediaId, ObjectId},
    mask::{MaskAnchor, MaskPlane, MaskVector},
    media::MediaKind,
    time::{Time, TimeSpan},
    tracking::{MotionPath, Outline, Pose, TrackedObject, Trust, WhenHidden},
};

/// Для чего ищут предмет.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackFor {
    /// Пока ни для чего: предмет останется в списке клипа.
    Clip(ClipId),
    /// Чтобы за ним ехал титр, клип или маска.
    Follower(Follower),
}

impl TrackFor {
    /// Клип, у которого попросили поиск.
    pub const fn clip(self) -> ClipId {
        match self {
            Self::Clip(clip) => clip,
            Self::Follower(follower) => follower.clip(),
        }
    }

    pub const fn follower(self) -> Option<Follower> {
        match self {
            Self::Clip(_) => None,
            Self::Follower(follower) => Some(follower),
        }
    }
}

/// Рамка, нарисованная в кадре проекта, в его пикселях от середины.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawnBox {
    pub center: MaskVector,
    pub size: MaskVector,
}

/// Что и где искать.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackPlace {
    pub clip: ClipId,
    pub source: MediaId,
    pub drawn_at: Time,
    pub outline: Outline,
    /// Часть файла, которая нужна монтажу.
    pub span: TimeSpan,
}

/// Предмет на клипе, который его показывает.
#[derive(Debug, Clone)]
pub struct ObjectOnClip<'a> {
    clip: &'a Clip,
    pub(super) sights: ClipSights,
    path: MotionPath,
    outline: Outline,
    pub(super) picture_width: f32,
}

impl Clip {
    /// Момент файла, кадр которого виден в момент монтажа `at`.
    pub(super) fn frame_moment_at(&self, at: Time) -> Time {
        let source = self.source_time_at(at);
        match self.motion() {
            // Конец материала клипу уже не принадлежит: назад он идёт с предыдущего кадра.
            ClipMotion::Reverse => Time::from_ticks(source.ticks() - 1),
            ClipMotion::Forward | ClipMotion::Hold => source,
        }
    }
}

impl Project {
    /// Можно ли искать предметы на этом клипе: нужна живая картинка из файла.
    pub fn is_trackable(&self, clip: &Clip) -> bool {
        let source = clip.media_source().and_then(|id| self.media_source(id));
        clip.stream() == MediaKind::Video
            && clip.motion() != ClipMotion::Hold
            && source.is_some_and(|source| !source.is_still() && source.frame_size().is_some())
    }

    /// Клипы, на которых можно искать: сначала ближний слой под тем, кто просит, затем верхние.
    pub fn clips_to_track(&self, subject: TrackFor) -> Vec<&Clip> {
        let own = subject.clip();
        let mut tracks = self.tracks.iter();
        let Some(row) = tracks.position(|track| track.clip(own).is_some()) else {
            return Vec::new();
        };
        let Some(asking) = self.clip(own) else {
            return Vec::new();
        };
        let looks_at_itself = match subject {
            TrackFor::Clip(_) => true,
            // Маска на картинке файла знает только предметы этого файла.
            TrackFor::Follower(Follower::Mask { .. }) => asking.media_source().is_some(),
            TrackFor::Follower(Follower::Clip(_)) => false,
        };
        if looks_at_itself {
            return Some(asking)
                .filter(|clip| self.is_trackable(clip))
                .into_iter()
                .collect();
        }
        let (above, below) = self.tracks.split_at(row);
        let near = asking.timeline();
        below
            .iter()
            .chain(above.iter().rev())
            .filter(|track| track.visible())
            .flat_map(|track| track.clips())
            .filter(|clip| clip.id() != own && clip.enabled())
            .filter(|clip| clip.start() < near.end() && near.start() < clip.end())
            .filter(|clip| self.is_trackable(clip))
            .collect()
    }

    /// Уже отслеженные предметы, за которыми может поехать `follower`.
    pub fn objects_near(&self, follower: Follower) -> Vec<&TrackedObject> {
        let mut found: Vec<&TrackedObject> = Vec::new();
        for clip in self.clips_to_track(TrackFor::Follower(follower)) {
            let Some(source) = clip.media_source() else {
                continue;
            };
            for object in self.objects.of(source) {
                if !found.iter().any(|known| known.id() == object.id()) {
                    found.push(object);
                }
            }
        }
        found
    }

    /// Предметы, которые показывают вместе с выделенным клипом: его собственные, а у титра и
    /// слоя — те, за которыми едут он сам и его маски.
    pub fn objects_shown_with(&self, clip: &Clip) -> Vec<&TrackedObject> {
        let own = clip.media_source().filter(|_| self.is_trackable(clip));
        let own = own.into_iter().flat_map(|source| self.objects.of(source));
        let mut found: Vec<&TrackedObject> = own.collect();
        let masks = clip.all_masks().filter_map(|(_, mask)| mask.follow());
        for follow in clip.follow().into_iter().chain(masks) {
            let known = self.objects.get(follow.object).map(AsRef::as_ref);
            let is_new = |object: &&TrackedObject| found.iter().all(|it| it.id() != object.id());
            found.extend(known.filter(is_new));
        }
        found
    }

    /// Клип, на котором предмет видно рядом с выделенным: он сам или ближайшее по времени видео.
    pub fn host_near(&self, clip: ClipId, object: ObjectId, at: Time) -> Option<&Clip> {
        let source = self.objects.get(object)?.source();
        let own = self.clip(clip)?;
        if own.media_source() == Some(source) && self.is_trackable(own) {
            return Some(own);
        }
        let others = self.clips_to_track(TrackFor::Follower(Follower::Clip(clip)));
        others
            .into_iter()
            .filter(|clip| clip.media_source() == Some(source))
            .min_by_key(|clip| {
                let before = clip.start().ticks() - at.ticks();
                before.max(at.ticks() - clip.end().ticks() + 1).max(0)
            })
    }

    /// Рамка на картинке того клипа, который под ней виден. `None` — под рамкой нет видео.
    pub fn track_place(&self, subject: TrackFor, at: Time, drawn: DrawnBox) -> Option<TrackPlace> {
        let candidates = self.clips_to_track(subject);
        let mut shown = candidates
            .iter()
            .filter(|clip| clip.timeline().contains(at));
        let (clip, outline) = shown.find_map(|clip| {
            let outline = self.outline_on(clip, at, drawn)?;
            Some((*clip, outline))
        })?;
        let source = clip.media_source()?;
        let drawn_at = clip.frame_moment_at(at);
        let span = self.span_to_track(subject, clip, &candidates);
        Some(TrackPlace {
            clip: clip.id(),
            source,
            drawn_at,
            outline,
            // Из-за округления скорости кадр с рамкой мог оказаться на тик за краем.
            span: TimeSpan::new(
                span.start().min(drawn_at),
                span.end().max(Time::from_ticks(drawn_at.ticks() + 1)),
            ),
        })
    }

    /// Рамка в долях картинки. `None` — её середина мимо картинки.
    fn outline_on(&self, clip: &Clip, at: Time, drawn: DrawnBox) -> Option<Outline> {
        let picture = self.picture_size(clip.media_source()?)?;
        let look = clip.shown_style_at(at, &self.sights_of(clip.id()));
        let pose = MaskPlane::new(MaskAnchor::Clip, &look).pose_on(&Pose {
            place: drawn.center,
            scale: 1.0,
            rotation: 0.0,
        });
        let is_inside =
            pose.place.x.abs() * 2.0 <= picture.x && pose.place.y.abs() * 2.0 <= picture.y;
        let share = 1.0 / picture.x;
        is_inside.then_some(Outline {
            center: pose.place.times(share),
            size: drawn.size.times(pose.scale * share),
            rotation: pose.rotation,
        })
    }

    /// Титру хватит того, что видно под ним; предмету клипа и маске нужен весь клип.
    fn span_to_track(&self, subject: TrackFor, host: &Clip, shown: &[&Clip]) -> TimeSpan {
        let TrackFor::Follower(Follower::Clip(follower)) = subject else {
            return host.source_range();
        };
        let Some(range) = self.clip(follower).map(Clip::timeline) else {
            return host.source_range();
        };
        // Ролик под титром могли разрезать: нужны все его куски.
        let pieces = shown
            .iter()
            .filter(|clip| clip.media_source() == host.media_source());
        let ends = pieces.flat_map(|clip| {
            [
                clip.source_time_at(clip.start().max(range.start())),
                clip.source_time_at(clip.end().min(range.end())),
            ]
        });
        let (first, last) = ends.fold((None, None), |(first, last), end: Time| {
            (
                Some(first.map_or(end, |known: Time| known.min(end))),
                Some(last.map_or(end, |known: Time| known.max(end))),
            )
        });
        match (first, last) {
            (Some(first), Some(last)) => TimeSpan::new(first, last),
            _ => host.source_range(),
        }
    }

    /// Предмет с путём `path` на клипе, который его показывает. Путь мог ещё и не попасть в
    /// документ: так видно, как идёт поиск.
    pub fn object_on_clip(
        &self,
        clip: ClipId,
        path: &MotionPath,
        outline: &Outline,
    ) -> Option<ObjectOnClip<'_>> {
        let clip = self.clip(clip)?;
        Some(ObjectOnClip {
            clip,
            sights: self.sights_of(clip.id()),
            path: path.clone(),
            outline: *outline,
            picture_width: self.picture_size(clip.media_source()?)?.x,
        })
    }

    /// Картинка файла, вписанная в кадр проекта.
    fn picture_size(&self, source: MediaId) -> Option<MaskVector> {
        let picture = self.media_source(source)?.frame_size()?;
        let frame = self.settings.frame_size();
        let (width, height) = (picture.width() as f32, picture.height() as f32);
        let fit = (frame.width() as f32 / width).min(frame.height() as f32 / height);
        Some(MaskVector::new(width * fit, height * fit))
    }

    /// Ширина картинки файла, вписанной в кадр проекта.
    pub(super) fn picture_width(&self, object: &TrackedObject) -> Option<f32> {
        Some(self.picture_size(object.source())?.x)
    }
}

impl ObjectOnClip<'_> {
    /// Предмет в кадре проекта в момент монтажа `at`.
    pub fn pose_at(&self, at: Time) -> Pose {
        let source = self.clip.frame_moment_at(at);
        let point = self.path.sight_at(source, 0.0, WhenHidden::Continue).pose;
        let look = self.clip.shown_style_at(at, &self.sights);
        MaskPlane::new(MaskAnchor::Clip, &look).pose_to_frame(&Pose {
            place: point.place.times(self.picture_width),
            ..point
        })
    }

    /// Углы рамки предмета, который стоит в кадре как `pose`, по часовой стрелке.
    pub fn corners_of(&self, pose: &Pose) -> [MaskVector; 4] {
        let half = self
            .outline
            .size
            .times(self.picture_width * pose.scale / 2.0);
        let turn = pose.rotation + self.outline.rotation;
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| {
            let corner = MaskVector::new(half.x * x, half.y * y);
            pose.place.plus(corner.turned(turn))
        })
    }

    /// Насколько трекер уверен в момент монтажа `at`. `None` — там предмет не искали.
    pub fn trust_at(&self, at: Time) -> Option<Trust> {
        self.path.trust_at(self.clip.frame_moment_at(at))
    }

    pub const fn clip(&self) -> &Clip {
        self.clip
    }
}

#[cfg(test)]
#[path = "trackable_tests.rs"]
mod tests;
