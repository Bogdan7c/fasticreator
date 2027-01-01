//! Речь монтажа текстом: кто слушает, какой моделью и где это на таймлайне.
//!
//! Текст принадлежит файлу и лежит в кеше. На монтаж его переносит [`montage`], заново после
//! каждой правки, поэтому разъехаться с клипами он не может.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake;
mod montage;

pub use media_engine::transcript::{Hearing, ListeningMeans};
pub use montage::{SpeechMaterial, SpokenMontage, speech_print};
use std::path::Path;

use media_engine::SeenFile;
use media_engine::transcript::{
    HeardSpeech, Listener, ListeningTurn, Reach, Sign, SpeechNeed, SpeechProgress,
};

/// Речь открытого проекта: что заказано и что уже слышно. Слушает её не тот, кто заказывает, а тот, кто позвал [`listen`](Self::listen).
pub trait SpeechListening: Send + Sync {
    /// Каков файл сейчас. `None` — его нет на месте: о пропавшем не просят. Ходит на диск.
    fn look_at(&self, source: &Path) -> Option<SeenFile>;
    /// Дело начинает новый слушатель. Прежний его теряет: ни просить, ни слушать он больше не вправе.
    fn begin(&self) -> ListeningTurn;
    /// Говорит, что нужно теперь и какими файлы заказа только что увидели; прежние просьбы забываются. После неудачи пробует снова. На диск не ходит. `false` — дело уже у
    /// другого, и ничего не изменилось.
    #[must_use = "отказ значит, что дело больше не у того, кто просит"]
    fn want(
        &self,
        turn: ListeningTurn,
        listener: Listener,
        order: (Vec<SpeechNeed>, Vec<SeenFile>),
        reach: Reach,
    ) -> bool;
    /// Забывает и заказ, и услышанное: на диске оно остаётся. Дела нет больше ни у кого.
    fn stop(&self);
    /// Что расслышано и всё ли это: разом, одного и того же мига.
    fn heard(&self) -> HeardSpeech;
    /// `None`: ничего не заказано.
    fn progress(&self) -> Option<SpeechProgress>;
    /// Слушает заказанное, пока не станет известно всё или пока `watch` не ответит, что хватит. `false` — дело тем временем отдали другому.
    fn listen(
        &self,
        turn: ListeningTurn,
        means: &ListeningMeans<'_>,
        watch: &mut dyn FnMut(Sign) -> bool,
    ) -> bool;
}

/// Настоящее распознавание: нейросеть на видеокарте.
impl SpeechListening for Hearing {
    fn look_at(&self, source: &Path) -> Option<SeenFile> {
        SeenFile::of(source).ok()
    }

    fn begin(&self) -> ListeningTurn {
        Self::begin(self)
    }

    fn want(
        &self,
        turn: ListeningTurn,
        listener: Listener,
        order: (Vec<SpeechNeed>, Vec<SeenFile>),
        reach: Reach,
    ) -> bool {
        Self::want(self, turn, listener, order, reach)
    }

    fn stop(&self) {
        Self::stop(self);
    }

    fn heard(&self) -> HeardSpeech {
        Self::heard(self)
    }

    fn progress(&self) -> Option<SpeechProgress> {
        Self::progress(self)
    }

    fn listen(
        &self,
        turn: ListeningTurn,
        means: &ListeningMeans<'_>,
        watch: &mut dyn FnMut(Sign) -> bool,
    ) -> bool {
        Self::listen(self, turn, means, watch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache_care::{CacheCare, CacheKind};
    use crate::model::media::{MediaSourceSpec, MediaStreams};
    use crate::model::project::{ClipSpec, MediaPlace, NewTrackPlace, Project, Speed};
    use crate::model::speech_fixes::SpeechFixes;
    use crate::model::time::{Time, TimeRange};
    use crate::test_support::DirectEdits;
    use crate::test_support::TempDir;
    use crate::{automation::SoundAutomation, plan::PlaybackPlan};
    use media_engine::Neural;
    use media_engine::{
        error::EngineError,
        test_support::{gpu, media, tiny_speech_model, tiny_timing_model},
        time::MediaTime,
    };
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
        let speech = Hearing::default();
        let listener = Listener {
            model: "tiny".into(),
            files,
            words: Some(words),
            shelf: folder.path().join("texts"),
        };
        let files = speech.look_at(&source).into_iter().collect();
        let order = (montage.needs(Time::ZERO), files);
        let turn = speech.begin();
        assert!(speech.want(turn, listener, order, Reach::Everything));
        let network = || Ok(neural.clone());
        let means = ListeningMeans {
            network: &network,
            on_shelf: &|write| {
                write();
                true
            },
        };
        let start = Instant::now();
        speech.listen(turn, &means, &mut |_| {
            start.elapsed() < Duration::from_secs(60)
        });
        assert_eq!(speech.progress(), Some(SpeechProgress::Ready));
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

    /// Тексты стёрли посреди работы. С диска ушло только то, что на нём уже лежало, и сказано об этом честно: другой раз этот участок разбирают снова. Участок, который
    /// писали следом, цел. Файл молчит: его ответы ложатся на полку так же, а видеокарта для них не нужна.
    #[test]
    fn a_cleared_shelf_loses_only_what_was_on_it() {
        let source = media(
            "speech-cleared.wav",
            "-f lavfi -i anullsrc=r=16000:cl=mono -t 300 -c:a pcm_s16le",
        );
        let folder = TempDir::new("speech-cleared");
        let care = CacheCare::of(folder.path().join("cache"));
        let kind = CacheKind::Transcripts;
        let listener = Listener {
            model: "tiny".into(),
            files: folder.path().join("model"),
            words: None,
            shelf: care.folder(kind),
        };
        let network = || Err(EngineError::Neural("тишину слушать незачем".into()));
        let on_shelf = |write: &mut dyn FnMut()| {
            let writing = care.write(kind, &|| false);
            write();
            writing.is_some()
        };
        let means = ListeningMeans {
            network: &network,
            on_shelf: &on_shelf,
        };
        let need = |end| SpeechNeed {
            source: source.clone(),
            start: MediaTime::ZERO,
            end: MediaTime::from_secs_f64(end),
            focus: MediaTime::ZERO,
        };
        let speech = Hearing::default();
        let order = || (vec![need(300.0)], vec![SeenFile::of(&source).unwrap()]);
        let turn = speech.begin();
        assert!(speech.want(turn, listener.clone(), order(), Reach::Everything));
        let start = Instant::now();
        let mut freed = 0;
        speech.listen(turn, &means, &mut |_| {
            if freed == 0 {
                // Ничего ещё не дописано — стирать нечего, и пробуют снова.
                freed = care.clear(&[kind], &|| false).freed;
            }
            start.elapsed() < Duration::from_secs(60)
        });
        assert!(freed > 0, "на полку так ничего и не легло");
        assert_eq!(speech.progress(), Some(SpeechProgress::Ready));
        let again = |reach| {
            let speech = Hearing::default();
            let turn = speech.begin();
            assert!(speech.want(turn, listener.clone(), order(), reach));
            speech.listen(turn, &means, &mut |_| true);
            speech.progress().unwrap()
        };
        assert_eq!(again(Reach::Stored), SpeechProgress::Missing);
        assert_eq!(again(Reach::Everything), SpeechProgress::Ready);
        assert_eq!(again(Reach::Stored), SpeechProgress::Ready);
    }
}
