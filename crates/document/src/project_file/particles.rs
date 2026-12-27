//! Частицы в файле проекта.
use super::{
    error::LoadError,
    keyframes::{knob_animation_file, knob_animation_of},
    knobs::{knob_values_file, knob_values_of},
    labels::{label_of, labels_file},
    schema::{ParticlePictureFile, ParticlesFile, PastSpanFile},
};
use crate::model::{
    ids::{ClipId, MediaId},
    simulation::{
        ForceNumber, MeetingKind, ParticlePicture, PastKeys, PastSpan, Simulation, SimulationParts,
    },
    time::Time,
};
use property::Id;

pub(super) fn particles_file(simulation: &Simulation) -> ParticlesFile {
    let numbers = |clips: &[ClipId]| clips.iter().map(|clip| clip.into()).collect::<Vec<_>>();
    ParticlesFile {
        preset: simulation.preset().map(|id| id.as_str().to_owned()),
        source: numbers(simulation.source()),
        picture: simulation.picture().map(|picture| match picture {
            ParticlePicture::Media(media) => ParticlePictureFile::Media(media.into()),
            ParticlePicture::Clips(pieces) => ParticlePictureFile::Clips(numbers(pieces)),
        }),
        lands_on: numbers(simulation.met(MeetingKind::LandsOn)),
        behind: numbers(simulation.met(MeetingKind::GoesBehind)),
        forces: simulation.forces().map(ForceNumber::value).collect(),
        force_labels: labels_file(
            simulation
                .labelled_forces()
                .map(|(force, label)| (force.value(), label)),
        ),
        values: knob_values_file(simulation.values()),
        animation: knob_animation_file(simulation.keyframes()),
        past: simulation
            .past()
            .spans()
            .iter()
            .map(|span| PastSpanFile {
                before_ticks: span.before.ticks(),
                animation: knob_animation_file(&span.keyframes),
            })
            .collect(),
    }
}

pub(super) fn particles_of(file: &ParticlesFile) -> Result<Simulation, LoadError> {
    let past = file.past.iter().map(|span| {
        Ok(PastSpan {
            before: Time::from_ticks(span.before_ticks),
            keyframes: knob_animation_of(&span.animation)?,
        })
    });
    let past: Vec<_> = past.collect::<Result<_, LoadError>>()?;
    let clips = |file: &[_]| file.iter().copied().map(ClipId::from).collect::<Vec<_>>();
    let parts = SimulationParts {
        // Набор мог остаться от другой версии: тогда возвращаться некуда, а сами частицы целы.
        preset: file.preset.as_deref().and_then(Id::new),
        past: PastKeys::restored(past),
        source: clips(&file.source),
        picture: file.picture.as_ref().map(|picture| match picture {
            ParticlePictureFile::Media(media) => ParticlePicture::Media(MediaId::from(*media)),
            ParticlePictureFile::Clips(pieces) => ParticlePicture::Clips(clips(pieces)),
        }),
        lands_on: clips(&file.lands_on),
        behind: clips(&file.behind),
        forces: file
            .forces
            .iter()
            .filter_map(|number| {
                let force = ForceNumber::new(*number)?;
                Some((force, label_of(*number, &file.force_labels)))
            })
            .collect(),
    };
    Ok(Simulation::restored(
        &knob_values_of(&file.values)?,
        knob_animation_of(&file.animation)?,
        parts,
    ))
}
