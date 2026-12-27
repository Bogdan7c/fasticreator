//! Звук, под который движутся клипы: редактор слушает его в фоне, а помощники — перед работой.
use crate::model::{ear::SoundSpectrum, knowledge::Knowledge, project::Project};
use media_engine::{
    analysis::{SoundBands, hear_bands},
    error::EngineError,
};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

/// Звук, который движок разложил по частотам, глазами документа.
#[derive(Debug)]
struct HeardBands(Arc<SoundBands>);

impl SoundSpectrum for HeardBands {
    fn steps_per_second(&self) -> u32 {
        SoundBands::STEPS_PER_SECOND
    }

    fn power_between(&self, low: f32, high: f32) -> Vec<f32> {
        self.0.power_between(low, high)
    }
}

/// Прослушанный движком файл в том виде, в каком его держит документ.
pub(crate) fn spectrum_of(bands: Arc<SoundBands>) -> Arc<dyn SoundSpectrum> {
    Arc::new(HeardBands(bands))
}

/// Слушает всё, под что в проекте что-то движется, и раздаёт это клипам. Нужен помощникам: они открывают проект сами и
/// не знают того, что уже услышал редактор. Нечитаемый файл молчит, как и в редакторе. Отвечает проектом, который идёт
/// под звук, и `knowledge` вместе с услышанным.
pub(crate) fn hear_for_motions(
    project: Project,
    knowledge: &Knowledge,
    cancel: &AtomicBool,
) -> Result<(Project, Knowledge), EngineError> {
    let project = project.moving_to(knowledge);
    let mut heard = knowledge.heard().clone();
    for file in project.unheard_sounds(knowledge) {
        let path = project
            .media_source(file.media())
            .and_then(|source| source.asset_path());
        let bands = path.map(|path| hear_bands(Path::new(path), cancel));
        let sound = match bands {
            Some(Ok(bands)) => Some(spectrum_of(Arc::new(bands))),
            Some(Err(EngineError::Cancelled)) => return Err(EngineError::Cancelled),
            Some(Err(error)) => {
                eprintln!(
                    "Файл {} не удалось прослушать: {error}",
                    path.unwrap_or_default()
                );
                None
            }
            None => None,
        };
        heard = heard.with(file, sound);
    }
    let knowledge = knowledge.with_heard(heard);
    Ok((project.moving_to(&knowledge), knowledge))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        ear::{Ear, EarSource},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        motion::{Cycle, CycleKind, MotionKind, Subject},
        project::{ClipSpec, MotionEdit, Speed, TrackKind},
        time::{Time, TimeRange},
    };
    use crate::test_support::DirectEdits;
    use media_engine::test_support::media;

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).unwrap()
    }

    /// Помощник экспорта открыл проект сам: под музыку титр у него прыгает так же.
    #[test]
    fn a_helper_hears_the_project_it_opened() {
        let beats = media(
            "helper-beats.wav",
            "-f lavfi -i aevalsrc=if(lt(mod(t\\,1)\\,0.1)\\,0.8*sin(2*PI*55*t)\\,0):s=48000:d=4",
        );
        let mut project = Project::new(Default::default());
        let streams = MediaStreams::only(MediaKind::Audio);
        let mut add = |path: &str| {
            let spec = MediaSourceSpec::new(path, streams, seconds(4.0)).with_path(path);
            let source = project.add_source(spec).unwrap();
            let track = project.add_track(TrackKind::Audio, "A");
            let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
            let audio = MediaKind::Audio;
            let clip = ClipSpec::media_stream("a", source, audio, range, Time::ZERO, Speed::NORMAL);
            project.add_clip(track, clip).unwrap();
        };
        add(beats.to_str().unwrap());
        // Потерянный файл не мешает услышать остальное.
        add("/nonexistent/song.wav");
        let track = project.add_track(TrackKind::Text, "T");
        let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
        let title = ClipSpec::text("Boom", "Boom", range);
        let title = project.add_clip(track, title).unwrap();
        let pulse = Cycle::new(CycleKind::Pulse, Subject::Letters)
            .heard_by(Ear::new(EarSource::Everything, (20.0, 150.0)));
        let edit = MotionEdit::Add(MotionKind::Cycle(pulse));
        project.edit_clip_motion(title, edit).unwrap();

        let stopped = hear_for_motions(
            project.clone(),
            &Knowledge::default(),
            &AtomicBool::new(true),
        );
        assert!(matches!(stopped, Err(EngineError::Cancelled)));
        let nothing = Knowledge::default();
        let heard = hear_for_motions(project, &nothing, &AtomicBool::new(false));
        let (project, _) = heard.unwrap();
        let clip = project.clip(title).unwrap();
        let size = |at| {
            let poses = clip
                .motions()
                .poses_at(seconds(at), clip.duration(), clip.crowd(), |_| 1);
            poses[0].poses[0].scale
        };
        assert!(size(2.02) > 110.0 && size(2.6) == 100.0);
    }
}
