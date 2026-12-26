//! Частицы на таймлайне: чем они заданы, на какие клипы смотрят и какой момент им соответствует.
use super::{Clip, ClipContent, ClipOpError, ClipSights, ClipSpec, EditOutcome, Project, Speed};
use crate::model::{
    clip_style::ClipStyle,
    ids::{ClipId, IdAllocator, MediaId},
    keyframe::KeyframeError,
    mask::MaskVector,
    simulation::{ForceNumber, ForcePush, ParticlePicture, Simulation},
    time::Time,
};
use effect_catalog::KnobValues;
use std::collections::HashSet;

/// Клип, с которого летят частицы, в один момент.
pub struct ParticleSource<'a> {
    pub clip: &'a Clip,
    pub sights: &'a ClipSights,
    /// Момент монтажа, в который на него смотрят: за краями своего клипа он стоит.
    pub moment: Time,
    /// Где он на экране.
    pub style: ClipStyle,
}

impl Clip {
    /// Частицы клипа. `None` — клип показывает не их.
    pub fn simulation(&self) -> Option<&Simulation> {
        match &self.content {
            ClipContent::Simulation(simulation) => Some(simulation),
            _ => None,
        }
    }

    pub(super) fn simulation_mut(&mut self) -> Option<&mut Simulation> {
        match &mut self.content {
            ClipContent::Simulation(simulation) => Some(simulation),
            _ => None,
        }
    }

    pub(super) fn keyed_simulation(&mut self) -> Result<&mut Simulation, KeyframeError> {
        self.simulation_mut()
            .ok_or(KeyframeError::ParameterNotAnimated)
    }

    /// Время от начала клипа, в которое часы расчёта показывают `source`. До начала клипа оно отрицательное:
    /// частицы, которые в нём видны, могли вылететь раньше.
    pub fn local_time_of_source(&self, source: Time) -> Time {
        let shown = self.timeline_time_of(source);
        Time::from_ticks(shown.ticks().saturating_sub(self.start().ticks()))
    }

    /// Файл картинки частицы клипом во весь срок этого. `None` — файл не выбрали.
    pub fn particle_file_clip(&self) -> Option<Self> {
        let media = self.simulation()?.media()?;
        let spec = ClipSpec::media(&self.name, media, self.timeline, Time::ZERO, Speed::NORMAL);
        let mut own = Self::from_spec(&mut IdAllocator::default(), spec);
        // Читатель файла свой у каждого клипа, и узнаёт он клип по номеру.
        own.id = self.id;
        Some(own)
    }

    /// Клип, с которого летят частицы. `None` — его не выбрали или он ждёт самого этого клипа.
    pub fn particle_source_at<'a>(
        &self,
        at: Time,
        sights: &'a ClipSights,
    ) -> Option<ParticleSource<'a>> {
        let source = sights.source.as_ref()?.piece_at(at)?;
        let last = Time::from_ticks(source.clip.end().ticks() - 1);
        let moment = at.clamp(source.clip.start(), last);
        Some(ParticleSource {
            clip: &source.clip,
            sights: &source.sights,
            moment,
            style: source.clip.shown_style_at(moment, &source.sights),
        })
    }
}

impl Project {
    /// Клипы, ставшие картинками частиц: сами по себе они не видны.
    pub fn particle_clips(&self) -> HashSet<ClipId> {
        let clips = self.tracks.iter().flat_map(|track| track.clips());
        let pictures = clips.filter_map(|clip| match clip.simulation()?.picture()? {
            ParticlePicture::Clips(pieces) => Some(pieces),
            ParticlePicture::Media(_) => None,
        });
        pictures.flatten().copied().collect()
    }

    /// Клипы, с которых могут лететь частицы: у них есть край. Ближние по дорожкам — первыми. Выключенный
    /// клип тоже годится: так его не видно в кадре, а частицы летят.
    pub fn particle_sources_for(&self, clip: ClipId) -> Vec<&Clip> {
        self.neighbours_of(clip, |other| other.shape().is_some())
    }

    /// Клипы, которые могут стать картинкой каждой частицы.
    pub fn particle_pictures_for(&self, clip: ClipId) -> Vec<&Clip> {
        self.neighbours_of(clip, |other| {
            other.has_picture() && other.simulation().is_none()
        })
    }

