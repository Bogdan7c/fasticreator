//! Звук, под который движутся клипы: редактор слушает его в фоне, а помощники — перед работой.
use super::made_sounds;
use crate::model::{
    ear::{SoundKey, SoundSpectrum},
    knowledge::Knowledge,
    media::MediaContentKey,
    project::{PlayedKey, Project},
};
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
/// не знают того, что уже услышал редактор. Нечитаемый файл молчит, как и в редакторе. Отвечает проектом под звуком и
/// `knowledge` вместе с услышанным.
pub(crate) fn hear_for_motions(
    project: Project,
    knowledge: &Knowledge,
    cancel: &AtomicBool,
) -> Result<(Project, Knowledge), EngineError> {
    let mut knowledge = knowledge.clone();
    let mut project = knowledge.hear(&project);
    // Инструмент, ручку которого ведёт услышанное, звучит уже иначе, и слушают его ещё раз. Кругов среди таких связей
    // документ не держит, поэтому вопросы кончаются.
    loop {
        let unheard = project.unheard_sounds(&knowledge);
        if unheard.is_empty() {
            return Ok((project, knowledge));
        }
        let mut heard = knowledge.heard().clone();
        for key in unheard {
            let sound = match key {
                SoundKey::File(file) => hear_file(&project, file, cancel)?,
                SoundKey::Played(played) => hear_instrument(&project, played, cancel)?,
            };
            heard = heard.with(key, sound);
        }
        knowledge = knowledge.with_heard(heard);
        project = knowledge.hear(&project);
    }
}

type Heard = Option<Arc<dyn SoundSpectrum>>;

fn hear_file(
    project: &Project,
    file: MediaContentKey,
    cancel: &AtomicBool,
) -> Result<Heard, EngineError> {
    let path = project
        .media_source(file.media())
        .and_then(|source| source.asset_path());
    let Some(path) = path else {
        return Ok(None);
    };
    match hear_bands(Path::new(path), cancel) {
        Ok(bands) => Ok(Some(spectrum_of(Arc::new(bands)))),
        Err(EngineError::Cancelled) => Err(EngineError::Cancelled),
        Err(error) => {
            eprintln!("Файл {path} не удалось прослушать: {error}");
            Ok(None)
        }
    }
}

fn hear_instrument(
    project: &Project,
    played: PlayedKey,
    cancel: &AtomicBool,
) -> Result<Heard, EngineError> {
    match made_sounds::listen(project, played, cancel) {
        Ok(sound) => Ok(sound.map(|sound| sound.spectrum)),
        Err(EngineError::Cancelled) => Err(EngineError::Cancelled),
        Err(error) => {
            eprintln!("Инструмент не удалось послушать: {error}");
            Ok(None)
        }
    }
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
