//! Звуковая дорожка файла.
use super::{Muxer, drain, encode_error};
use crate::{
    audio::AudioMixer,
    decode::audio::channel_layout,
    error::{EngineError, Result},
    time::MediaTime,
    timeline::{AudioFormat, Timeline},
};
use ffmpeg_next::{ChannelLayout, Rational, codec, encoder, format, frame};

/// Плоский f32: в таком виде звук принимает кодер AAC.
const SAMPLE_FORMAT: format::Sample = format::Sample::F32(format::sample::Type::Planar);

/// Кусок звука для кодера: отсчёты всех каналов вперемежку.
struct Block {
    /// Отсчёт от начала файла, с которого кусок звучит.
    first: i64,
    samples: Vec<f32>,
}

/// Звук файла до кодера: от начала диапазона и ровно до его конца.
///
/// Сводится он всегда целыми блоками кодера, поэтому звук не зависит от частоты кадров. А последний
/// сведённый блок ждёт здесь: файл вправе кончиться посреди него, и лишнее надо успеть отрезать.
struct FileSound {
    format: AudioFormat,
    /// Начало диапазона в монтаже.
    start: MediaTime,
    /// Отсчётов в целом блоке.
    block: usize,
    /// Сколько отсчётов файла уже сведено и докуда файл дошёл.
    mixed: i64,
    end: i64,
    last: Option<Block>,
}

impl FileSound {
    const fn new(format: AudioFormat, start: MediaTime, block: usize) -> Self {
        Self {
            format,
            start,
            block,
            mixed: 0,
            end: 0,
            last: None,
        }
    }

    /// Файл продолжается до момента `until` от своего начала.
    fn extend_to(&mut self, until: MediaTime) {
        // Отсчёты считает монтаж: длина, переведённая сама по себе, теряла бы последний из них,
        // когда начало диапазона не на границе отсчёта.
        let end = self.start.saturating_add(until);
        self.end = end.to_samples(self.format.sample_rate) - self.first_place();
    }

    /// Отсчёт монтажа, с которого начинается файл.
    fn first_place(&self) -> i64 {
        self.start.to_samples(self.format.sample_rate)
    }

    /// Следующий целый блок, за которым файл точно продолжается.
    fn next_whole(&mut self, mixer: &mut AudioMixer, timeline: &Timeline) -> Result<Option<Block>> {
        while self.mixed < self.end {
            let first = self.mixed;
            let mut samples = vec![0.0; self.block * self.channels()];
            let place = self.first_place() + first;
            super::reject_issues(mixer.mix(timeline, self.format, place, &mut samples))?;
            self.mixed += self.block as i64;
            if let Some(whole) = self.last.replace(Block { first, samples }) {
                return Ok(Some(whole));
            }
        }
        Ok(None)
    }

    /// Последний блок файла: в нём остаётся только то, что звучит до конца диапазона.
    fn finish(mut self) -> Option<Block> {
        let mut block = self.last.take()?;
        let frames = usize::try_from(self.end - block.first).unwrap_or(0);
        block.samples.truncate(frames * self.channels());
        (!block.samples.is_empty()).then_some(block)
    }

    fn channels(&self) -> usize {
        usize::from(self.format.channels.max(1))
    }
}

pub(super) struct SoundWriter {
    encoder: encoder::Audio,
    stream: usize,
    format: AudioFormat,
    layout: ChannelLayout,
    /// Появляется с первым куском: только он называет место файла в монтаже.
    sound: Option<FileSound>,
}

impl SoundWriter {
    pub(super) fn open(muxer: &mut Muxer, format: AudioFormat, bit_rate: u32) -> Result<Self> {
        let codec = encoder::find(codec::Id::AAC)
            .ok_or_else(|| EngineError::Encode("нет кодера AAC".into()))?;
        let layout = channel_layout(format.channels);
        let time_base = Rational::new(1, format.sample_rate as i32);
        let mut context = codec::context::Context::new_with_codec(codec)
            .encoder()
            .audio()
            .map_err(encode_error)?;
        context.set_rate(format.sample_rate as i32);
        context.set_channel_layout(layout);
        context.set_format(SAMPLE_FORMAT);
        context.set_bit_rate(bit_rate as usize);
        context.set_time_base(time_base);
        if muxer.needs_global_header() {
            context.set_flags(codec::flag::Flags::GLOBAL_HEADER);
        }
        let encoder = context.open_as(codec).map_err(encode_error)?;
        let mut stream = muxer.add_stream(codec).map_err(encode_error)?;
        stream.set_parameters(&encoder);
        stream.set_time_base(time_base);
        let stream = stream.index();
        Ok(Self {
            encoder,
            stream,
            format,
            layout,
            sound: None,
        })
    }

