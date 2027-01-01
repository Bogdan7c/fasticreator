//! Поверхность предмета: где на экране её углы и как на неё ложится привязанное.
//!
//! Привязанное не хранит перспективу у себя. Его ручки описывают плоскую картинку, какой она была
//! в момент привязки, а наклон добавляется последним и целиком считается отсюда.
use super::{Outline, Pose};
use crate::model::mask::MaskVector;
use projection::{Projection, Quad};

/// Четыре угла по часовой стрелке от левого верхнего.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corners(pub [MaskVector; 4]);

essence::essence! { struct Corners(own) }

impl Corners {
    /// `None` — плоская поверхность так выглядеть не может.
    pub fn sound(self) -> Option<Self> {
        Quad::from(self).is_visible_plane().then_some(self)
    }

    pub fn map(self, change: impl FnMut(MaskVector) -> MaskVector) -> Self {
        Self(self.0.map(change))
    }

    /// Самый маленький из тех, чей вписанный овал накрывает точку: рамки вокруг лиц в обнимку перекрываются, а углы рамки — уже фон. Ищут среди вторых, отвечают первым из пары.
    pub fn smallest_around<Named>(
        all: impl IntoIterator<Item = (Named, Self)>,
        at: MaskVector,
    ) -> Option<Named> {
        let under = all.into_iter().filter(|(_, own)| own.embraces(at));
        let smallest = under.min_by(|(_, a), (_, b)| a.area().total_cmp(&b.area()));
        smallest.map(|(named, _)| named)
    }

    fn embraces(&self, at: MaskVector) -> bool {
        let [first, second, third, fourth] = self.0;
        let middle = first.plus(third).times(0.5);
        let across = second.minus(first).times(0.5);
        let down = fourth.minus(first).times(0.5);
        let away = at.minus(middle);
        let share = |axis: MaskVector| {
            let length = axis.x * axis.x + axis.y * axis.y;
            (away.x * axis.x + away.y * axis.y) / length.max(f32::MIN_POSITIVE)
        };
        share(across).hypot(share(down)) <= 1.0
    }

    fn area(&self) -> f32 {
        let [first, second, _, fourth] = self.0;
        second.minus(first).length() * fourth.minus(first).length()
    }

    fn with(self, other: Self, join: impl Fn(MaskVector, MaskVector) -> MaskVector) -> Self {
        Self(std::array::from_fn(|index| {
            join(self.0[index], other.0[index])
        }))
    }

    /// Прямоугольник на месте наклонённой поверхности: каким он был бы, если смотреть на неё
    /// прямо. Стороны берутся средними, поэтому привязанное не вырастает и не сжимается.
    pub fn straightened(self) -> Option<Outline> {
        let quad = Quad::from(self);
        let square = Quad::upright([0.0, 0.0], [1.0, 1.0]);
        let [x, y] = Projection::between(&square, &quad)?.apply([0.0, 0.0])?;
        let [top, right, bottom, left] = quad.sides();
        let [a, b, c, d] = self.0;
        let along = b.minus(a).plus(c.minus(d));
        let outline = Outline {
            center: MaskVector::new(x as f32, y as f32),
            size: MaskVector::new(((top + bottom) / 2.0) as f32, ((left + right) / 2.0) as f32),
            rotation: along.y.atan2(along.x).to_degrees(),
        };
        outline.is_sound().then_some(outline)
    }

    pub(super) fn plus(self, other: Self) -> Self {
        self.with(other, MaskVector::plus)
    }

    pub(super) fn minus(self, other: Self) -> Self {
        self.with(other, MaskVector::minus)
    }

    pub(super) fn times(self, factor: f32) -> Self {
        self.map(|corner| corner.times(factor))
    }

    pub(super) const ZERO: Self = Self([MaskVector::ZERO; 4]);
}

impl From<Corners> for Quad {
    fn from(corners: Corners) -> Self {
        Self(
            corners
                .0
                .map(|place| [f64::from(place.x), f64::from(place.y)]),
        )
    }
}

