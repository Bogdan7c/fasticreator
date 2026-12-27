//! Графика крупным планом: такой её показывает плитка библиотеки. Сам проект от этого не меняется.
use super::{ClipOpError, ClipSpec, MediaPlace, NewTrackPlace, Project, SequenceId, Track};
use crate::model::{
    frame_place::Refit, ids::CompoundId, knowledge::Knowledge, project::LaidArea, ruler,
    settings::FrameSize, time::Time,
};

/// Во сколько раз увеличить `area`, чтобы она заняла долю `share` кадра.
fn growth(area: LaidArea, frame: FrameSize, share: f32) -> f32 {
    let room = |side: u32, own: f32| side as f32 * share / own.max(1.0);
    room(frame.width(), area.size.x).min(room(frame.height(), area.size.y))
}

impl Project {
    /// Содержимое рисунка на кадре `frame`, увеличенное до его доли `share`: вокруг рисунка обычно много пустого
    /// места. `None` — такого составного клипа в проекте уже нет.
    pub fn drawing_close_up(
        &self,
        compound: CompoundId,
        (frame, share): (FrameSize, f32),
        knowledge: &Knowledge,
    ) -> Option<Self> {
        let mut whole = self.clone();
        whole.set_frame_inside(compound, frame);
        let mut stage = whole.opened_at(SequenceId::Compound(compound)).ok()?;
        let Some(area) = stage.drawing_area(compound) else {
            return Some(stage);
        };
        let grown = growth(area, frame, share);
        let parts = stage.tracks().iter().flat_map(Track::clips);
        let parts: Vec<_> = parts
            .map(|clip| (clip.id(), clip.style().clone()))
            .collect();
        for (clip, mut style) in parts {
            style.pos_x = (style.pos_x - area.center.x) * grown;
            style.pos_y = (style.pos_y - area.center.y) * grown;
            let (across, down) = (style.scale_x() * grown, style.scale_y() * grown);
            style.set_scale_axes(across, down);
            if let Err(error) = stage.set_clip_style(clip, style, knowledge) {
                // Запертую деталь не подвинуть: на плитке она останется, где была.
                eprintln!("drawing tile: {error:?}");
            }
        }
        Some(stage)
    }

    /// Посылка, графика которой стоит посередине кадра `frame` и занимает его долю `share`: маленькую плашку иначе не
    /// разглядеть.
    #[must_use]
    pub fn graphic_close_up(
        &self,
        (frame, share): (FrameSize, f32),
        knowledge: &Knowledge,
    ) -> Self {
        let mut stage = self.clone();
        let settings = stage.settings;
        stage.settings = settings.with_frame_size(frame).with_material_frame(frame);
        let mut clips = stage.tracks().iter().flat_map(Track::clips);
        let Some(clip) = clips.find(|clip| clip.compound().is_some()) else {
            return stage;
        };
        let at = Time::from_ticks(clip.start().ticks() + clip.duration().ticks() / 2);
        let Some(area) = ruler::content_on_frame(&stage, clip, at, knowledge) else {
            return stage;
        };
        let growth = growth(area, frame, share);
        let closer = Refit {
            growth,
            shift: area.center.times(-growth),
        };
        let (id, place) = (clip.id(), closer.place(&clip.placement()));
        if let Some(clip) = stage.clip_mut(id) {
            clip.stand(&place);
        }
        stage
    }

    /// То же изображение, под которым лежит `backdrop`.
    pub fn laid_on(mut self, backdrop: ClipSpec) -> Result<Self, ClipOpError> {
        self.insert_media(backdrop, MediaPlace::NewTrack(NewTrackPlace::Bottom))?;
        Ok(self)
    }
}

#[cfg(test)]
#[path = "close_up_tests.rs"]
mod tests;
