//! Чужая фигура, по которой встают копии и с которой летят частицы: отрезки в точках того, кто на неё смотрит.
//!
//! Копии стоят ровно там, где фигура видна на экране, а собственные место, поворот и движения клипа двигают
//! уже всю стену поверх этого. Кто из тел физики фигуру увёз, здесь не знают: отрезки помнят, какой её нарисовали.
use super::{edges::plain_course, fit::shape_area};
use crate::model::{
    clip_style::ClipStyle,
    mask::MaskVector,
    physics::LinkKind,
    project::{Clip, ClipSights, LaidArea},
    time::Time,
};
use measure::copies::Guide;
use std::sync::Arc;

/// Чужая фигура и как её точки переводят в точки того, кто на неё смотрит.
pub struct SeenShape<'a> {
    pub clip: &'a Clip,
    pub sights: &'a ClipSights,
    /// Момент, в который на неё смотрят.
    pub moment: Time,
    /// Где она на экране.
    shown: ClipStyle,
    /// Где на экране тот, кто смотрит.
    viewer: ClipStyle,
}

impl<'a> SeenShape<'a> {
    /// Фигура, по которой стоят копии. `None` — её не выбрали.
    pub fn for_copies(clip: &Clip, at: Time, sights: &'a ClipSights) -> Option<Self> {
        let guide = clip.copies_guide_at(at, sights)?;
        Some(Self {
            clip: guide.clip,
            sights: guide.sights,
            moment: guide.moment,
            shown: guide.style,
            viewer: guide.ride,
        })
    }

    /// Край клипа, с которого летят частицы, в точках их клипа. Что бы ни сделали с самими частицами, вылетают они
    /// ровно оттуда, где источник виден. `None` — его не выбрали.
    pub fn for_particles(clip: &Clip, at: Time, sights: &'a ClipSights) -> Option<Self> {
        let source = clip.particle_source_at(at, sights)?;
        Some(Self {
            clip: source.clip,
            sights: source.sights,
            moment: source.moment,
            shown: source.style,
            viewer: clip.shown_style_at(at, sights),
        })
    }

    /// Точка кадра → точка того, кто смотрит.
    pub fn to_viewer(&self, place: MaskVector) -> MaskVector {
        self.viewer.untouched(place)
    }

    /// И обратно.
    pub fn to_frame(&self, place: MaskVector) -> MaskVector {
        self.viewer.on_frame(place)
    }

    fn seen(&self, place: MaskVector) -> MaskVector {
        self.to_viewer(self.shown.on_frame(place))
    }

    /// Фигура такой, какой её нарисовали. `None` — у неё сейчас нет ни линии, ни края.
    pub fn guide(&self) -> Option<Arc<Guide>> {
        let area = shape_area(self.clip, self.moment, self.sights)?;
        let course = plain_course(self.clip, self.moment, self.sights, area);
        let place = |x: f32, y: f32| {
            let place = self.seen(MaskVector::new(x, y));
            [place.x, place.y]
        };
        let segments = course.into_iter().map(|[x0, y0, x1, y1]| {
            let ([x0, y0], [x1, y1]) = (place(x0, y0), place(x1, y1));
            [x0, y0, x1, y1]
        });
        let guide = Guide::new(segments.collect())?;
        Some(Arc::new(
            if is_led_line(self.clip, self.moment, self.sights) {
                guide.opened()
            } else {
                guide
            },
        ))
    }

    /// Рамка этой фигуры в тех же точках.
    pub fn area(&self) -> Option<LaidArea> {
        let area = shape_area(self.clip, self.moment, self.sights)?;
        let corners = area.corners().into_iter();
        LaidArea::around(corners.map(|corner| self.seen(corner)))
    }
}

/// Ведёт ли линию физика. Верёвка до отпускания лежит там, где её нарисовали, а пружина видна сразу.
pub fn is_led_line(clip: &Clip, at: Time, sights: &ClipSights) -> bool {
    let is_seen = match clip.tether() {
        Some(LinkKind::Rope) => clip.is_let_go_at(at),
        Some(LinkKind::Spring) => true,
        None => false,
    };
    is_seen && sights.bodies().is_some()
}