impl From<Quad> for Corners {
    fn from(quad: Quad) -> Self {
        Self(quad.0.map(|[x, y]| MaskVector::new(x as f32, y as f32)))
    }
}

/// Место после перевода. `None` — за горизонтом плоскости.
pub fn projected(by: &Projection, place: MaskVector) -> Option<MaskVector> {
    let [x, y] = by.apply([f64::from(place.x), f64::from(place.y)])?;
    Some(MaskVector::new(x as f32, y as f32))
}

/// Плоский перевод, который ближе всего к этому рядом с точкой `at`: куда она попадает, во сколько
/// раз там всё крупнее и на сколько повёрнуто.
pub fn flattened(by: &Projection, at: MaskVector) -> Option<Pose> {
    let [across, down] = by.arrows([f64::from(at.x), f64::from(at.y)])?;
    // Обе стрелки, приведённые к одному направлению: наклон между ними делится поровну.
    let common = [(across[0] + down[1]) / 2.0, (across[1] - down[0]) / 2.0];
    let pose = Pose {
        place: projected(by, at)?,
        scale: common[0].hypot(common[1]) as f32,
        rotation: common[1].atan2(common[0]).to_degrees() as f32,
    };
    pose.is_sound().then_some(pose)
}

impl Outline {
    /// Углы рамки предмета, который стоит как `pose` относительно неё самой.
    pub fn corners_at(&self, pose: &Pose) -> Corners {
        let half = self.size.times(pose.scale / 2.0);
        let turn = pose.rotation + self.rotation;
        Corners(
            [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| {
                let corner = MaskVector::new(half.x * x, half.y * y);
                pose.place.plus(corner.turned(turn))
            }),
        )
    }

    /// Углы самой рамки.
    pub fn corners(&self) -> Corners {
        self.corners_at(&Pose {
            place: self.center,
            scale: 1.0,
            rotation: 0.0,
        })
    }
}

/// Поверхность предмета в один момент.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceSight {
    /// Углы рамки в первом кадре, в долях картинки файла.
    pub outline: Corners,
    /// Углы самой поверхности в том же кадре, если их расставляли.
    pub fitted: Option<Corners>,
    /// Главные из этих углов: по ним поверхность разворачивается в плоский прямоугольник. Они не
    /// меняются со временем, поэтому поправка углов не возит привязанное по поверхности.
    pub main: Option<Corners>,
    /// Где углы рамки сейчас. Отсчёт тот же, что у привязанного.
    pub shown: Corners,
}

impl SurfaceSight {
    /// Где на экране поверхность, пока углы рамки стоят как `outline_at`.
    fn lying(&self, corners: Option<Corners>, outline_at: Corners) -> Option<Quad> {
        let to_screen = Projection::between(&self.outline.into(), &outline_at.into())?;
        to_screen.apply_quad(&corners.unwrap_or(self.outline).into())
    }

    pub fn corners(&self) -> Option<Corners> {
        self.lying(self.fitted, self.shown).map(Corners::from)
    }

    /// Как кладётся на поверхность то, что привязали, когда углы рамки стояли как `home`.
    ///
    /// Пока человек не показал, как поверхность наклонена, она считается обращённой к камере
    /// прямо в момент привязки: тогда привязанное не прыгает. Когда углы расставлены, плоская
    /// картинка ложится по ним: прямоугольник тех же размеров превращается в поверхность.
    pub(super) fn laid_from(&self, home: Corners) -> Option<Projection> {
        let flat = self.flat_from(home)?;
        Projection::between(&flat.into(), &self.lying(self.fitted, self.shown)?)
    }

