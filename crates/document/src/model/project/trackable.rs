//! Поиск предмета на монтаже: на каком клипе его обвели, где эта рамка на картинке файла и какую
//! часть файла смотреть. И обратно: где найденный предмет в кадре проекта.
use super::{
    Clip, ClipMotion, ClipSights, Follower, PictureSpot, Project, Track, sights::ShownPicture,
};
use crate::model::{
    ids::{ClipId, MediaId, ObjectId},
    knowledge::Knowledge,
    mask::MaskVector,
    media::MediaKind,
    time::{Time, TimeSpan},
    tracking::{
        Corners, MotionPath, Outline, Pose, SurfaceFit, SurfaceSight, TrackedObject, Trust,
        WhenHidden,
    },
};
use projection::Projection;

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

/// Какой из клипов с одним и тем же видео показывает предмет. Спрашивают здесь и едущие за предметом, и починка пути: показывать его на разных копиях ролика им нельзя.
pub(super) struct Showing<'a> {
    /// Клип, на котором предмет показали.
    shown_on: Option<ClipId>,
    /// Его дорожка: на ней же стоят и его половины после разреза. Пусто — клипа больше нет, и решает близость.
    home: Option<&'a Track>,
}

impl<'a> Showing<'a> {
    pub(super) fn of(tracks: &'a [Track], object: &TrackedObject) -> Self {
        let shown_on = object.shown_on();
        let shows = |track: &&Track| {
            let own = shown_on.and_then(|clip| track.clip(clip));
            own.is_some_and(|own| own.media_source() == Some(object.source()))
        };
        let home = tracks.iter().find(shows);
        Self { shown_on, home }
    }

    /// Меньше — вернее: сам клип, его соседи по дорожке, остальные. Между равными решает тот, кто спросил.
    pub(super) fn rank(&self, clip: ClipId) -> u8 {
        match self.home {
            Some(_) if self.shown_on == Some(clip) => 0,
            Some(home) if home.clip(clip).is_some() => 1,
            _ => 2,
        }
    }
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
    pub fn frame_moment_at(&self, at: Time) -> Time {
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
        let mut tracks = self.tracks().iter();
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
            // Кадр держится за то, что на нём самом.
            TrackFor::Follower(Follower::Frame(_)) => true,
            TrackFor::Follower(Follower::Clip(_) | Follower::LineEnd { .. }) => false,
        };
        if looks_at_itself {
            return Some(asking)
                .filter(|clip| self.is_trackable(clip))
                .into_iter()
                .collect();
        }
        let (above, below) = self.tracks().split_at(row);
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

    /// Лежит ли что-нибудь на поверхности этого предмета: тогда важно, верно ли найден наклон.
    pub fn is_surface_used(&self, object: ObjectId) -> bool {
        let mut clips = self.tracks().iter().flat_map(|track| track.clips());
        clips.any(|clip| {
            clip.follow()
                .is_some_and(|follow| follow.surface && follow.object == object)
        })
    }

    /// Предметы, которые показывают вместе с выделенным клипом: его собственные, а у титра и
    /// слоя — те, за которыми едут он сам и его маски.
    pub fn objects_shown_with(&self, clip: &Clip) -> Vec<&TrackedObject> {
        let own = clip.media_source().filter(|_| self.is_trackable(clip));
        let own = own.into_iter().flat_map(|source| self.objects.of(source));
        let mut found: Vec<&TrackedObject> = own.collect();
        let masks = clip.all_masks().filter_map(|(_, mask)| mask.follow());
        let ends = clip.shape().into_iter().flat_map(|shape| shape.ties());
        for follow in clip.follow().into_iter().chain(masks).chain(ends.flatten()) {
            let known = self.objects.get(follow.object).map(AsRef::as_ref);
            let is_new = |object: &&TrackedObject| found.iter().all(|it| it.id() != object.id());
            found.extend(known.filter(is_new));
        }
        found
    }

    /// Клип, на котором предмет видно рядом с выделенным: он сам или ближайшее по времени видео.
    pub fn host_near(&self, clip: ClipId, object: ObjectId, at: Time) -> Option<&Clip> {
        let known = self.objects.get(object)?;
        let source = known.source();
        let own = self.clip(clip)?;
        if own.media_source() == Some(source) && self.is_trackable(own) {
            return Some(own);
        }
        let others = self.clips_to_track(TrackFor::Follower(Follower::Clip(clip)));
        let showing = Showing::of(self.tracks(), known);
        others
            .into_iter()
            .filter(|clip| clip.media_source() == Some(source))
            .min_by_key(|clip| {
                let before = clip.start().ticks() - at.ticks();
                let away = before.max(at.ticks() - clip.end().ticks() + 1).max(0);
                (away, showing.rank(clip.id()))
            })
    }