    /// Клипы, которые видны вместе с этим, от ближней дорожки к дальней.
    fn neighbours_of(&self, clip: ClipId, suits: impl Fn(&Clip) -> bool) -> Vec<&Clip> {
        let tracks = || self.tracks.iter().enumerate();
        let own = tracks().find_map(|(height, track)| Some((height, track.clip(clip)?)));
        let Some((height, own)) = own else {
            return Vec::new();
        };
        let mut found: Vec<(usize, &Clip)> = tracks()
            .flat_map(|(track, clips)| clips.clips().iter().map(move |clip| (track, clip)))
            .filter(|(_, other)| other.id() != clip && suits(other))
            .filter(|(_, other)| other.start() < own.end() && own.start() < other.end())
            .collect();
        found.sort_by_key(|(track, _)| track.abs_diff(height));
        found.into_iter().map(|(_, clip)| clip).collect()
    }

    fn edit_simulation(
        &mut self,
        clip: ClipId,
        edit: impl FnOnce(&mut Simulation) -> Result<(), ClipOpError>,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip)?;
        let simulation = clip.simulation_mut().ok_or(ClipOpError::NoParticles)?;
        let before = simulation.clone();
        edit(simulation)?;
        Ok(EditOutcome::of(*simulation != before))
    }

    /// Частицы летят с этого клипа.
    pub fn set_particle_source(
        &mut self,
        clip: ClipId,
        source: ClipId,
    ) -> Result<EditOutcome, ClipOpError> {
        let suits = self.clip(source).is_some_and(|clip| clip.shape().is_some());
        if source == clip || !suits {
            return Err(ClipOpError::ParticleClipRejected);
        }
        self.edit_simulation(clip, |simulation| {
            // Разрезанный клип остаётся всеми своими кусками.
            if !simulation.source().contains(&source) {
                *simulation.source_mut() = vec![source];
            }
            Ok(())
        })
    }

    /// Каждая частица — картинка этого файла.
    pub fn set_particle_media(
        &mut self,
        clip: ClipId,
        media: MediaId,
    ) -> Result<EditOutcome, ClipOpError> {
        if self.picture_size(media).is_none() {
            return Err(ClipOpError::ParticleClipRejected);
        }
        self.edit_simulation(clip, |simulation| {
            *simulation.picture_mut() = Some(ParticlePicture::Media(media));
            Ok(())
        })
    }

    /// Каждая частица — картинка этого клипа.
    pub fn set_particle_clip(
        &mut self,
        clip: ClipId,
        picture: ClipId,
    ) -> Result<EditOutcome, ClipOpError> {
        let suits = |own: &Clip| own.has_picture() && own.simulation().is_none();
        if picture == clip || !self.clip(picture).is_some_and(suits) {
            return Err(ClipOpError::ParticleClipRejected);
        }
        self.edit_simulation(clip, |simulation| {
            let is_known = matches!(simulation.picture(),
                Some(ParticlePicture::Clips(pieces)) if pieces.contains(&picture));
            if !is_known {
                *simulation.picture_mut() = Some(ParticlePicture::Clips(vec![picture]));
            }
            Ok(())
        })
    }

    pub fn add_particle_force(
        &mut self,
        clip: ClipId,
        push: ForcePush,
        (place, radius): (MaskVector, f32),
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_simulation(clip, |simulation| {
            let added = simulation.add_force(push, place, radius);
            added.map(|_| ()).ok_or(ClipOpError::TooManyForces)
        })
    }

    pub fn remove_particle_force(
        &mut self,
        clip: ClipId,
        force: ForceNumber,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_simulation(clip, |simulation| {
            simulation.remove_force(force);
            Ok(())
        })
    }

    /// Новые постоянные значения ручек.
    pub fn set_simulation_values(
        &mut self,
        clip: ClipId,
        values: &KnobValues,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| {
            let simulation = clip.keyed_simulation()?;
            for (key, value) in values {
                simulation.set_constant(*key, value);
            }
            Ok(())
        })
    }
}

#[cfg(test)]
#[path = "simulations_tests.rs"]
mod tests;
