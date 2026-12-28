//! Копии документа на языке движка.
use crate::{
    model::{
        copies::{Copies, Zone, ZoneShape},
        mask::MaskVector,
        ruler::{CopiesMoment, copies_look},
    },
    plan::track::PlaybackClip,
    timeline::to_project_time,
};
use media_engine::timeline::{
    CopiesLook, CopiesSource, CopyLook, CopyZone, GuideLead, Moment, ZoneOutline,
};
use std::sync::Arc;

/// Клип, у которого есть копии.
#[derive(Debug)]
struct ClipCopies(PlaybackClip);

pub(super) fn source_of(clip: &PlaybackClip) -> Arc<dyn CopiesSource> {
    Arc::new(ClipCopies(clip.clone()))
}

impl CopiesSource for ClipCopies {
    fn copies_at(&self, at: Moment<'_>) -> CopiesLook {
        let clip = self.0.worn_at(at);
        let at = to_project_time(at.at);
        let moment = CopiesMoment {
            at: clip.local_time(at),
            length: clip.timeline().duration(),
            guide: clip.copies_guide_at(at),
        };
        // Источник есть только у клипа с копиями, а связи их не выключают.
        let mut look = clip.copies().map_or_else(
            || copies_look(&Copies::default(), moment.clone()),
            |copies| copies_look(copies, moment.clone()),
        );
        look.waves = clip.copy_waves_at(at, look.count);
        let zones = clip
            .copies()
            .map(|copies| copies.zones_at(clip.local_time(at)));
        look.zones = zones.iter().flatten().map(engine_zone).collect();
        look
    }

    fn lead_at(&self, at: Moment<'_>) -> Option<GuideLead> {
        let clip = self.0.worn_at(at);
        let at = to_project_time(at.at);
        let arrange = clip.copies()?.arrange_at(clip.local_time(at));
        // Сетке и кругу чужая фигура не нужна, даже если её когда-то выбрали.
        arrange
            .needs_guide()
            .then(|| clip.copies_lead_at(at))
            .flatten()
    }
}

fn engine_zone(zone: &Zone) -> CopyZone {
    let pair = |place: MaskVector| [place.x, place.y].map(f64::from);
    CopyZone {
        outline: match zone.shape {
            ZoneShape::Circle { .. } => ZoneOutline::Ellipse,
            ZoneShape::Box { .. } => ZoneOutline::Box,
        },
        place: pair(zone.place),
        reach: pair(zone.reach()),
        soft: f64::from(zone.soft),
        is_outside: zone.is_outside,
        look: CopyLook {
            offset: pair(zone.shift),
            turn_degrees: f64::from(zone.turn_degrees),
            size: f64::from(zone.size),
            opacity: f64::from(zone.opacity),
        },
        paint: zone.color.unwrap_or([0.0; 4]),
    }
}
