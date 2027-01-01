//! Что лежит под точкой кадра. Какое из нескольких лиц, что считать фоном и какой из предметов имели в виду, решают здесь одинаково для подсветки под рукой и для службы.
use super::super::search::Subject;
use crate::model::{mask::MaskVector, project::PictureSpot, tracking::Corners};
use media_engine::{
    cutouts::{Answer, Candidate, tidied},
    faces::Face,
    facets::Facets,
};

/// Цель: что это и где оно на картинке файла.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub subject: Subject,
    /// Углы в долях ширины картинки от её середины. У предмета — рамка вокруг его очертаний.
    pub on_picture: Corners,
    /// Какое из прочтений сети это было: по нему вырезание возьмёт именно этот предмет. `None` — вопрос был ясный или это не предмет.
    pub reading: Option<u8>,
}

impl Target {
    /// Самое маленькое лицо под точкой `at` кадра проекта: в обнимку рамки перекрываются.
    pub fn face(spot: &PictureSpot, at: MaskVector, faces: &[Face]) -> Option<Self> {
        let seen = faces.iter().map(|face| {
            let on_picture = spot.corners_of(face.corner, face.size);
            (on_picture, spot.on_frame(on_picture))
        });
        Some(Self {
            subject: Subject::Face,
            on_picture: Corners::smallest_around(seen, at)?,
            reading: None,
        })
    }

    /// Предмет, который скорее всего имели в виду.
    pub fn object(spot: &PictureSpot, answer: &Answer, background: &Background) -> Option<Self> {
        let (things, likely) = background.things_of(answer);
        Self::of_thing(spot, things.get(likely)?)
    }

    fn of_thing(spot: &PictureSpot, thing: &Candidate) -> Option<Self> {
        // Соринки в стороне от предмета растянули бы рамку.
        let [left, top, right, bottom] = tidied(&thing.silhouette).bounds()?;
        Some(Self {
            subject: Subject::Object,
            on_picture: spot.corners_of([left, top], [right - left, bottom - top]),
            reading: thing.reading.map(|reading| reading.number()),
        })
    }

    /// Предмет, очертания которого уже на кадре проекта: так его видит рука.
    pub fn outlined(
        spot: &PictureSpot,
        outline: impl IntoIterator<Item = MaskVector>,
        reading: Option<u8>,
    ) -> Option<Self> {
        let shares = outline.into_iter().map(|point| spot.share_near(point));
        let sides = shares.fold(None, |known: Option<[f32; 4]>, [x, y]| {
            let [left, top, right, bottom] = known.unwrap_or([x, y, x, y]);
            Some([left.min(x), top.min(y), right.max(x), bottom.max(y)])
        });
        let [left, top, right, bottom] = sides?;
        Some(Self {
            subject: Subject::Object,
            on_picture: spot.corners_of([left, top], [right - left, bottom - top]),
            reading,
        })
    }

    pub fn surface(facets: &Facets) -> Option<Self> {
        Some(Self {
            subject: Subject::Surface,
            on_picture: Corners::from(facets.likely()?.corners).sound()?,
            reading: None,
        })
    }
}

/// Что считать фоном. Стена и небо тоже получают силуэт, но целятся не в них.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Background {
    /// Отличать ли его вообще.
    pub is_skipped: bool,
    /// Что занимает большую долю картинки, то фон.
    pub from: f32,
}

impl Background {
    /// Так близко к краю картинки очертания уже считаются доходящими до него: сеть недотягивает на клетку-другую.
    const NEAR_EDGE: f32 = 0.015;

    /// `area` — доля картинки, `sides` — левый, верхний, правый и нижний край в её долях.
    pub fn is_it(&self, area: f64, sides: [f32; 4]) -> bool {
        let [left, top, right, bottom] = sides;
        let low = [left, top].map(|side| side <= Self::NEAR_EDGE);
        let high = [right, bottom].map(|side| side >= 1.0 - Self::NEAR_EDGE);
        let touched = low.into_iter().chain(high).filter(|it| *it).count();
        // Человек крупным планом тоже доходит до низа и до обоих боков, а до верха вместе с ними — только фон.
        let surrounds = low[1] && touched >= 3;
        self.is_skipped && (area > f64::from(self.from) || surrounds)
    }

    /// Предметы ответа без фона, от маленького к большому, и номер самого вероятного среди них.
    pub fn things_of<'a>(&self, answer: &'a Answer) -> (Vec<&'a Candidate>, usize) {
        let is_thing = |candidate: &Candidate| {
            let silhouette = &candidate.silhouette;
            let sides = silhouette.extent().zip(silhouette.bounds());
            sides.is_some_and(|(extent, sides)| !self.is_it(extent.area, sides))
        };
        let things = answer.found.iter().enumerate();
        let things: Vec<_> = things.filter(|(_, own)| is_thing(own)).collect();
        let likely = things.iter().rposition(|(at, _)| *at <= answer.likely);
        let things = things.into_iter().map(|(_, own)| own).collect();
        (things, likely.unwrap_or(0))
    }
}
