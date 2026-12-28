//! Речь монтажа текстом: кто слушает, какой моделью и где это на таймлайне.
//!
//! Текст принадлежит файлу и лежит в кеше. На монтаж его переносит [`montage`], заново после
//! каждой правки, поэтому разъехаться с клипами он не может.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake;
mod montage;

pub use montage::SpokenMontage;

use super::{cache_care::CacheKind, cache_folder::cache_folder};
use media_engine::{
    Neural,
    error::EngineError,
    transcript::{Listener, Reach, SpeechNeed, SpeechProgress, Transcriber, Transcripts},
};
use std::path::PathBuf;

const TEXTS_FOLDER: &str = CacheKind::Transcripts.folder();

/// Тот, кто слушает речь открытого монтажа.
pub trait SpeechListening {
    /// Папка с готовыми текстами.
    fn shelf(&self) -> PathBuf;
    /// Говорит, что нужно теперь; прежние просьбы забываются. После неудачи пробует снова.
    fn want(&mut self, listener: Listener, needs: Vec<SpeechNeed>, reach: Reach);
    /// Бросает работу и забывает услышанное: на диске оно остаётся.
    fn stop(&mut self);
    fn transcripts(&self) -> Transcripts;
    /// `None`: ничего не заказано.
    fn progress(&self) -> Option<SpeechProgress>;
}

/// Настоящее распознавание: нейросеть на видеокарте окна.
pub struct GpuSpeech {
    shelf: PathBuf,
    transcriber: Transcriber,
}

impl GpuSpeech {
    /// `wake` будит окно, когда появился новый текст.
    pub fn new(
        neural: Neural,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, EngineError> {
        Self::with_shelf(cache_folder(TEXTS_FOLDER), neural, wake)
    }

    fn with_shelf(
        shelf: PathBuf,
        neural: Neural,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, EngineError> {
        let transcriber = Transcriber::start(neural, wake)
            .map_err(|error| EngineError::Neural(error.to_string().into()))?;
        Ok(Self { shelf, transcriber })
    }
}

impl SpeechListening for GpuSpeech {
    fn shelf(&self) -> PathBuf {
        self.shelf.clone()
    }

    fn want(&mut self, listener: Listener, needs: Vec<SpeechNeed>, reach: Reach) {
        self.transcriber.want(listener, needs, reach);
    }

    fn stop(&mut self) {
        self.transcriber.stop();
    }

    fn transcripts(&self) -> Transcripts {
        self.transcriber.transcripts()
    }

    fn progress(&self) -> Option<SpeechProgress> {
        self.transcriber.progress()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::media::{MediaSourceSpec, MediaStreams};
    use crate::model::project::{ClipSpec, MediaPlace, NewTrackPlace, Project, Speed};
    use crate::model::speech_fixes::SpeechFixes;
    use crate::model::time::{Time, TimeRange};
    use crate::test_support::DirectEdits;
    use crate::test_support::TempDir;
    use crate::{automation::SoundAutomation, plan::PlaybackPlan};
    use media_engine::test_support::{gpu, media, tiny_speech_model, tiny_timing_model};
    use std::{
        collections::HashSet,
        time::{Duration, Instant},
    };

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).unwrap()
    }

    /// Весь путь без подмен: документ, файл на диске, сеть на видеокарте, строки на своих
    /// местах монтажа.
    #[test]
    fn a_real_file_becomes_lines_on_the_timeline() {
        let source = media(
            "speech-app-talk.mkv",
            "-f lavfi -i testsrc=s=64x64:r=5:d=20 \
             -f lavfi -i aevalsrc='0.2*sin(1500*t)*gt(mod(t,7),0.4)':s=48000:d=20 \
             -c:v ffv1 -c:a pcm_s16le",
        );
        let streams = MediaStreams {
            video: true,
            audio: true,
        };
        let mut project = Project::new(Default::default());
        let spec = MediaSourceSpec::new("talk", streams, seconds(20.0));
        let spec = spec.with_path(source.to_str().unwrap());
        let file = project.add_source(spec).unwrap();
        // Клип стоит с третьей секунды монтажа. Начало файла вырезать нельзя: крошечная модель
        // ставит слова именно туда.
        let range = TimeRange::new(seconds(3.0), seconds(18.0)).unwrap();
        let clip = ClipSpec::media("talk", file, range, Time::ZERO, Speed::NORMAL);
        let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
        project.insert_media(clip, place).unwrap();
        let plan = PlaybackPlan::snapshot(&project).unwrap();
        let (automation, offline) = (SoundAutomation::default(), HashSet::new());
        let montage = SpokenMontage::new(&plan, &automation, &offline, &SpeechFixes::default());

        let folder = TempDir::new("speech-app");
        let files = folder.path().join("model");
        tiny_speech_model(&files);
        let words = folder.path().join("words");
        tiny_timing_model(&words);
        let neural = Neural::start(gpu(), || {}).unwrap();
        let shelf = folder.path().join("texts");
        let mut speech = GpuSpeech::with_shelf(shelf, neural, || {}).unwrap();
        let listener = Listener {
            model: "tiny".into(),
            files,
            words: Some(words),
            shelf: speech.shelf(),
        };
        speech.want(listener, montage.needs(Time::ZERO), Reach::Everything);
        let start = Instant::now();
        loop {
            match speech.progress().unwrap() {
                SpeechProgress::Ready => break,
                SpeechProgress::Working(_) => assert!(start.elapsed() < Duration::from_secs(60)),
                other => panic!("{other:?}"),
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let heard: Vec<_> = speech.transcripts().of(&source).cloned().collect();
        assert!(!heard.is_empty(), "крошечная модель промолчала");
        let lines = montage.text(&speech.transcripts()).lines;
        assert!(!lines.is_empty(), "на монтаж ничего не попало: {heard:?}");
        for line in lines {
            let mut heard = heard.iter();
            let spoken = heard.find(|spoken| spoken.text == line.text).unwrap();
            let shift = line.start.as_secs_f64() - spoken.start.as_secs_f64();
            assert!((shift - 3.0).abs() < 1e-3, "{line:?} и {spoken:?}");
            // Слова едут на монтаж вместе с фразой.
            assert!(!line.words.is_empty());
            assert_eq!(line.words[0].start, line.start);
            assert_eq!(line.words.last().unwrap().end, line.end);
        }
    }
}