    /// Рамка на картинке того клипа, который под ней виден. `None` — под рамкой нет видео.
    pub fn track_place(
        &self,
        subject: TrackFor,
        at: Time,
        drawn: DrawnBox,
        knowledge: &Knowledge,
    ) -> Option<TrackPlace> {
        let mut shown = self.pictures_to_track(subject, at, knowledge).into_iter();
        let (spot, outline) =
            shown.find_map(|spot| self.outline_on(&spot, drawn).map(|outline| (spot, outline)))?;
        self.place_on(subject, &spot, outline)
    }

    /// Рамка в долях картинки. `None` — её середина мимо картинки.
    fn outline_on(&self, spot: &PictureSpot, drawn: DrawnBox) -> Option<Outline> {
        let center = spot.on_picture(drawn.center)?;
        let picture = self.picture_size(spot.source)?;
        let pose = spot.pose_on_picture(drawn.center);
        Some(Outline {
            center,
            size: drawn.size.times(pose.scale / picture.x),
            rotation: pose.rotation,
        })
    }

    /// Титру хватит того, что видно под ним; предмету клипа и маске нужен весь клип.
    pub(super) fn span_to_track(
        &self,
        subject: TrackFor,
        host: &Clip,
        shown: &[&Clip],
    ) -> TimeSpan {
        let (TrackFor::Follower(Follower::Clip(follower))
        | TrackFor::Follower(Follower::LineEnd { clip: follower, .. })) = subject
        else {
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
        knowledge: &Knowledge,
    ) -> Option<ObjectOnClip<'_>> {
        let clip = self.clip(clip)?;
        Some(ObjectOnClip {
            clip,
            sights: self.sights_of(clip.id(), knowledge),
            path: path.clone(),
            outline: *outline,
            picture_width: self.picture_size(clip.media_source()?)?.x,
        })
    }

    /// Картинка файла при масштабе 100 %: она вписана в кадр материала.
    pub(super) fn picture_size(&self, source: MediaId) -> Option<MaskVector> {
        let picture = self.media_source(source)?.frame_size()?;
        let frame = self.settings().material_frame();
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
        let point = self.path.pose_at(self.clip.frame_moment_at(at));
        self.picture_at(at).pose_to_frame(&point)
    }

    pub(super) fn picture_at(&self, at: Time) -> ShownPicture {
        self.clip.picture_at(at, &self.sights, self.picture_width)
    }

    /// Углы рамки в кадре проекта вместе с наклоном предмета.
    pub fn tilted_corners_at(&self, at: Time) -> Corners {
        let source = self.clip.frame_moment_at(at);
        let corners = self.path.shown_surface(source, 0.0, WhenHidden::Continue);
        self.picture_at(at).corners_to_frame(corners)
    }

    /// Подтверждён ли наклон предмета в момент монтажа `at`.
    pub fn is_surface_sure_at(&self, at: Time) -> bool {
        self.path.is_surface_sure_at(self.clip.frame_moment_at(at))
    }

    /// Кадр файла, который виден в момент монтажа `at`.
    pub fn frame_from(&self, at: Time) -> Time {
        self.path.frame_from(self.clip.frame_moment_at(at))
    }

    /// Углы плоской поверхности в кадре проекта. `fitted` — где они стояли бы в первом кадре; без
    /// этого поверхность — сама рамка.
    pub fn surface_at(&self, at: Time, fitted: Option<Corners>) -> Option<Corners> {
        let sight = SurfaceSight {
            outline: self.outline.corners(),
            fitted,
            main: fitted,
            shown: self.tilted_corners_at(at),
        };
        sight.corners()
    }

    /// Контур предмета, каким его видит человек: углы поверхности вместе со всеми поправками. Пока
    /// углов никто не ставил, это рамка трекера.
    pub fn outline_at(&self, at: Time, fit: &SurfaceFit) -> Corners {
        let fitted = fit.at(self.frame_from(at));
        let surface = fitted.and_then(|corners| self.surface_at(at, Some(corners)));
        surface.unwrap_or_else(|| self.tilted_corners_at(at))
    }

    /// Середина этого контура: по ней рисуют путь предмета.
    pub fn middle_at(&self, at: Time, fit: &SurfaceFit) -> MaskVector {
        if fit.is_empty() {
            return self.pose_at(at).place;
        }
        let corners = self.outline_at(at, fit).0.into_iter();
        let sum = corners.fold(MaskVector::new(0.0, 0.0), MaskVector::plus);
        sum.times(0.25)
    }

    /// Обратное к [`Self::surface_at`]: углы, расставленные на кадре `at`, в первом кадре
    /// предмета. `None` — плоская поверхность так стоять не может.
    pub fn surface_from_frame(&self, at: Time, corners: Corners) -> Option<Corners> {
        let shown = self.tilted_corners_at(at);
        let to_first = Projection::between(&shown.into(), &self.outline.corners().into())?;
        let first = to_first.apply_quad(&corners.into())?;
        Corners::from(first).sound()
    }

    /// Углы рамки предмета, который стоит в кадре как `pose`, по часовой стрелке.
    pub fn corners_of(&self, pose: &Pose) -> [MaskVector; 4] {
        let on_frame = Outline {
            size: self.outline.size.times(self.picture_width),
            ..self.outline
        };
        on_frame.corners_at(pose).0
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
