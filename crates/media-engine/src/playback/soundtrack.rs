//! Звук монтажа на той скорости, с которой его сейчас играют.
//!
//! На обычной скорости звук идёт прямо из сведения. На любой другой, в том числе назад,
//! сведение служит исходником той же цепочки, что меняет скорость файла: высота остаётся
//! прежней, и речь можно разобрать.
use crate::{
    audio::{AudioMixer, SoftEdge, SoundLevels, Tidiness, Urgency},
    decode::{
        audio::{AudioReader, AudioShape},
        plain_sound::PlainSound,
    },
    error::Result,
    journal::CurrentWork,
    render::LayerIssue,
    time::MediaTime,
    timeline::{AudioFormat, PlaybackSpeed, Timeline},
};
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

/// Быстрее звук превращается в кашу, а читать его с диска всё дороже: дальше — тишина.
const FASTEST_AUDIBLE: f64 = 4.0;
/// Назад звук читается кусками, и каждый начинается раньше прошлого. Лимитер и эффекты успевают
/// войти в ход за это время перед куском, поэтому на стыках нет ступенек.
const WARM_UP: MediaTime = MediaTime::from_ticks(crate::time::TICKS_PER_SECOND / 4);
/// Отсчётов в одном показании индикаторов, около 20 мс.
const METER_FRAMES: usize = 1024;
/// Точность, с которой скорость переводится в дробь.
const RATE_DENOMINATOR: i64 = 1000;

/// Слышен ли монтаж на этой скорости.
pub(super) fn is_audible(rate: f64) -> bool {
    rate != 0.0 && rate.abs() <= FASTEST_AUDIBLE
}

/// Сведение, общее у проигрывателя и у цепочки скорости: монтаж правят прямо во время игры.
struct Desk {
    mixer: AudioMixer,
    timeline: Arc<Timeline>,
    issues: Vec<LayerIssue>,
    /// Громкость прочитанного и отсчёты монтажа, которым она принадлежит.
    measured: Vec<(std::ops::Range<i64>, SoundLevels)>,
}

/// Сведение как обычный звук, который читают с любого места.
struct MixedSound {
    desk: Rc<RefCell<Desk>>,
    format: AudioFormat,
    /// Сколько отсчётов сводится вхолостую перед куском, который не продолжает прошлый.
    warm_up: i64,
    /// Отсчёт, на котором кончился прошлый кусок.
    next_sample: Option<i64>,
}

impl MixedSound {
    fn warm_up_before(&self, at: i64) {
        let from = (at - self.warm_up).max(0);
        let desk = &mut *self.desk.borrow_mut();
        let issues = desk.mixer.warm_up(&desk.timeline, self.format, from..at);
        desk.issues.extend(issues);
    }
}

impl PlainSound for MixedSound {
    fn format(&self) -> AudioFormat {
        self.format
    }

    fn read_at(&mut self, at: i64, target: &mut [f32]) -> Result<()> {
        let channels = usize::from(self.format.channels.max(1));
        if self.next_sample != Some(at) {
            self.desk.borrow_mut().mixer.start_over();
            self.warm_up_before(at);
        }
        let desk = &mut *self.desk.borrow_mut();
        let mut start = at;
        for portion in target.chunks_mut(METER_FRAMES * channels) {
            let issues = desk.mixer.mix(&desk.timeline, self.format, start, portion);
            desk.issues.extend(issues);
            let end = start + (portion.len() / channels) as i64;
            desk.measured.push((start..end, desk.mixer.take_levels()));
            start = end;
        }
        self.next_sample = Some(start);
        Ok(())
    }

    /// Монтаж могут удлинить, пока он играет, поэтому конца у звука нет: за краем тишина.
    fn length(&self) -> i64 {
        i64::MAX
    }
}

/// Откуда и как быстро идёт игра: по этому видно, когда прозвучит отсчёт монтажа.
struct Pace {
    from_sample: i64,
    /// Отсчётов монтажа за секунду игры; назад — меньше нуля.
    samples_per_second: f64,
}

impl Pace {
    /// Через сколько от старта зазвучит кусок. Назад его слышно с конца.
    fn heard_at(&self, samples: &std::ops::Range<i64>) -> Duration {
        let first = if self.samples_per_second < 0.0 {
            samples.end
        } else {
            samples.start
        };
        let seconds = (first - self.from_sample) as f64 / self.samples_per_second;
        Duration::try_from_secs_f64(seconds).unwrap_or(Duration::ZERO)
    }
}

enum Course {
    Normal { sound: MixedSound, next_sample: i64 },
    Stretched(AudioReader),
}

pub(super) struct Soundtrack {
    desk: Rc<RefCell<Desk>>,
    course: Option<Course>,
    pace: Option<Pace>,
}

