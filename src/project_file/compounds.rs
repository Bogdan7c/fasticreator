//! Составные клипы в файле проекта: каждый — отдельный монтаж со своим именем и длиной.

use super::error::LoadError;
use super::luts::LutShelf;
use super::read::{montage_of, streams_file_of};
use super::schema::{CompoundFile, MarkerFile, MediaStreamsFile, TrackFile, TransitionFile};
use super::write::{marker_file, track_file, transition_file};
use crate::model::ids::CompoundId;
use crate::model::project::restore::CompoundRestore;
use crate::model::project::{MontageView, Project, SequenceId};
use crate::model::time::Time;

/// Монтаж, разложенный по спискам файла: так записаны и главный, и содержимое составных клипов.
#[derive(Default)]
pub(super) struct MontageFile {
    pub(super) tracks: Vec<TrackFile>,
    pub(super) markers: Vec<MarkerFile>,
    pub(super) transitions: Vec<TransitionFile>,
}

pub(super) fn montage_file(montage: MontageView) -> MontageFile {
    MontageFile {
        tracks: montage.tracks().iter().map(track_file).collect(),
        markers: montage.markers().iter().map(marker_file).collect(),
        transitions: montage.transitions().iter().map(transition_file).collect(),
    }
}

pub(super) fn compound_files(project: &Project) -> Vec<CompoundFile> {
    let compounds = project.compounds().iter();
    compounds
        .filter_map(|compound| {
            let montage = project.montage(SequenceId::Compound(compound.id()))?;
            let MontageFile {
                tracks,
                markers,
                transitions,
            } = montage_file(montage);
            Some(CompoundFile {
                id: compound.id().value(),
                name: compound.name().to_owned(),
                length_ticks: compound.length().ticks(),
                streams: MediaStreamsFile {
                    video: compound.streams().video,
                    audio: compound.streams().audio,
                },
                tracks,
                markers,
                transitions,
            })
        })
        .collect()
}

pub(super) fn compound_of(
    file: &CompoundFile,
    luts: &LutShelf,
) -> Result<CompoundRestore, LoadError> {
    Ok(CompoundRestore {
        id: CompoundId::from_value(file.id),
        name: file.name.clone(),
        length: Time::from_ticks(file.length_ticks),
        streams: streams_file_of(file.streams),
        montage: montage_of(&file.tracks, &file.markers, &file.transitions, luts)?,
    })
}
