//! Составные клипы в файле проекта: каждый — отдельный монтаж со своим именем и длиной.

use super::charts::{chart_file, chart_of};
use super::drawings::{source_file, source_of};
use super::effects::Shelf;
use super::error::LoadError;
use super::formats::{size_file, size_of};
use super::knobs::knob_id_of;
use super::outside;
use super::read::{clip_of, montage_of, streams_file_of};
use super::schema::{
    CompoundFile, EndLengthsFile, LookFile, MarkerFile, MediaStreamsFile, TrackFile, TransitionFile,
};
use super::write::{clip_file, marker_file, track_file, transition_file};
use crate::model::ids::CompoundId;
use crate::model::project::restore::{CompoundRestore, LookRestore};
use crate::model::project::{EndLengths, Look, MontageView, Project, SequenceId};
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
                drawing: compound.file().map(source_file),
                chart: compound.chart().map(chart_file),
                frame: compound.frame().map(size_file),
                outside: compound.outside().iter().map(outside::knob_file).collect(),
                ends: compound.ends().map(|ends| EndLengthsFile {
                    entrance_ticks: ends.entrance.ticks(),
                    exit_ticks: ends.exit.ticks(),
                }),
                looks: compound.looks().iter().map(look_file).collect(),
                tracks,
                markers,
                transitions,
            })
        })
        .collect()
}

fn look_file(look: &Look) -> LookFile {
    LookFile {
        id: look.id().as_str().to_owned(),
        name: look.name().to_owned(),
        clips: look.clips().map(clip_file).collect(),
    }
}

fn look_of(file: &LookFile, shelf: &Shelf) -> Result<LookRestore, LoadError> {
    Ok(LookRestore {
        id: knob_id_of(&file.id)?,
        name: file.name.clone(),
        clips: file
            .clips
            .iter()
            .map(|clip| clip_of(clip, shelf))
            .collect::<Result<_, _>>()?,
    })
}

pub(super) fn compound_of(
    file: &CompoundFile,
    shelf: &Shelf,
) -> Result<CompoundRestore, LoadError> {
    Ok(CompoundRestore {
        id: CompoundId::from_value(file.id),
        name: file.name.clone(),
        length: Time::from_ticks(file.length_ticks),
        streams: streams_file_of(file.streams),
        file: file.drawing.as_ref().map(source_of),
        chart: file.chart.as_ref().map(chart_of),
        frame: file.frame.as_ref().map(size_of).transpose()?,
        outside: file
            .outside
            .iter()
            .map(outside::knob_of)
            .collect::<Result<_, _>>()?,
        // Отрицательная отметка увела бы деталь за край.
        ends: file.ends.map(|ends| EndLengths {
            entrance: Time::from_ticks(ends.entrance_ticks.max(0)),
            exit: Time::from_ticks(ends.exit_ticks.max(0)),
        }),
        looks: file
            .looks
            .iter()
            .map(|look| look_of(look, shelf))
            .collect::<Result<_, _>>()?,
        montage: montage_of(&file.tracks, &file.markers, &file.transitions, shelf)?,
    })
}
