//! Фигура, по которой стоят копии, на языке движка: отрезки в точках клипа с копиями.
//!
//! Копии стоят ровно там, где фигура видна на экране, а собственные место, поворот и движения клипа двигают
//! уже всю стену поверх этого.
use super::{
    fit::shape_area,
    shapes::plain_course,
    solids::{Posed, carrier_posture_at, line_posture_at},
    timeline::fall::{coils_of, flat_rows},
};
use crate::model::{
    mask::MaskVector,
    project::{Clip, ClipSights, LaidArea},
    time::Time,
};
use media_engine::timeline::{BentLine, Carrier, Guide, GuideLead};
use std::sync::Arc;

/// Чужая фигура и как её точки переводят в точки того, кто на неё смотрит.
struct Seen<'a> {
    clip: &'a Clip,
    sights: &'a ClipSights,
    /// Момент, в который на неё смотрят.
    moment: Time,
    /// Точка фигуры → точка кадра.
    on_frame: &'a dyn Fn(MaskVector) -> MaskVector,
    /// Точка кадра → точка того, кто смотрит, и обратно.
    from_frame: &'a dyn Fn(MaskVector) -> MaskVector,
    to_frame: &'a dyn Fn(MaskVector) -> MaskVector,
}

impl Seen<'_> {
    /// Фигура такой, какой её нарисовали, и поверх — кто из тел её везёт. Самих мест процессор не знает: копии и частицы
    /// переставит видеокарта.
    fn guide(&self, own: Option<Posed>) -> Option<Guide> {
        let area = shape_area(self.clip, self.moment, self.sights)?;
        let course = plain_course(self.clip, self.moment, self.sights, area);
        let place = |x: f32, y: f32| {
            let place = (self.from_frame)((self.on_frame)(MaskVector::new(x, y)));
            [place.x, place.y]
        };
        let segments = course.into_iter().map(|[x0, y0, x1, y1]| {
            let ([x0, y0], [x1, y1]) = (place(x0, y0), place(x1, y1));
            [x0, y0, x1, y1]
        });
        let guide = Guide::new(segments.collect())?;
        Some(match self.lead(own) {
            Some(lead) => guide.led(lead),
            None => guide,
        })
    }

    fn lead(&self, own: Option<Posed>) -> Option<GuideLead> {
        let line = line_posture_at(self.clip, self.moment, self.sights);
        // Верёвку ведут её узелки, а не тело.
        let source = match line {
            Some(_) => None,
            None => carrier_posture_at(self.clip, self.moment, self.sights),
        };
        if line.is_none() && source.is_none() && own.is_none() {
            return None;
        }
        let moving = [&line, &source].into_iter().flatten();
        let pace = moving.map(|posed| posed.pace).sum();
        let bent = |Posed { posture, .. }| {
            let (kind, physics) = (self.clip.tether()?, self.clip.physics()?);
            Some(BentLine {
                posture,
                to_clip: flat_rows(self.from_frame)?,
                coils: coils_of(kind, physics, self.clip.local_time(self.moment)),
            })
        };
        Some(GuideLead {
            line: line.and_then(bent),
            source: source.map(whole),
            own: own.map(whole),
            to_frame: flat_rows(self.to_frame)?,
            pace,
        })
    }
}

/// Тело клипа, который не распался: оно у своей позы одно.
pub(in crate::engine) fn whole(posed: Posed) -> Carrier {
    Carrier {
        posture: posed.posture,
        part: 0,
    }
}

/// `None` — фигуру не выбрали, или у неё сейчас нет ни линии, ни края.
pub(super) fn guide_at(clip: &Clip, at: Time, sights: &ClipSights) -> Option<Arc<Guide>> {
    let guide = clip.copies_guide_at(at, sights)?;
    let seen = Seen {
        clip: guide.clip,
        sights: guide.sights,
        moment: guide.moment,
        on_frame: &|place| guide.style.on_frame(place),
        from_frame: &|place| guide.ride.untouched(place),
        to_frame: &|place| guide.ride.on_frame(place),
    };
    let own = carrier_posture_at(clip, at, sights);
    seen.guide(own).map(Arc::new)
}

/// Край клипа, с которого летят частицы, в точках их клипа. Что бы ни сделали с самими частицами, вылетают они
/// ровно оттуда, где источник виден. `None` — его не выбрали.
pub(super) fn particle_guide_at(clip: &Clip, at: Time, sights: &ClipSights) -> Option<Arc<Guide>> {
    let source = clip.particle_source_at(at, sights)?;
    let own = clip.shown_style_at(at, sights);
    let seen = Seen {
        clip: source.clip,
        sights: source.sights,
        moment: source.moment,
        on_frame: &|place| source.style.on_frame(place),
        from_frame: &|place| own.untouched(place),
        to_frame: &|place| own.on_frame(place),
    };
    // Везёт ли облако тело, решают вместе с самим облаком: след остаётся в кадре.
    seen.guide(None).map(Arc::new)
}

/// Рамка этой фигуры в тех же точках.
pub(super) fn guide_area(clip: &Clip, at: Time, sights: &ClipSights) -> Option<LaidArea> {
    let guide = clip.copies_guide_at(at, sights)?;
    let area = shape_area(guide.clip, guide.moment, guide.sights)?;
    let corners = area.corners().into_iter();
    LaidArea::around(corners.map(|corner| guide.ride.untouched(guide.style.on_frame(corner))))
}
