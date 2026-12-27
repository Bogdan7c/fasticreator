//! Картинка файла на экране в один момент: что под рукой, если смотреть глазами файла.
use super::{Clip, Project, TrackFor, TrackKind, TrackPlace, sights::ShownPicture};
use crate::model::{
    clip_style::CropInsets,
    ids::{ClipId, MediaId, ObjectId},
    knowledge::Knowledge,
    mask::MaskVector,
    time::{Time, TimeSpan},
    tracking::{Corners, Outline, Pose},
};

/// Кадр файла, который показывает клип, и его место в кадре проекта.
#[derive(Debug, Clone, PartialEq)]
pub struct PictureSpot {
    pub clip: ClipId,
    pub source: MediaId,
    /// Какой кадр файла виден.
    pub moment: Time,
    shown: ShownPicture,
    /// Высота картинки, делённая на ширину.
    aspect: f32,
}

impl PictureSpot {
    /// Ширина картинки, делённая на высоту.
    pub fn wideness(&self) -> f32 {
        1.0 / self.aspect
    }

    /// Точка кадра проекта в долях ширины картинки. `None` — мимо картинки.
    pub fn on_picture(&self, place: MaskVector) -> Option<MaskVector> {
        let place = self.pose_on_picture(place).place;
        let is_inside = place.x.abs() <= 0.5 && place.y.abs() * 2.0 <= self.aspect;
        is_inside.then_some(place)
    }

    pub(super) fn pose_on_picture(&self, place: MaskVector) -> Pose {
        self.shown.pose_to_picture(&Pose {
            place,
            scale: 1.0,
            rotation: 0.0,
        })
    }

    /// Точка кадра проекта в долях сторон картинки. `None` — мимо картинки.
    pub fn share_at(&self, place: MaskVector) -> Option<[f32; 2]> {
        self.on_picture(place).map(|place| self.share_of(place))
    }

    /// То же, но точка мимо картинки встаёт на её край.
    pub fn share_near(&self, place: MaskVector) -> [f32; 2] {
        let place = self.pose_on_picture(place).place;
        self.share_of(place).map(|share| share.clamp(0.0, 1.0))
    }

    fn share_of(&self, place: MaskVector) -> [f32; 2] {
        [place.x + 0.5, place.y / self.aspect + 0.5]
    }

    /// Где на кадре проекта точка, заданная в долях сторон картинки.
    pub fn place_of(&self, [x, y]: [f32; 2]) -> MaskVector {
        let place = MaskVector::new(x - 0.5, (y - 0.5) * self.aspect);
        self.on_frame(Corners([place; 4])).0[0]
    }

    /// Положение на кадре проекта — в отсчёте масок, приклеенных к клипу.
    pub fn on_clip(&self, pose: &Pose) -> Pose {
        self.shown.pose_on_clip(pose)
    }

    /// Углы прямоугольника, заданного углом и размером в долях сторон картинки.
    pub fn corners_of(&self, corner: [f32; 2], size: [f32; 2]) -> Corners {
        let at = |across: f32, down: f32| {
            MaskVector::new(
                corner[0] + size[0] * across - 0.5,
                (corner[1] + size[1] * down - 0.5) * self.aspect,
            )
        };
        Corners([at(0.0, 0.0), at(1.0, 0.0), at(1.0, 1.0), at(0.0, 1.0)])
    }

    /// Углы на картинке — в кадре проекта.
    pub fn on_frame(&self, corners: Corners) -> Corners {
        self.shown.corners_to_frame(corners)
    }

    /// Рамка, по которой трекер будет держать поверхность. Часть за краем картинки ему не видна.
    pub fn outline_of(&self, surface: Corners) -> Option<Outline> {
        let edge = MaskVector::new(0.5, self.aspect / 2.0);
        let is_whole = surface
            .0
            .iter()
            .all(|corner| corner.x.abs() <= edge.x && corner.y.abs() <= edge.y);
        if is_whole {
            // Рамка накрывает поверхность на картинке, а перспектива сдвинула её середину к дальнему
            // краю.
            let [a, b, c, d] = surface.0;
            let center = a.plus(b).plus(c).plus(d).times(0.25);
            return surface
                .straightened()
                .map(|flat| Outline { center, ..flat });
        }
        let inside = surface.map(|corner| {
            MaskVector::new(
                corner.x.clamp(-edge.x, edge.x),
                corner.y.clamp(-edge.y, edge.y),
            )
        });
        let ends = |axis: fn(&MaskVector) -> f32| {
            let numbers = inside.0.iter().map(axis);
            let start = |(low, high): (f32, f32), number: f32| (low.min(number), high.max(number));
            numbers.fold((f32::MAX, f32::MIN), start)
        };
        let ((left, right), (top, bottom)) = (ends(|corner| corner.x), ends(|corner| corner.y));
        let outline = Outline {
            center: MaskVector::new((left + right) / 2.0, (top + bottom) / 2.0),
            size: MaskVector::new(right - left, bottom - top),
            rotation: 0.0,
        };
        outline.is_sound().then_some(outline)
    }
}

impl Project {
    /// Картинки, на которых можно искать предмет в момент `at`. Ближняя к тому, кто просит, первая.
    pub fn pictures_to_track(
        &self,
        subject: TrackFor,
        at: Time,
        knowledge: &Knowledge,
    ) -> Vec<PictureSpot> {
        let shown = self.clips_to_track(subject).into_iter();
        shown
            .filter(|clip| clip.timeline().contains(at))
            .filter_map(|clip| self.picture_spot(clip, at, knowledge))
            .collect()
    }

