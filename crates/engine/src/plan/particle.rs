//! Картинка каждой частицы: файл проекта или другой клип, и где она лежит в кадре.
use super::track::PlaybackClip;
use crate::model::{
    ids::ClipId,
    knowledge::Knowledge,
    mask::MaskVector,
    project::{Clip, LaidArea, Project, Track},
    ruler::place_on_frame,
    simulation::ParticlePicture,
};

/// Что понадобится, чтобы нарисовать картинку частицы, когда проекта рядом уже нет.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleCard {
    pub picture: CardPicture,
    pub place: LaidArea,
}

essence::essence! {
    struct ParticleCard { picture, place }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CardPicture {
    /// Файл, как если бы он лежал клипом во весь срок частиц.
    File(Box<PlaybackClip>),
    /// Куски другого клипа. Они едут с тем же монтажом, и искать их надо в нём.
    Clips(Vec<ClipId>),
}

essence::essence! {
    enum CardPicture { File(part), Clips(part) }
}

impl ParticleCard {
    /// `None` — картинку не выбрали или её больше нет.
    pub(super) fn of(
        project: &Project,
        track: &Track,
        neighbours: &[Track],
        clip: &Clip,
        knowledge: &Knowledge,
    ) -> Option<Self> {
        match clip.simulation()?.picture()? {
            ParticlePicture::Media(_) => {
                let own = clip.particle_file_clip()?;
                let place = project.area_of_file(&own)?;
                let own = PlaybackClip::alone(project, track, neighbours, &own, knowledge);
                Some(Self {
                    picture: CardPicture::File(Box::new(own)),
                    place,
                })
            }
            ParticlePicture::Clips(pieces) => {
                let clips = neighbours.iter().flat_map(|track| track.clips());
                let clips = clips.filter(|clip| pieces.contains(&clip.id()));
                let places =
                    clips.filter_map(|clip| place_on_frame(project, neighbours, clip, knowledge));
                let corners: Vec<MaskVector> = places.flat_map(LaidArea::corners).collect();
                Some(Self {
                    picture: CardPicture::Clips(pieces.clone()),
                    place: LaidArea::around(corners)?,
                })
            }
        }
    }
}