impl Soundtrack {
    pub(super) fn new(timeline: Arc<Timeline>) -> Self {
        let mut mixer = AudioMixer::new();
        mixer.set_urgency(Urgency::Live);
        Self {
            desk: Rc::new(RefCell::new(Desk {
                mixer,
                timeline,
                issues: Vec::new(),
                measured: Vec::new(),
            })),
            course: None,
            pace: None,
        }
    }

    /// Начинает чтение с момента `from` на скорости `rate`.
    pub(super) fn start(&mut self, format: AudioFormat, from: MediaTime, rate: f64) -> Result<()> {
        let sound = MixedSound {
            desk: self.desk.clone(),
            format,
            warm_up: if rate < 0.0 {
                WARM_UP.to_samples(format.sample_rate)
            } else {
                0
            },
            next_sample: None,
        };
        let mut desk = self.desk.borrow_mut();
        desk.measured.clear();
        desk.mixer.begin_playing(rate.abs());
        drop(desk);
        self.pace = Some(Pace {
            from_sample: from.to_samples(format.sample_rate),
            samples_per_second: rate * f64::from(format.sample_rate),
        });
        self.course = None;
        self.course = Some(if rate == 1.0 {
            Course::Normal {
                sound,
                next_sample: from.to_samples(format.sample_rate),
            }
        } else {
            let speed = PlaybackSpeed {
                numerator: (rate * RATE_DENOMINATOR as f64).round() as i64,
                denominator: RATE_DENOMINATOR,
            };
            let mut reader = AudioReader::over(Box::new(sound), AudioShape { format, speed });
            reader.seek(from)?;
            Course::Stretched(reader)
        });
        Ok(())
    }

    /// Сюда поток звука кладёт номер куска, который сводит.
    pub(super) fn work(&self) -> CurrentWork {
        self.desk.borrow().mixer.work()
    }

    /// Свежий снимок монтажа. Чтение продолжается с того же места.
    pub(super) fn show(&mut self, timeline: &Arc<Timeline>) {
        self.desk.borrow_mut().timeline = timeline.clone();
    }

    /// За сколько стихает клип, который убрали посреди звучания.
    pub(super) fn set_soft_edge(&mut self, edge: SoftEdge) {
        self.desk.borrow_mut().mixer.set_soft_edge(edge);
    }

    /// Забывает прошлые сбои: монтаж изменился, пропавший файл мог вернуться.
    pub(super) fn retry_broken(&mut self) {
        self.desk.borrow_mut().mixer.retry_broken();
    }

    /// Звук замолчал: отдаёт память и замеры последних блоков графов. Видеокарту не ждёт.
    pub(super) fn tidy_up(&self) -> Tidiness {
        self.desk.borrow().mixer.tidy_up()
    }

    /// Следующий кусок звука; до первого [`Self::start`] и за краем монтажа — тишина.
    pub(super) fn read(&mut self, target: &mut [f32]) -> Result<()> {
        match &mut self.course {
            None => target.fill(0.0),
            Some(Course::Normal { sound, next_sample }) => {
                sound.read_at(*next_sample, target)?;
                *next_sample += (target.len() / usize::from(sound.format.channels.max(1))) as i64;
            }
            Some(Course::Stretched(reader)) => {
                reader.read(target)?;
            }
        }
        Ok(())
    }

    /// Сбои клипов, о которых ещё не говорили.
    pub(super) fn take_issues(&mut self) -> Vec<LayerIssue> {
        std::mem::take(&mut self.desk.borrow_mut().issues)
    }

    /// Громкость прочитанного с прошлого вопроса: через сколько от старта она прозвучит.
    pub(super) fn take_levels(&mut self) -> Vec<(Duration, SoundLevels)> {
        let measured = std::mem::take(&mut self.desk.borrow_mut().measured);
        let Some(pace) = &self.pace else {
            return Vec::new();
        };
        let mut levels: Vec<_> = measured
            .into_iter()
            .map(|(samples, levels)| (pace.heard_at(&samples), levels))
            .collect();
        levels.sort_by_key(|(at, _)| *at);
        levels
    }
}