    /// Все видимые картинки из файлов в момент `at`, верхняя первая. По ним выбирают, за чем поедет то, чего в монтаже
    /// ещё нет.
    pub fn pictures_shown(&self, at: Time, knowledge: &Knowledge) -> Vec<PictureSpot> {
        let tracks = self.tracks().iter().filter(|track| track.visible());
        tracks
            .flat_map(|track| track.clips())
            .filter(|clip| clip.enabled() && clip.timeline().contains(at))
            .filter(|clip| self.is_trackable(clip))
            .filter_map(|clip| self.picture_spot(clip, at, knowledge))
            .collect()
    }

    /// Верхний клип с картинкой, который виден в точке `place`. Титры и слои с правками не в счёт: они лежат поверх
    /// всего кадра.
    pub fn picture_under(
        &self,
        at: Time,
        place: MaskVector,
        knowledge: &Knowledge,
    ) -> Option<ClipId> {
        let tracks = self.tracks().iter();
        let mut clips = tracks
            .filter(|track| track.visible() && track.kind() == TrackKind::Video)
            .flat_map(|track| track.clips())
            .filter(|clip| clip.enabled() && !clip.is_adjustment())
            .filter(|clip| clip.timeline().contains(at));
        clips
            .find(|clip| self.shows(clip, at, place, knowledge))
            .map(|clip| clip.id())
    }

    /// Закрывает ли картинка клипа весь кадр, пока на неё не поставили движение. Вывеске в углу и
    /// вырезанному предмету беречь край кадра незачем: он и так виден вокруг них.
    pub(super) fn fills_frame(&self, clip: &Clip, knowledge: &Knowledge) -> bool {
        // Углы чуть внутри кадра: у картинки ровно в кадр они спорили бы с округлением.
        const NEAR_CORNER: f32 = 0.499;
        let frame = self.settings().frame_size();
        let (x, y) = (
            frame.width() as f32 * NEAR_CORNER,
            frame.height() as f32 * NEAR_CORNER,
        );
        let corners = [(-x, -y), (x, -y), (x, y), (-x, y)].map(|(x, y)| MaskVector::new(x, y));
        // Вокруг деталей графики и группы и так виден нижний слой.
        let is_drawn = clip.compound().is_some_and(|it| self.is_graphic(it));
        !clip.is_group()
            && !is_drawn
            && clip.style().crop() == CropInsets::NONE
            && corners
                .into_iter()
                .all(|corner| self.shows(clip, clip.start(), corner, knowledge))
    }

    /// Попадает ли точка кадра в картинку клипа.
    fn shows(&self, clip: &Clip, at: Time, place: MaskVector, knowledge: &Knowledge) -> bool {
        let frame = self.settings().material_frame();
        // Составной клип снят в кадре материала.
        let whole = MaskVector::new(frame.width() as f32, frame.height() as f32);
        let own = clip.media_source().and_then(|id| self.picture_size(id));
        let sights = self.sights_of(clip.id(), knowledge);
        let shape = clip.shape_area(at, &sights);
        let size = shape.map(|area| area.size).or(own).unwrap_or(whole);
        let shown = clip.picture_at(at, &sights, size.x);
        let pose = shown.pose_on_clip(&Pose {
            place,
            scale: 1.0,
            rotation: 0.0,
        });
        let middle = shape.map_or(MaskVector::ZERO, |area| area.center);
        let away = pose.place.minus(middle);
        away.x.abs() * 2.0 <= size.x && away.y.abs() * 2.0 <= size.y
    }

    /// Картинка самого клипа в момент `at`. `None` — клипа там нет или у него нет своего файла.
    pub fn own_picture(
        &self,
        clip: ClipId,
        at: Time,
        knowledge: &Knowledge,
    ) -> Option<PictureSpot> {
        let clip = self.clip(clip)?;
        let is_shown = clip.timeline().contains(at);
        self.picture_spot(clip, at, knowledge).filter(|_| is_shown)
    }

    /// Картинка, на которой предмет видно рядом с выделенным клипом.
    pub fn picture_with(
        &self,
        near: ClipId,
        object: ObjectId,
        at: Time,
        knowledge: &Knowledge,
    ) -> Option<PictureSpot> {
        let host = self.host_near(near, object, at)?;
        let is_shown = host.timeline().contains(at);
        self.picture_spot(host, at, knowledge).filter(|_| is_shown)
    }

    fn picture_spot(&self, clip: &Clip, at: Time, knowledge: &Knowledge) -> Option<PictureSpot> {
        let source = clip.media_source()?;
        let picture = self.picture_size(source)?;
        Some(PictureSpot {
            clip: clip.id(),
            source,
            moment: clip.frame_moment_at(at),
            shown: clip.picture_at(at, &self.sights_of(clip.id(), knowledge), picture.x),
            aspect: picture.y / picture.x,
        })
    }

    /// Заказ на рамку `outline` картинки: какую часть файла надо просмотреть.
    pub fn place_on(
        &self,
        subject: TrackFor,
        spot: &PictureSpot,
        outline: Outline,
    ) -> Option<TrackPlace> {
        let candidates = self.clips_to_track(subject);
        let span = self.span_to_track(subject, self.clip(spot.clip)?, &candidates);
        Some(TrackPlace {
            clip: spot.clip,
            source: spot.source,
            drawn_at: spot.moment,
            outline,
            // Из-за округления скорости кадр с рамкой мог оказаться на тик за краем.
            span: TimeSpan::new(
                span.start().min(spot.moment),
                span.end().max(Time::from_ticks(spot.moment.ticks() + 1)),
            ),
        })
    }
}
