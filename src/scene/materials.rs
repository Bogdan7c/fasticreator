//! Файлы сценария: видео, фото, рисунки и слежение за предметом на видео.
use super::values::Refusal;
use crate::{
    drawings::{self, ReadDrawing},
    engine::{
        object_tracking::{order_for, path_of},
        provider::examine,
    },
    media::MediaPath,
    model::{
        media::MediaSourceSpec,
        project::{Project, TrackPlace},
        time::Time,
        tracking::MotionPath,
    },
    refusal_words::engine_error_text,
};
use media_engine::{Gpu, Neural, Validation, tracking::TrackingProgress};
use std::path::{Path, PathBuf};

pub(super) fn media_spec(path: &Path, still_length: Time) -> Result<MediaSourceSpec, Refusal> {
    let name = path.to_string_lossy();
    let path = MediaPath::new(&name).map_err(|_| format!("{name} is not a path"))?;
    let report = examine(&path, still_length).map_err(|error| engine_error_text(&error))?;
    Ok(report.into_source(&path))
}

pub(super) fn drawing(path: &Path) -> Result<ReadDrawing, Refusal> {
    let content = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let read = ReadDrawing::read(path, &content, &drawings::fonts_with(None));
    read.map_err(|error| format!("{}: {error}", path.display()))
}

/// Ведёт предмет по всему клипу и ждёт конца: сценарию без окна торопиться некуда.
pub(super) fn follow_object(
    project: &Project,
    place: &TrackPlace,
    file: PathBuf,
) -> Result<MotionPath, Refusal> {
    let gpu = Gpu::headless(Validation::from_environment()).map_err(|error| error.to_string())?;
    let neural = Neural::start(gpu.clone(), || {}).map_err(|error| error.to_string())?;
    let source = project.media_source(place.source);
    let profile = source.and_then(|source| source.color().profile());
    let mut sightings = Vec::new();
    let order = order_for(&place.into(), file, profile, None);
    // Кроме этого, сценарий ничем не занят: ждёт до конца.
    let is_wanted = || true;
    media_engine::tracking::track(&gpu, &neural, &order, &is_wanted, &mut |sighting, _| {
        sightings.push(sighting);
    })
    .map_err(|error| engine_error_text(&error))?;
    // Кадры до рамки приходят задом наперёд.
    sightings.sort_by_key(|sighting| sighting.from);
    let progress = TrackingProgress {
        sightings,
        share: 1.0,
        outcome: Some(Ok(())),
    };
    path_of(&progress, &place.outline).ok_or_else(|| "nothing was found in the video".into())
}
