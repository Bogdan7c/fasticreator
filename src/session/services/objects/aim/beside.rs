//! Как встать возле цели: титр — над лицом или под ним, картинка — поверх, маска — овалом на лице.
//!
//! Здесь только геометрия. Все места — в пикселях проекта от середины кадра.
use super::Aiming;
use crate::model::{
    clip_style::ClipStyle,
    mask::{MaskParameter, MaskShape, MaskTemplate, MaskValues, MaskVector},
    project::{LaidArea, PictureSpot},
    settings::FrameSize,
    tracking::{Corners, Pose},
};
use serde::{Deserialize, Serialize};

/// Сеть обводит лицо от бровей до подбородка, а титр не должен лечь на лоб и волосы. Доля высоты рамки.
const FOREHEAD: f32 = 0.35;

/// Где встаёт титр, брошенный на картинку.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DropPlace {
    /// Там, где его отпустили.
    Dropped,
    Above,
    Below,
}

/// Возле чего встают.
#[derive(Clone, Copy)]
pub struct Beside {
    target: Bounds,
    place: DropPlace,
    /// Просвет до титра в долях его высоты.
    gap: f32,
    /// Во сколько раз клип больше лица, которое закрывает. `None` — цель не лицо, закрывать её не надо.
    cover: Option<f32>,
}

impl Beside {
    /// Лицо с такими углами. `None` — углов нет.
    pub fn face(on_frame: Corners, aiming: &Aiming) -> Option<Self> {
        let mut target = Bounds::around(on_frame.0)?;
        target.first.y -= target.size().y * FOREHEAD;
        Some(Self {
            target,
            place: aiming.beside_face,
            gap: aiming.gap,
            cover: Some(aiming.cover),
        })
    }

    pub fn object(on_frame: Corners, aiming: &Aiming) -> Option<Self> {
        Some(Self {
            target: Bounds::around(on_frame.0)?,
            place: aiming.beside_object,
            gap: aiming.gap,
            cover: None,
        })
    }

    /// Титр возле цели. Над ней не помещается — встаёт под ней, а совсем за край кадра не уходит.
    pub fn title(self, area: LaidArea, dropped: MaskVector, frame: FrameSize) -> Stand {
        let Bounds { first, last } = self.target;
        let half = area.size.times(0.5);
        let away = half.y + area.size.y * self.gap;
        let edge = MaskVector::new(frame.width() as f32 / 2.0, frame.height() as f32 / 2.0);
        let middle = self.target.middle().x;
        let above = MaskVector::new(middle, first.y - away);
        let below = MaskVector::new(middle, last.y + away);
        let fits = |at: MaskVector| at.y.abs() + half.y <= edge.y;
        let wanted = match self.place {
            DropPlace::Dropped => dropped,
            DropPlace::Above if fits(above) || !fits(below) => above,
            DropPlace::Below if fits(below) || !fits(above) => below,
            DropPlace::Above => below,
            DropPlace::Below => above,
        };
        let kept = |at: f32, half: f32, edge: f32| {
            let room = (edge - half).max(0.0);
            at.clamp(-room, room)
        };
        let middle = match self.place {
            DropPlace::Dropped => wanted,
            DropPlace::Above | DropPlace::Below => MaskVector::new(
                kept(wanted.x, half.x, edge.x),
                kept(wanted.y, half.y, edge.y),
            ),
        };
        Stand {
            middle,
            scale: 1.0,
            area,
        }
    }

    /// Картинка на лице закрывает его, а на предмете ложится там, где отпустили, и не больше самого предмета.
    pub fn picture(self, area: LaidArea, dropped: MaskVector) -> Stand {
        let target = self.target.size();
        let ratios = [
            target.x / area.size.x.max(1.0),
            target.y / area.size.y.max(1.0),
        ];
        let (middle, scale) = match self.cover {
            Some(cover) => (self.target.middle(), ratios[0].max(ratios[1]) * cover),
            None => (dropped, ratios[0].min(ratios[1])),
        };
        Stand {
            middle,
            scale,
            area,
        }
    }
}

/// Прямоугольник.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bounds {
    first: MaskVector,
    last: MaskVector,
}

impl Bounds {
    /// `None` — точек нет.
    fn around(points: impl IntoIterator<Item = MaskVector>) -> Option<Self> {
        points.into_iter().fold(None, |known, at| {
            let known = known.unwrap_or(Self {
                first: at,
                last: at,
            });
            Some(Self {
                first: MaskVector::new(known.first.x.min(at.x), known.first.y.min(at.y)),
                last: MaskVector::new(known.last.x.max(at.x), known.last.y.max(at.y)),
            })
        })
    }

    fn middle(self) -> MaskVector {
        self.first.plus(self.last).times(0.5)
    }

    fn size(self) -> MaskVector {
        self.last.minus(self.first)
    }
}

/// Где и каким встанет клип, который своим нынешним размером занимает `area`.
pub struct Stand {
    pub middle: MaskVector,
    /// Во сколько раз он станет больше.
    pub scale: f32,
    pub area: LaidArea,
}

impl Stand {
    /// Каким станет вид клипа. `area` — рамка клипа с нетронутым видом: шаблон приходит уже нужного размера, и рост считают от того, какой клип есть.
    pub fn of(
        style: &ClipStyle,
        area: LaidArea,
        stand: impl FnOnce(LaidArea) -> Self,
    ) -> ClipStyle {
        let own = style.scale / 100.0;
        let seen = LaidArea {
            center: area.center.times(own),
            size: area.size.times(own),
        };
        stand(seen).worn_by(style.clone())
    }

    fn worn_by(&self, mut style: ClipStyle) -> ClipStyle {
        let own = style.scale / 100.0;
        style.grow(self.scale);
        // Точка вращения бывает не посередине клипа: куда встала середина, знает сам вид.
        let landed = style.on_frame(self.area.center.times(1.0 / own));
        let shift = self.middle.minus(landed);
        style.pos_x += shift.x;
        style.pos_y += shift.y;
        style
    }
}

/// Овал на лице с такими углами на кадре.
pub fn oval_over(on_frame: Corners, spot: &PictureSpot, aiming: &Aiming) -> MaskTemplate {
    let [first, second, third, fourth] = on_frame.0;
    let across = second.minus(first);
    // Маска приклеена к клипу и растёт вместе с ним: на увеличенном клипе её собственный размер меньше.
    let own = spot.on_clip(&Pose {
        place: first.plus(third).times(0.5),
        scale: 1.0,
        rotation: across.y.atan2(across.x).to_degrees(),
    });
    let width = across.length() * own.scale;
    let height = fourth.minus(first).length() * own.scale;
    let values = MaskValues::default()
        .with(MaskParameter::PositionX, own.place.x)
        .with(MaskParameter::PositionY, own.place.y)
        .with(MaskParameter::Width, width * aiming.cover)
        .with(MaskParameter::Height, height * aiming.cover)
        .with(MaskParameter::Rotation, own.rotation)
        .with(MaskParameter::Feather, width * aiming.feather);
    MaskTemplate {
        values,
        ..MaskTemplate::centered(MaskShape::Ellipse, (1.0, 1.0))
    }
}
