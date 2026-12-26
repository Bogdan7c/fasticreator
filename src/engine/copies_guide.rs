//! Кто из тел физики везёт чужую фигуру, по которой стоят копии и с которой летят частицы. Самой фигуры здесь нет: её места
//! меряет документ, а копии и частицы вслед за телом переставит видеокарта.
use super::{
    solids::{Posed, carrier_posture_at, line_posture_at},
    timeline::fall::{coils_of, flat_rows},
};
use crate::model::{
    project::{Clip, ClipSights},
    ruler::SeenShape,
    time::Time,
};
use media_engine::timeline::{BentLine, Carrier, Guide, GuideLead};
use std::sync::Arc;

/// Чужая фигура вместе с тем, кто её везёт.
pub(super) struct LedGuide {
    pub(super) guide: Arc<Guide>,
    /// `None` — она стоит там, где её нарисовали.
    pub(super) lead: Option<GuideLead>,
}

/// `own` — тело, которое везёт того, кто на фигуру смотрит.
fn lead_of(seen: &SeenShape<'_>, own: Option<Posed>) -> Option<GuideLead> {
    let line = line_posture_at(seen.clip, seen.moment, seen.sights);
    // Верёвку ведут её узелки, а не тело.
    let source = match line {
        Some(_) => None,
        None => carrier_posture_at(seen.clip, seen.moment, seen.sights),
    };
    if line.is_none() && source.is_none() && own.is_none() {
        return None;
    }
    let moving = [&line, &source].into_iter().flatten();
    let pace = moving.map(|posed| posed.pace).sum();
    let bent = |Posed { posture, .. }| {
        let (kind, physics) = (seen.clip.tether()?, seen.clip.physics()?);
        Some(BentLine {
            posture,
            to_clip: flat_rows(|place| seen.to_viewer(place))?,
            coils: coils_of(kind, physics, seen.clip.local_time(seen.moment)),
        })
    };
    Some(GuideLead {
        line: line.and_then(bent),
        source: source.map(whole),
        own: own.map(whole),
        to_frame: flat_rows(|place| seen.to_frame(place))?,
        pace,
    })
}

/// Тело клипа, который не распался: оно у своей позы одно.
pub(in crate::engine) fn whole(posed: Posed) -> Carrier {
    Carrier {
        posture: posed.posture,
        part: 0,
    }
}

/// Кто везёт фигуру под копиями. `None` — её не выбрали или она стоит.
pub(super) fn copies_lead_at(clip: &Clip, at: Time, sights: &ClipSights) -> Option<GuideLead> {
    let seen = SeenShape::for_copies(clip, at, sights)?;
    lead_of(&seen, carrier_posture_at(clip, at, sights))
}

/// `None` — фигуру, с которой летят частицы, не выбрали, или у неё сейчас нет ни линии, ни края.
pub(super) fn particle_guide_at(clip: &Clip, at: Time, sights: &ClipSights) -> Option<LedGuide> {
    let seen = SeenShape::for_particles(clip, at, sights)?;
    Some(LedGuide {
        guide: seen.guide()?,
        // Везёт ли облако тело, решают вместе с самим облаком: след остаётся в кадре.
        lead: lead_of(&seen, None),
    })
}