    /// Дописывает звук до момента `until` от начала файла.
    pub(super) fn write_until(
        &mut self,
        muxer: &mut Muxer,
        mixer: &mut AudioMixer,
        timeline: &Timeline,
        file_start: MediaTime,
        until: MediaTime,
    ) -> Result<()> {
        // Все блоки, кроме последнего, кодер принимает только одного размера.
        let block = self.encoder.frame_size().max(1) as usize;
        let mut sound = self
            .sound
            .take()
            .unwrap_or_else(|| FileSound::new(self.format, file_start, block));
        sound.extend_to(until);
        while let Some(whole) = sound.next_whole(mixer, timeline)? {
            self.send(&whole)?;
            self.drain(muxer)?;
        }
        self.sound = Some(sound);
        Ok(())
    }

    pub(super) fn finish(&mut self, muxer: &mut Muxer) -> Result<()> {
        if let Some(last) = self.sound.take().and_then(FileSound::finish) {
            self.send(&last)?;
        }
        self.encoder.send_eof().map_err(encode_error)?;
        self.drain(muxer)
    }

    fn send(&mut self, block: &Block) -> Result<()> {
        let channels = usize::from(self.format.channels.max(1));
        let frames = block.samples.len() / channels;
        let mut samples = frame::Audio::new(SAMPLE_FORMAT, frames, self.layout);
        samples.set_rate(self.format.sample_rate);
        samples.set_pts(Some(block.first));
        for channel in 0..channels {
            let plane = samples.plane_mut::<f32>(channel);
            for (target, source) in plane.iter_mut().zip(block.samples.chunks_exact(channels)) {
                *target = source[channel];
            }
        }
        self.encoder.send_frame(&samples).map_err(encode_error)
    }

