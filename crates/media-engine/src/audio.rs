//! Общий звук таймлайна. Один микшер работает и для динамиков, и для экспорта.
use crate::{
    decode::audio::{AudioReader, AudioShape},
    error::{EngineError, Result},
    render::LayerIssue,
    time::MediaTime,
    timeline::{AudioClip, AudioFormat, Timeline},
};
use std::{collections::HashMap, path::PathBuf};

/// Как часто пересчитывать громкость по ключевым кадрам, в отсчётах (около 1,3 мс).
const GAIN_STEP: usize = 64;

struct OpenClip {
    path: PathBuf,
    /// Момент исходника, на который приходится начало клипа.
    source_start: MediaTime,
    reader: AudioReader,
    /// Отсчёт клипа, который читатель отдаст следующим.
    next_sample: i64,
}

#[derive(Default)]
pub struct AudioMixer {
    clips: HashMap<u64, OpenClip>,
    /// Клипы, о сбое которых уже сообщили: повторять то же на каждый блок незачем.
    broken: HashMap<u64, EngineError>,
}

impl AudioMixer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Записывает в `target` общий звук, начиная с отсчёта `start` от начала проекта.
    /// `format` задаёт получатель: у звуковой карты частота может быть своя.
    /// Клип со сбоем молчит, остальные продолжают звучать.
    pub fn mix(
        &mut self,
        timeline: &Timeline,
        format: AudioFormat,
        start: i64,
        target: &mut [f32],
    ) -> Vec<LayerIssue> {
        target.fill(0.0);
        let channels = usize::from(format.channels.max(1));
        let end = start + (target.len() / channels) as i64;
        let mut issues = Vec::new();
        for clip in &timeline.audio_clips {
            let from = clip.range.start.to_samples(format.sample_rate);
            let to = clip.range.end.to_samples(format.sample_rate);
            // У стоп-кадра звука нет: время в нём стоит.
            let silent = clip.segment.speed.is_frozen();
            if silent || to <= start || from >= end || self.broken.contains_key(&clip.id) {
                continue;
            }
            // Часть блока, которую занимает клип.
            let first = start.max(from);
            let offset = (first - start) as usize * channels;
            let length = (end.min(to) - first) as usize * channels;
            let block = &mut target[offset..offset + length];
            if let Err(error) = self.add_clip(format, clip, first - from, block) {
                self.broken.insert(clip.id, error.clone());
                issues.push(LayerIssue {
                    clip: clip.id,
                    error,
                });
            }
        }
        // Закрываем файлы, которые этому снимку монтажа больше не нужны рядом.
        self.clips.retain(|id, _| {
            timeline
                .audio_clips
                .iter()
                .any(|clip| clip.id == *id && clip.range.end.to_samples(format.sample_rate) > start)
        });
        for sample in target {
            *sample = sample.clamp(-1.0, 1.0);
        }
        issues
    }

    /// Забывает прошлые сбои: вызывается, когда монтаж изменился.
    pub fn retry_broken(&mut self) {
        self.broken.clear();
    }

    fn add_clip(
        &mut self,
        format: AudioFormat,
        clip: &AudioClip,
        clip_sample: i64,
        block: &mut [f32],
    ) -> Result<()> {
        let mut samples = vec![0.0; block.len()];
        let open = self.open_clip(format, clip, clip_sample)?;
        open.reader.read(&mut samples)?;
        let channels = usize::from(format.channels.max(1));
        open.next_sample = clip_sample + (samples.len() / channels) as i64;
        for (step, (target, source)) in block
            .chunks_mut(GAIN_STEP * channels)
            .zip(samples.chunks(GAIN_STEP * channels))
            .enumerate()
        {
            let inside = MediaTime::from_samples(
                clip_sample + (step * GAIN_STEP) as i64,
                format.sample_rate,
            );
            let gain =
                clip.style.gain_at(clip.range.start.saturating_add(inside)) * fade(clip, inside);
            for (sum, sample) in target.iter_mut().zip(source) {
                *sum += sample * gain;
            }
        }
        Ok(())
    }

    /// Читатель клипа, стоящий ровно на нужном отсчёте.
    fn open_clip(
        &mut self,
        format: AudioFormat,
        clip: &AudioClip,
        clip_sample: i64,
    ) -> Result<&mut OpenClip> {
        let shape = AudioShape {
            format,
            speed: clip.segment.speed,
            effects: clip.effects.clone(),
        };
        let reusable = self
            .clips
            .get(&clip.id)
            .is_some_and(|open| open.path == clip.segment.path && *open.reader.shape() == shape);
        if !reusable {
            let reader = AudioReader::open(&clip.segment.path, shape)?;
            self.clips.insert(
                clip.id,
                OpenClip {
                    path: clip.segment.path.clone(),
                    source_start: clip.segment.source_start,
                    reader,
                    next_sample: i64::MIN,
                },
            );
        }
        let Some(open) = self.clips.get_mut(&clip.id) else {
            return Err(EngineError::InvalidRequest("клип не открыт".into()));
        };
        // Клип могли подвинуть внутри исходника: номер отсчёта тот же, а звук другой.
        let moved = open.source_start != clip.segment.source_start;
        if moved || open.next_sample != clip_sample {
            let position = clip
                .segment
                .source_time(MediaTime::from_samples(clip_sample, format.sample_rate));
            open.reader.seek(position.max(MediaTime::ZERO))?;
            open.source_start = clip.segment.source_start;
        }
        Ok(open)
    }
}