    /// Плоский четырёхугольник, который ложится ровно на поверхность.
    pub(super) fn flat_from(&self, home: Corners) -> Option<Corners> {
        let then = Corners::from(self.lying(self.main, home)?);
        if self.main.is_some() {
            then.straightened().map(|flat| flat.corners())
        } else {
            Some(then)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUTLINE: Outline = Outline {
        center: MaskVector::new(0.1, 0.05),
        size: MaskVector::new(0.2, 0.1),
        rotation: 0.0,
    };

    fn tilted() -> Corners {
        Corners(
            [(100.0, 50.0), (300.0, 80.0), (310.0, 160.0), (90.0, 190.0)]
                .map(|(x, y): (f32, f32)| MaskVector::new(x, y)),
        )
    }

    fn sight(shown: Corners, fitted: Option<Corners>) -> SurfaceSight {
        SurfaceSight {
            outline: OUTLINE.corners(),
            fitted,
            main: fitted,
            shown,
        }
    }

    fn worst(first: Corners, second: Corners) -> f32 {
        let away = first.minus(second).0.map(MaskVector::length);
        away.into_iter().fold(0.0, f32::max)
    }

    #[test]
    fn nothing_moves_at_the_moment_of_attaching() {
        let laid = sight(tilted(), None).laid_from(tilted()).unwrap();
        let place = MaskVector::new(140.0, 90.0);
        let shown = projected(&laid, place).unwrap();
        assert!(shown.minus(place).length() < 1e-2, "{shown:?}");
    }

    #[test]
    fn what_was_flat_ends_up_on_the_tilted_surface() {
        // Привязали к рамке, которая тогда стояла прямо; теперь она наклонилась.
        let home = Outline {
            center: MaskVector::new(200.0, 100.0),
            size: MaskVector::new(200.0, 100.0),
            rotation: 0.0,
        };
        let laid = sight(tilted(), None).laid_from(home.corners()).unwrap();
        let shown = home
            .corners()
            .map(|corner| projected(&laid, corner).unwrap());
        assert!(worst(shown, tilted()) < 1e-2);
    }

    #[test]
    fn fitted_corners_lay_the_title_down_at_once() {
        // Углы поверхности совпали с наклонённой рамкой в самый момент привязки.
        let outline = OUTLINE.corners();
        let fitted = {
            let to_picture =
                Projection::between(&outline.into(), &OUTLINE.corners().times(1000.0).into());
            let back = to_picture.unwrap().back().unwrap();
            Corners::from(back.apply_quad(&tilted().into()).unwrap())
        };
        let home = outline.times(1000.0);
        let seen = sight(home, Some(fitted));
        assert!(worst(seen.corners().unwrap(), tilted()) < 0.1);
        let laid = seen.laid_from(home).unwrap();
        let flat = tilted().straightened().unwrap().corners();
        let shown = flat.map(|corner| projected(&laid, corner).unwrap());
        assert!(worst(shown, tilted()) < 0.1, "{shown:?}");
        // Прямоугольник остался прямоугольником обычных размеров.
        let [top, right, bottom, left] = Quad::from(flat).sides();
        assert!((top - bottom).abs() < 0.1 && (left - right).abs() < 0.1);
        assert!((190.0..230.0).contains(&top), "{top}");
    }

    #[test]
    fn a_flat_neighbour_of_a_turn_is_the_turn_itself() {
        let turn = Outline {
            rotation: 30.0,
            size: OUTLINE.size.times(2.0),
            ..OUTLINE
        };
        let by = Projection::between(&OUTLINE.corners().into(), &turn.corners().into()).unwrap();
        let pose = flattened(&by, OUTLINE.center).unwrap();
        assert!((pose.scale - 2.0).abs() < 1e-3 && (pose.rotation - 30.0).abs() < 1e-2);
        assert!(pose.place.minus(OUTLINE.center).length() < 1e-4);
    }

    #[test]
    fn crossed_corners_are_not_a_surface() {
        let [a, b, c, d] = tilted().0;
        assert_eq!(Corners([b, a, c, d]).sound(), None);
        assert_eq!(tilted().sound(), Some(tilted()));
    }
}