    fn drain(&mut self, muxer: &mut Muxer) -> Result<()> {
        let time_base = Rational::new(1, self.format.sample_rate as i32);
        drain(&mut self.encoder, |packet| {
            muxer.write_sound(packet, self.stream, time_base)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        audio::golden::{SoundCase, noise},
        export::Container,
        test_support::{audio_clip, media, range, timeline},
        time::MediaRange,
    };
    use ffmpeg_next::media::Type;
    use std::{path::Path, process::Command};

    /// Столько отсчётов принимает за раз кодер AAC.
    const AAC_BLOCK: usize = 1024;

    /// Моменты, до которых доходит файл с каждым кадром картинки: так его пишет экспорт.
    fn frame_ends(timeline: &Timeline, range: MediaRange) -> impl Iterator<Item = MediaTime> {
        let (rate, length) = (timeline.frame_rate, range.duration());
        let ends = (1..).map(move |index| rate.frame_start(index).min(length));
        let mut is_over = false;
        ends.take_while(move |end| !std::mem::replace(&mut is_over, *end == length))
    }

    impl Timeline {
        /// Звук, который уходит в файл, до кодера.
        pub(crate) fn as_exported(&self, range: MediaRange) -> Vec<f32> {
            let mut mixer = AudioMixer::new();
            let mut sound = FileSound::new(self.audio, range.start, AAC_BLOCK);
            let mut written = Vec::new();
            for end in frame_ends(self, range) {
                sound.extend_to(end);
                while let Some(whole) = sound.next_whole(&mut mixer, self).unwrap() {
                    written.extend(whole.samples);
                }
            }
            written.extend(sound.finish().unwrap().samples);
            written
        }
    }

    impl SoundCase {
        pub(crate) fn as_exported(&self) -> Vec<f32> {
            self.timeline.as_exported(self.range)
        }
    }

    /// Настоящий файл со звуком монтажа. Картинка в нём чужая и готовая: видеокодер не нужен.
    fn write_file(path: &Path, container: Container, timeline: &Timeline, range: MediaRange) {
        let picture = media(
            "sound-only.hevc",
            "-f lavfi -i testsrc2=s=320x240:r=30:d=2 -pix_fmt yuv420p -c:v libx265 \
             -x265-params log-level=none:bframes=0",
        );
        let mut picture = format::input(&picture).unwrap();
        let mut muxer = Muxer::create(path, container, path).unwrap();
        let codec = encoder::find(codec::Id::HEVC).unwrap();
        let mut track = muxer.add_stream(codec).unwrap();
        track.set_parameters(picture.streams().best(Type::Video).unwrap().parameters());
        // SAFETY: дорожка жива, поле — простое число.
        unsafe { (*(*track.as_mut_ptr()).codecpar).codec_tag = 0 }
        let mut sound = SoundWriter::open(&mut muxer, timeline.audio, 192_000).unwrap();
        let mut mixer = AudioMixer::new();
        let packets = picture.packets().map(|(_, packet)| packet);
        for ((index, mut packet), end) in packets.enumerate().zip(frame_ends(timeline, range)) {
            packet.set_pts(Some(index as i64));
            packet.set_dts(Some(index as i64));
            packet.set_duration(1);
            let base = Rational::new(1, 30);
            muxer.write_picture(packet, 0, base).unwrap();
            let start = range.start;
            sound
                .write_until(&mut muxer, &mut mixer, timeline, start, end)
                .unwrap();
        }
        sound.finish(&mut muxer).unwrap();
        muxer.finish().unwrap();
    }

    /// Весь звук файла так, как его слышит любой проигрыватель.
    fn heard_in(path: &Path) -> Vec<f32> {
        let decoded = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(path)
            .args(["-map", "0:a", "-f", "f32le", "-"])
            .output()
            .unwrap();
        assert!(decoded.status.success(), "{decoded:?}");
        let samples = decoded.stdout.as_chunks().0.iter();
        samples.map(|sample| f32::from_le_bytes(*sample)).collect()
    }

    /// Звук монтажа идёт и дальше диапазона, а файл кончается ровно на нём: ни отсчёта из того,
    /// что человек оставил за Out.
    #[test]
    fn the_file_ends_exactly_where_the_range_does() {
        crate::ff::ensure_initialized().unwrap();
        let mut montage = timeline(Vec::new());
        montage.audio_clips = vec![audio_clip(1, noise(48_000, 1), 0.0, 3.0, 0.0)];
        let folder = std::env::temp_dir();
        for (container, end) in [
            (Container::Mp4, 1.01),
            (Container::Mov, 0.7),
            (Container::Mkv, 1.01),
            // Меньше одного блока и ровно три блока.
            (Container::Mp4, 0.51),
            (Container::Mp4, 0.564),
        ] {
            let range = range(0.5, end);
            let name = format!(
                "fasticreator-tail-{}-{container:?}-{end}",
                std::process::id()
            );
            let path = folder.join(name);
            write_file(&path, container, &montage, range);
            let heard = heard_in(&path);
            std::fs::remove_file(&path).unwrap();
            let frames = range.duration().to_samples(48_000);
            assert_eq!(heard.len() as i64, frames * 2, "{container:?} до {end}");
            // Сжатие меняет отсчёты, но звук тот же и на своём месте до самого конца.
            let mut original = vec![0.0; heard.len()];
            AudioMixer::new().mix(&montage, montage.audio, 24_000, &mut original);
            let likeness = |from: usize| {
                let pairs = heard[from..].iter().zip(&original[from..]);
                let product = |one: f32, other: f32| f64::from(one) * f64::from(other);
                let (mut both, mut left, mut right) = (0.0, 0.0, 0.0);
                for (one, other) in pairs {
                    both += product(*one, *other);
                    left += product(*one, *one);
                    right += product(*other, *other);
                }
                both / (left * right).sqrt()
            };
            assert!(likeness(0) > 0.8, "{container:?}: {}", likeness(0));
            let last = heard.len().saturating_sub(512);
            assert!(likeness(last) > 0.6, "{container:?}: {}", likeness(last));
        }
    }

    #[test]
    fn a_range_shorter_than_a_sample_is_not_an_endless_file() {
        let mut montage = timeline(Vec::new());
        montage.audio_clips = vec![audio_clip(1, noise(48_000, 1), 0.0, 3.0, 0.0)];
        let mut sound = FileSound::new(montage.audio, MediaTime::ZERO, AAC_BLOCK);
        sound.extend_to(MediaTime::from_ticks(1));
        let mut mixer = AudioMixer::new();
        assert!(sound.next_whole(&mut mixer, &montage).unwrap().is_none());
        assert!(sound.finish().is_none());
    }

    /// Граф узлов доходит до настоящего файла: тон, которого нет ни в одном исходнике, слышен в нём там же и так
    /// же, как в сведении.
    #[test]
    fn a_sound_graph_reaches_the_file() {
        use crate::{
            audio::{GraphSettings, SoundWorkshop, TrackGraph},
            test_support::own_gpu,
            timeline::{AudioEffect, AudioTrack, Balance, GainCurve},
        };
        crate::ff::ensure_initialized().unwrap();
        let gpu = own_gpu();
        let id = |name| sound::Id::new(name).unwrap();
        let key = sound::NodeKey(1);
        let tone = sound::Graph {
            nodes: vec![(key, sound::built_in_node(id("sine")).unwrap().clone())],
            links: Vec::new(),
            exit: key,
        };
        let workshop = SoundWorkshop::on_card(gpu.clone(), GraphSettings::default());
        let prepared = workshop.prepare(&tone).unwrap();
        let show = TrackGraph::new(prepared.clone(), sound::Score::default()).unwrap();
        let mut montage = timeline(Vec::new());
        montage.audio_tracks = vec![AudioTrack {
            id: 70,
            height: 3,
            gain: 1.0,
            balance: Balance::CENTER,
            effects: vec![AudioEffect::Graph(show)].into(),
            automation: GainCurve::default(),
        }];
        let range = range(0.5, 1.6);
        let path = std::env::temp_dir().join(format!("fasticreator-graph-{}", std::process::id()));
        write_file(&path, Container::Mp4, &montage, range);
        let heard = heard_in(&path);
        std::fs::remove_file(&path).unwrap();
        let original = montage.as_exported(range);
        assert_eq!(heard.len(), original.len());
        assert!(prepared.report().card_blocks > 0);
        // Сжатие чистый тон почти не трогает: разница — сотая доля его громкости.
        let apart = heard.iter().zip(&original).skip(4096);
        let apart = apart.map(|(one, other)| (one - other).abs());
        assert!(apart.fold(0.0, f32::max) < 0.01);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}