#[cfg(test)]
mod restart_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        test_support::{FixedStyle, media, range, seconds, segment, timeline},
        timeline::{AudioClip, Effects, VisualStyle},
    };

    const RATE: usize = 48_000;

    impl Timeline {
        /// Звук, который получает карта, теми же кусками, какими его досыпает поток звука.
        pub(crate) fn as_played(&self, from: MediaTime, rate: f64, length: usize) -> Vec<f32> {
            let mut soundtrack = Soundtrack::new(Arc::new(self.clone()));
            self.play_on(&mut soundtrack, from, rate, length)
        }

        fn play_on(
            &self,
            soundtrack: &mut Soundtrack,
            from: MediaTime,
            rate: f64,
            length: usize,
        ) -> Vec<f32> {
            use crate::playback::sound::{BLOCK_FRAMES, CHANNELS};
            soundtrack.start(self.audio, from, rate).unwrap();
            let mut played = Vec::new();
            let mut block = vec![0.0; BLOCK_FRAMES * CHANNELS];
            while played.len() < length {
                soundtrack.read(&mut block).unwrap();
                assert_eq!(soundtrack.take_issues(), vec![]);
                played.extend_from_slice(&block);
            }
            played.truncate(length);
            played
        }
    }

    impl crate::audio::golden::SoundCase {
        pub(crate) fn as_played(&self) -> Vec<f32> {
            self.timeline
                .as_played(self.range.start, 1.0, self.length())
        }

        /// То же место, сыгранное с конца к началу.
        pub(crate) fn as_played_backward(&self) -> Vec<f32> {
            self.timeline.as_played(self.range.end, -1.0, self.length())
        }

        /// То же место, сыгранное второй раз подряд, как после паузы: сведение осталось прежним.
        pub(crate) fn as_replayed(&self) -> Vec<f32> {
            let mut soundtrack = Soundtrack::new(Arc::new(self.timeline.clone()));
            let mut play = || {
                let (from, length) = (self.range.start, self.length());
                self.timeline.play_on(&mut soundtrack, from, 1.0, length)
            };
            play();
            play()
        }
    }

    /// Громкость растёт на 0,1 в секунду: по значению виден момент монтажа.
    fn ramp() -> Arc<Timeline> {
        let path = media(
            "shuttle-ramp.wav",
            "-f lavfi -i aevalsrc=t/10|t/10:s=48000:d=6 -c:a pcm_f32le",
        );
        let mut montage = timeline(Vec::new());
        montage.audio_clips = vec![AudioClip {
            id: 1,
            height: 0,
            range: range(0.0, 6.0),
            tail: MediaTime::ZERO,
            segment: segment(path, 0.0),
            style: Arc::new(FixedStyle(VisualStyle::default(), 1.0)),
            effects: Effects::default(),
            fade_in: MediaTime::ZERO,
            fade_out: MediaTime::ZERO,
            cleaning: None,
        }];
        Arc::new(montage)
    }

    #[test]
    fn sound_follows_the_picture_at_every_audible_speed() {
        for rate in [1.0, 2.0, 4.0, 0.5, -1.0, -2.0] {
            let montage = ramp();
            let mut soundtrack = Soundtrack::new(montage.clone());
            soundtrack.start(montage.audio, seconds(3.0), rate).unwrap();
            let mut heard = vec![0.0; RATE];
            soundtrack.read(&mut heard).unwrap();
            assert_eq!(soundtrack.take_issues(), vec![]);
            // Полсекунды игры: через четверть секунды звучит момент 3 + rate / 4.
            let actual = f64::from(heard[RATE / 2]);
            let expected = (3.0 + rate / 4.0) / 10.0;
            assert!(
                (actual - expected).abs() < 0.006,
                "{rate}x: {actual} вместо {expected}"
            );
            // Показания принадлежат тому моменту игры, в который звук слышно.
            let levels = soundtrack.take_levels();
            assert!(levels.is_sorted_by_key(|(at, _)| *at));
            let shown = levels.iter().rfind(|(at, _)| at.as_secs_f64() <= 0.25);
            let shown = f64::from(shown.unwrap().1.output[0]);
            assert!(
                (shown - expected).abs() < 0.01,
                "{rate}x: индикатор {shown} вместо {expected}"
            );
        }
    }

    #[test]
    fn silence_waits_beyond_both_ends() {
        for (from, rate) in [(5.9, 2.0), (0.1, -2.0)] {
            let montage = ramp();
            let mut soundtrack = Soundtrack::new(montage.clone());
            soundtrack
                .start(montage.audio, seconds(from), rate)
                .unwrap();
            let mut heard = vec![0.0; RATE];
            soundtrack.read(&mut heard).unwrap();
            assert_eq!(heard.last(), Some(&0.0), "{rate}x");
        }
    }

    /// Монтаж удлинили, пока он играет на перемотке: звук продолжается вместе с картинкой.
    #[test]
    fn a_longer_montage_keeps_sounding_during_the_shuttle() {
        let long = ramp();
        let mut short = (*long).clone();
        short.duration = seconds(1.0);
        short.audio_clips[0].range = range(0.0, 1.0);
        let mut soundtrack = Soundtrack::new(Arc::new(short));
        soundtrack.start(long.audio, seconds(0.5), 2.0).unwrap();
        let mut heard = vec![0.0; RATE];
        soundtrack.read(&mut heard).unwrap();
        soundtrack.show(&long);
        soundtrack.read(&mut heard).unwrap();
        assert!(heard[RATE - 1] > 0.2, "{}", heard[RATE - 1]);
    }

    /// Перегруз кончается незадолго до стыка кусков, на которые звук режется при ходе назад.
    /// Лимитер ещё отпускает, и на стыке звук обязан быть тем же, что и при ходе вперёд.
    #[test]
    fn overloaded_sound_is_the_same_backward() {
        let mut montage = (*ramp()).clone();
        let mut burst = montage.audio_clips[0].clone();
        burst.id = 2;
        burst.range = range(0.0, 2.4);
        burst.style = Arc::new(FixedStyle(VisualStyle::default(), 20.0));
        montage.audio_clips.push(burst);
        let montage = Arc::new(montage);
        let read = |from: f64, rate: f64| {
            let mut soundtrack = Soundtrack::new(montage.clone());
            soundtrack
                .start(montage.audio, seconds(from), rate)
                .unwrap();
            let mut heard = vec![0.0; RATE * 4];
            soundtrack.read(&mut heard).unwrap();
            heard
        };
        let (forward, backward) = (read(1.0, 1.0), read(3.0, -1.0));
        // Каналы одинаковые, поэтому порядок внутри пары не важен.
        let apart = forward.iter().zip(backward.iter().rev());
        // Начало прямого хода пропускаем: он стартовал посреди перегруза и сам ещё не вошёл в ход.
        let apart = apart
            .map(|(left, right)| (left - right).abs())
            .skip(RATE / 2);
        let worst = apart.fold(0.0, f32::max);
        assert!(worst < 0.001, "{worst}");
    }

    /// Сколько раз файл сейчас открыт у нашего процесса.
    #[cfg(target_os = "linux")]
    fn times_open(path: &std::path::Path) -> usize {
        let path = path.canonicalize().unwrap();
        let open = std::fs::read_dir("/proc/self/fd").unwrap();
        // Пока читаем список, соседние тесты закрывают свои файлы: их ссылок уже нет.
        open.filter_map(|entry| std::fs::read_link(entry.ok()?.path()).ok())
            .filter(|target| *target == path)
            .count()
    }

    /// Монтаж из сотни коротких склеек. Файлы пройденных клипов закрываются, в какую сторону ни
    /// играть; составной клип внутри себя ведёт себя так же.
    #[cfg(target_os = "linux")]
    #[test]
    fn passed_clips_close_their_files_in_both_directions() {
        const CLIPS: u64 = 100;
        const LENGTH: f64 = 0.05;
        /// Между кусками открыты клипы у края последнего. Без закрытия каждые полсекунды хода
        /// назад добавляли бы ещё два.
        const NEARBY: usize = 4;
        let montage = |file: &str| {
            let path = media(
                file,
                "-f lavfi -i aevalsrc=0.1|0.1:s=48000:d=1 -c:a pcm_f32le",
            );
            let clips = (0..CLIPS).map(|index| {
                let start = index as f64 * LENGTH;
                crate::test_support::audio_clip(index, path.clone(), start, start + LENGTH, 0.2)
            });
            let mut montage = timeline(Vec::new());
            montage.audio_clips = clips.collect();
            montage.duration = seconds(CLIPS as f64 * LENGTH);
            (montage, path)
        };
        let (flat, flat_file) = montage("closing-flat.wav");
        let (inner, inner_file) = montage("closing-nested.wav");
        let mut nested = timeline(Vec::new());
        let mut outer = crate::test_support::audio_clip(1, "".into(), 0.0, 5.0, 0.0);
        outer.segment.material = crate::timeline::Material::Montage(Arc::new(inner));
        nested.audio_clips = vec![outer];
        for (montage, path) in [(flat, flat_file), (nested, inner_file)] {
            let montage = Arc::new(montage);
            for (from, rate) in [(0.0, 1.0), (5.0, -1.0)] {
                let mut soundtrack = Soundtrack::new(montage.clone());
                soundtrack
                    .start(montage.audio, seconds(from), rate)
                    .unwrap();
                let mut most = 0;
                let mut heard = vec![0.0; RATE / 10 * 2];
                for _ in 0..45 {
                    soundtrack.read(&mut heard).unwrap();
                    assert!(heard.iter().all(|sample| *sample > 0.05), "{rate}x");
                    most = most.max(times_open(&path));
                }
                assert!((1..=NEARBY).contains(&most), "{rate}x: открыт {most} раз");
            }
        }
    }

    #[test]
    fn too_fast_and_frozen_playback_is_silent() {
        assert!(is_audible(-4.0) && is_audible(0.5));
        assert!(!is_audible(8.0) && !is_audible(-8.0) && !is_audible(0.0));
    }
}
