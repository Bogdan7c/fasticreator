//! Фигура, по которой стоят копии, на языке движка: отрезки в точках клипа с копиями.
//!
//! Копии стоят ровно там, где фигура видна на экране, а собственные место, поворот и движения клипа двигают
//! уже всю стену поверх этого.
use super::{fit::shape_area, shapes::plain_course};
use crate::model::{
    mask::MaskVector,
    project::{Clip, ClipSights, LaidArea},
    time::Time,
};
use media_engine::timeline::Guide;
use std::sync::Arc;

/// `None` — фигуру не выбрали, или у неё сейчас нет ни линии, ни края.
pub(super) fn guide_at(clip: &Clip, at: Time, sights: &ClipSights) -> Option<Arc<Guide>> {
    let guide = clip.copies_guide_at(at, sights)?;
    let area = shape_area(guide.clip, guide.moment, guide.sights)?;
    let course = plain_course(guide.clip, guide.moment, guide.sights, area);
    let place = |x: f32, y: f32| {
        let on_frame = guide.style.on_frame(MaskVector::new(x, y));
        let own = guide.ride.untouched(on_frame);
        [own.x, own.y]
    };
    let segments = course.into_iter().map(|[x0, y0, x1, y1]| {
        let ([x0, y0], [x1, y1]) = (place(x0, y0), place(x1, y1));
        [x0, y0, x1, y1]
    });
    Guide::new(segments.collect()).map(Arc::new)
}

/// Рамка этой фигуры в тех же точках.
pub(super) fn guide_area(clip: &Clip, at: Time, sights: &ClipSights) -> Option<LaidArea> {
    let guide = clip.copies_guide_at(at, sights)?;
    let area = shape_area(guide.clip, guide.moment, guide.sights)?;
    let corners = area.corners().into_iter();
    LaidArea::around(corners.map(|corner| guide.ride.untouched(guide.style.on_frame(corner))))
}