/// Множитель нарастания и затухания клипа; синус даёт ровную на слух громкость.
fn fade(clip: &AudioClip, inside: MediaTime) -> f32 {
    let share = |passed: MediaTime, length: MediaTime| {
        if length <= MediaTime::ZERO {
            return 1.0;
        }
        let linear = (passed.as_secs_f64() / length.as_secs_f64()).clamp(0.0, 1.0);
        (linear * std::f64::consts::FRAC_PI_2).sin()
    };
    let left = clip.range.duration().saturating_sub(inside);
    (share(inside, clip.fade_in) * share(left, clip.fade_out)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{test_support::*, timeline::*};
    use std::sync::Arc;

    const RATE: usize = 48_000;

    /// Громкость линейно растёт на 0,1 в секунду: по значению виден момент исходника.
    fn ramp(extension: &str, codec: &str) -> PathBuf {
        media(
            &format!("ramp.{extension}"),
            &format!("-f lavfi -i aevalsrc=t/10|t/10:s=48000:d=8 -c:a {codec}"),
        )
    }

    fn audio_clip(id: u64, path: PathBuf, start: f64, end: f64, source_start: f64) -> AudioClip {
        AudioClip {
            id,
            range: range(start, end),
            segment: segment(path, source_start),
            style: Arc::new(FixedStyle(VisualStyle::default(), 1.0)),
            effects: Vec::new(),
            fade_in: MediaTime::ZERO,
            fade_out: MediaTime::ZERO,
        }
    }

    fn with_clips(clips: Vec<AudioClip>) -> Timeline {
        let mut timeline = timeline(Vec::new());
        timeline.audio_clips = clips;
        timeline
    }

    /// Левый канал с начала `start` секунд, прочитанный блоками, как это делает звуковая карта.
    fn listen(mixer: &mut AudioMixer, timeline: &Timeline, start: f64, length: f64) -> Vec<f32> {
        const BLOCK: usize = 1000;
        let first = (start * RATE as f64) as i64;
        let mut heard = Vec::new();
        let mut block = vec![0.0; BLOCK * 2];
        for index in 0..((length * RATE as f64) as usize / BLOCK) {
            let issues = mixer.mix(
                timeline,
                timeline.audio,
                first + (index * BLOCK) as i64,
                &mut block,
            );
            assert_eq!(issues, vec![]);
            heard.extend(block.iter().step_by(2));
        }
        heard
    }

    fn close(actual: f32, expected: f64, tolerance: f64) {
        assert!(
            (f64::from(actual) - expected).abs() < tolerance,
            "{actual} вместо {expected}"
        );
    }

    #[test]
    fn sound_starts_and_seeks_with_sample_accuracy() {
        let timeline = with_clips(vec![audio_clip(1, ramp("wav", "pcm_f32le"), 1.0, 3.0, 2.0)]);
        let mut mixer = AudioMixer::new();
        // Подряд через начало клипа, затем прыжок вперёд и назад.
        for (start, length) in [(0.5, 1.0), (2.25, 0.5), (1.1, 0.25)] {
            for (index, sample) in listen(&mut mixer, &timeline, start, length)
                .iter()
                .enumerate()
            {
                let at = start + index as f64 / RATE as f64;
                let expected = if at < 1.0 - 1e-9 {
                    0.0
                } else {
                    (at - 1.0 + 2.0) / 10.0
                };
                // Допуск меньше половины отсчёта.
                close(*sample, expected, 1e-6);
            }
        }
    }

    #[test]
    fn compressed_sound_keeps_its_time_after_a_seek() {
        for (extension, codec) in [("m4a", "aac"), ("mkv", "libopus"), ("mp3", "libmp3lame")] {
            // Щелчок на третьей секунде: виден сдвиг времени.
            let path = media(
                &format!("click.{extension}"),
                &format!(
                    "-f lavfi -i aevalsrc=if(between(t\\,3\\,3.02)\\,0.8*sin(2*PI*1000*t)):s=48000:d=5 -ac 2 -b:a 192k -c:a {codec}"
                ),
            );
            let timeline = with_clips(vec![audio_clip(1, path, 0.0, 5.0, 0.0)]);
            for start in [0.0, 2.5] {
                let heard = listen(&mut AudioMixer::new(), &timeline, start, 1.0 + 2.5 - start);
                let onset = heard.iter().position(|sample| sample.abs() > 0.3);
                let onset = onset.expect("щелчок потерян") as f64 / RATE as f64 + start;
                assert!(
                    (onset - 3.0).abs() < 0.004,
                    "{extension} с {start}: щелчок в {onset}"
                );
            }
        }
    }

    #[test]
    fn clips_are_summed_with_volume_speed_and_fades() {
        let path = ramp("wav", "pcm_f32le");
        let mut loud = audio_clip(1, path.clone(), 0.0, 2.0, 1.0);
        loud.style = Arc::new(FixedStyle(VisualStyle::default(), 0.5));
        let mut faded = audio_clip(2, path.clone(), 0.0, 2.0, 4.0);
        faded.fade_in = seconds(1.0);
        let heard = listen(
            &mut AudioMixer::new(),
            &with_clips(vec![loud, faded]),
            0.0,
            1.5,
        );
        close(heard[0], 0.05, 1e-4);
        close(heard[RATE * 5 / 4], 0.5 * 0.225 + 0.525, 1e-3);

        let mut fast = audio_clip(3, path, 0.0, 3.0, 0.0);
        fast.segment.speed = PlaybackSpeed {
            numerator: 2,
            denominator: 1,
        };
        let heard = listen(&mut AudioMixer::new(), &with_clips(vec![fast]), 0.0, 2.0);
        // Через секунду на двойной скорости звучит вторая секунда файла.
        close(heard[RATE], 0.2, 0.01);
    }

    #[test]
    fn backward_sound_is_sample_accurate_and_keeps_the_channels() {
        let path = media(
            "stereo-ramp.wav",
            "-f lavfi -i aevalsrc=t/10|-t/10:s=48000:d=8 -c:a pcm_f32le",
        );
        let mut clip = audio_clip(1, path, 0.0, 6.0, 4.0);
        clip.segment.speed.numerator = -1;
        let timeline = with_clips(vec![clip.clone()]);
        let mut mixer = AudioMixer::new();
        // Подряд через стыки кусков, прыжок и начало файла, за которым тишина.
        for (start, length) in [(0.0, 1.5), (2.3, 0.6), (3.5, 1.0)] {
            for (index, sample) in listen(&mut mixer, &timeline, start, length)
                .iter()
                .enumerate()
            {
                let at = start + (index + 1) as f64 / RATE as f64;
                close(*sample, (4.0 - at).max(0.0) / 10.0, 1e-5);
            }
        }
        let mut block = [0.0; 4];
        mixer.mix(&timeline, timeline.audio, 0, &mut block);
        assert!(block[0] > 0.0 && block[1] < 0.0, "{block:?}");

        clip.segment.speed.numerator = 0;
        let frozen = listen(&mut AudioMixer::new(), &with_clips(vec![clip]), 0.0, 0.5);
        assert!(frozen.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn effects_change_the_spectrum() {
        let path = media(
            "tone.wav",
            "-f lavfi -i sine=frequency=200:sample_rate=48000:duration=4 -ac 2 -c:a pcm_f32le",
        );
        let level = |effects: Vec<AudioEffect>| {
            let mut clip = audio_clip(1, path.clone(), 0.0, 4.0, 0.0);
            clip.effects = effects;
            let heard = listen(&mut AudioMixer::new(), &with_clips(vec![clip]), 1.0, 1.0);
            (heard.iter().map(|sample| sample * sample).sum::<f32>() / heard.len() as f32).sqrt()
        };
        let plain = level(Vec::new());
        assert!(plain > 0.05, "{plain}");
        assert!(
            level(vec![AudioEffect::HighPass {
                frequency_hz: 2000.0
            }]) < plain * 0.1
        );
        assert!(
            level(vec![AudioEffect::LowPass {
                frequency_hz: 2000.0
            }]) > plain * 0.9
        );
        let equalizer = AudioEffect::Equalizer {
            low_db: 0.0,
            mid_db: 0.0,
            high_db: 0.0,
        };
        assert!((level(vec![equalizer]) / plain - 1.0).abs() < 0.02);
        let compressor = AudioEffect::Compressor {
            threshold_db: -40.0,
            ratio: 10.0,
        };
        assert!(level(vec![compressor]) < plain * 0.7);
        let cleaner = AudioEffect::NoiseReduction { strength: 0.5 };
        assert!(level(vec![cleaner]) > plain * 0.5);
    }

    #[test]
    fn broken_clip_is_reported_once_and_others_sound() {
        let lost = PathBuf::from("/nonexistent/lost.wav");
        let timeline = with_clips(vec![
            audio_clip(1, lost.clone(), 0.0, 2.0, 0.0),
            audio_clip(2, ramp("wav", "pcm_f32le"), 0.0, 2.0, 3.0),
        ]);
        let mut mixer = AudioMixer::new();
        let mut block = [0.0; 512];
        let issues = mixer.mix(&timeline, timeline.audio, 0, &mut block);
        assert_eq!(
            issues,
            vec![LayerIssue {
                clip: 1,
                error: EngineError::SourceMissing(lost)
            }]
        );
        assert!(block[0] > 0.29);
        assert_eq!(
            mixer.mix(&timeline, timeline.audio, 256, &mut block),
            vec![]
        );
        mixer.retry_broken();
        assert_eq!(
            mixer.mix(&timeline, timeline.audio, 512, &mut block).len(),
            1
        );
    }
}
