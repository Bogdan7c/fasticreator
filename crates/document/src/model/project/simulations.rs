//! Частицы на таймлайне: чем они заданы, на какие клипы смотрят и какой момент им соответствует.
use super::{
    Clip, ClipContent, ClipOpError, ClipSights, ClipSpec, EditOutcome, Project, SequenceId, Speed,
};
use crate::model::{
    clip_style::ClipStyle,
    ids::{ClipId, IdAllocator, MaskId, MediaId},
    keyframe::KeyframeError,
    mask::{Mask, MaskOwner, MaskVector},
    media::MediaSource,
    physics::{Physics, PhysicsRole},
    simulation::{ForceNumber, ForcePush, MeetingKind, ParticlePicture, Simulation},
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
        let clips = self.tracks().iter().flat_map(|track| track.clips());
        let pictures = clips.filter_map(|clip| match clip.simulation()?.picture()? {
            ParticlePicture::Clips(pieces) => Some(pieces),
            ParticlePicture::Media(_) => None,
        });
        pictures.flatten().copied().collect()
    }

    /// Клипы, на которые садятся частицы.
    pub fn particle_obstacles(&self) -> HashSet<ClipId> {
        let clips = self.tracks().iter().flat_map(|track| track.clips());
        let simulations = clips.filter_map(Clip::simulation);
        simulations
            .flat_map(|own| own.met(MeetingKind::LandsOn))
            .copied()
            .collect()
    }

    /// Клипы, с которых могут лететь частицы: у них есть край. Ближние по дорожкам — первыми. Выключенный
    /// клип тоже годится: так его не видно в кадре, а частицы летят.
    pub fn particle_sources_for(&self, clip: ClipId) -> Vec<&Clip> {
        self.neighbours_of(clip, |other| self.has_form(other))
    }

    /// Клипы, на которые частицы могут сесть или за которые уйти, в том же порядке.
    pub fn particle_objects_for(&self, clip: ClipId) -> Vec<&Clip> {
        self.particle_sources_for(clip)
    }

    /// Есть ли у клипа форма, которой могут коснуться частицы. Монтаж внутри клипа годится только нарисованный:
    /// ради одной формы пришлось бы читать съёмку с диска за каждую тридцатую долю секунды.
    fn has_form(&self, clip: &Clip) -> bool {
        let is_drawn = |inside: &Clip| {
            inside.simulation().is_none()
                && inside.compound().is_none()
                && inside
                    .media_source()
                    .and_then(|media| self.media_source(media))
                    .is_none_or(MediaSource::is_still)
        };
        clip.has_picture()
            && clip.simulation().is_none()
            && clip.compound().is_none_or(|compound| {
                let montage = self.montage(SequenceId::Compound(compound));
                montage.is_some_and(|montage| montage.clips().all(is_drawn))
            })
    }

    /// Клипы, с формой которых работают частицы этого или его физика: их силуэты правят, не снимая выделения.
    pub fn forms_around(&self, clip: &Clip) -> Vec<&Clip> {
        let Some(simulation) = clip.simulation() else {
            if clip.body_pieces().is_none() {
                return Vec::new();
            }
            // Своего края нет только у снятого: остальным показывать нечего.
            let is_shot = |own: &&Clip| {
                let media = own.media_source().and_then(|id| self.media_source(id));
                // Ткань и то, что бьётся, — вся картинка целиком.
                let role = own.physics().map(Physics::role);
                let is_sheet = matches!(role, Some(PhysicsRole::Cloth | PhysicsRole::Brittle));
                !is_sheet && media.is_some_and(|media| !media.is_still())
            };
            let own = self.clip(clip.id()).into_iter();
            let own = own.chain(self.bodies_beside(clip.id()));
            return own.filter(is_shot).collect();
        };
        let met = MeetingKind::BOTH
            .into_iter()
            .flat_map(|kind| simulation.met(kind));
        let mut pieces: Vec<ClipId> = met.chain(simulation.source()).copied().collect();
        pieces.sort_unstable();
        pieces.dedup();
        pieces
            .into_iter()
            .filter_map(|piece| self.clip(piece))
            .collect()
    }

    /// Маска самого клипа или силуэта рядом с ним, вместе с клипом, на котором она лежит.
    pub fn mask_around<'a>(&'a self, clip: &'a Clip, mask: MaskId) -> Option<(&'a Clip, &'a Mask)> {
        let own = clip.mask(mask).map(|mask| (clip, mask));
        own.or_else(|| {
            let mut around = self.forms_around(clip).into_iter();
            around.find_map(|other| {
                let mut silhouette = other.silhouette().masks().iter();
                Some((other, silhouette.find(|own| own.id() == mask)?))
            })
        })
    }

    /// Нужно ли сначала показать, что на снятом клипе — предмет: без этого у него нет формы.
    pub fn needs_silhouette(&self, clip: &Clip) -> bool {
        let is_shot = clip
            .media_source()
            .and_then(|media| self.media_source(media))
            .is_some_and(|media| !media.is_still());
        let is_shown = |owner| {
            let mut own = clip.all_masks();
            own.any(|(of, mask)| of == owner && mask.settings().enabled)
        };
        is_shot && !is_shown(MaskOwner::Silhouette) && !is_shown(MaskOwner::Clip)
    }

    /// Клипы, которые могут стать картинкой каждой частицы.
    pub fn particle_pictures_for(&self, clip: ClipId) -> Vec<&Clip> {
        self.neighbours_of(clip, |other| {
            other.has_picture() && other.simulation().is_none()
        })
    }

    /// Клипы, которые видны вместе с этим, от ближней дорожки к дальней.
    pub(super) fn neighbours_of(&self, clip: ClipId, suits: impl Fn(&Clip) -> bool) -> Vec<&Clip> {
        self.nearest_to(clip, |own, other| {
            suits(other) && other.start() < own.end() && own.start() < other.end()
        })
    }

    /// Чужие клипы, которые подходят этому, от ближней дорожки к дальней.
    pub(super) fn nearest_to(
        &self,
        clip: ClipId,
        suits: impl Fn(&Clip, &Clip) -> bool,
    ) -> Vec<&Clip> {
        let tracks = || self.tracks().iter().enumerate();
        let own = tracks().find_map(|(height, track)| Some((height, track.clip(clip)?)));
        let Some((height, own)) = own else {
            return Vec::new();
        };
        let mut found: Vec<(usize, &Clip)> = tracks()
            .flat_map(|(track, clips)| clips.clips().iter().map(move |clip| (track, clip)))
            .filter(|(_, other)| other.id() != clip && suits(own, other))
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
    pub(crate) fn set_particle_source(
        &mut self,
        clip: ClipId,
        source: ClipId,
    ) -> Result<EditOutcome, ClipOpError> {
        let suits = self.clip(source).is_some_and(|clip| self.has_form(clip));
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

    /// Частицы встречаются с этим клипом или больше ни с кем. Тот, на кого они садятся, заодно закрывает собой
    /// дальние, если этого ещё не решили сами.
    pub(crate) fn set_particle_meeting(
        &mut self,
        clip: ClipId,
        meeting: MeetingKind,
        object: Option<ClipId>,
    ) -> Result<EditOutcome, ClipOpError> {
        let suits = |object| {
            self.clip(object)
                .is_some_and(|object| self.has_form(object))
        };
        if object.is_some_and(|object| object == clip || !suits(object)) {
            return Err(ClipOpError::ParticleClipRejected);
        }
        self.edit_simulation(clip, |simulation| {
            let Some(object) = object else {
                let left = std::mem::take(simulation.met_mut(meeting));
                // Без посадки прятаться за тем же предметом тоже незачем.
                let behind = simulation.met_mut(MeetingKind::GoesBehind);
                if meeting == MeetingKind::LandsOn && *behind == left {
                    behind.clear();
                }
                return Ok(());
            };
            let mut kinds = vec![meeting];
            if meeting == MeetingKind::LandsOn {
                let own = simulation.met(MeetingKind::LandsOn).to_vec();
                let behind = simulation.met(MeetingKind::GoesBehind);
                if behind.is_empty() || behind == own {
                    kinds.push(MeetingKind::GoesBehind);
                }
            }
            for kind in kinds {
                // Разрезанный клип остаётся всеми своими кусками.
                if !simulation.met(kind).contains(&object) {
                    *simulation.met_mut(kind) = vec![object];
                }
            }
            Ok(())
        })
    }

    /// Каждая частица — картинка этого файла.
    pub(crate) fn set_particle_media(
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
    pub(crate) fn set_particle_clip(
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

    pub(crate) fn add_particle_force(
        &mut self,
        clip: ClipId,
        push: ForcePush,
        (place, radius): (MaskVector, f32),
    ) -> Result<ForceNumber, ClipOpError> {
        let force = self.ids.force();
        let clip = self.editable_clip_mut(clip)?;
        let simulation = clip.simulation_mut().ok_or(ClipOpError::NoParticles)?;
        simulation
            .add_force(force, push, place, radius)
            .ok_or(ClipOpError::TooManyForces)
    }

    pub(crate) fn remove_particle_force(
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
    pub(crate) fn set_simulation_values(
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
