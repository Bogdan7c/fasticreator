//! Звуковая дорожка файла.
use super::{Muxer, drain, encode_error};
use crate::{
    audio::AudioMixer,
    decode::audio::channel_layout_name,
    error::{EngineError, Result},
    time::MediaTime,
    timeline::{AudioFormat, Timeline},
};
use ffmpeg_next::{ChannelLayout, Rational, codec, encoder, format, frame};

/// Плоский f32: в таком виде звук принимает кодер AAC.
const SAMPLE_FORMAT: format::Sample = format::Sample::F32(format::sample::Type::Planar);

pub(super) struct SoundWriter {
    encoder: encoder::Audio,
    stream: usize,
    format: AudioFormat,
    layout: ChannelLayout,
    /// Сколько отсчётов уже отдано кодеру.
    written: i64,
}

impl SoundWriter {
    pub(super) fn open(
        muxer: &mut Muxer,
        format: AudioFormat,
        bit_rate: u32,
        global_header: bool,
    ) -> Result<Self> {
        let codec = encoder::find(codec::Id::AAC)
            .ok_or_else(|| EngineError::Encode("нет кодера AAC".into()))?;
        let layout = if channel_layout_name(format.channels) == "mono" {
            ChannelLayout::MONO
        } else {
            ChannelLayout::STEREO
        };
        let time_base = Rational::new(1, format.sample_rate as i32);
        let mut context = codec::context::Context::new_with_codec(codec)
            .encoder()
            .audio()
            .map_err(encode_error)?;
        context.set_rate(format.sample_rate as i32);
        context.set_channel_layout(layout.clone());
        context.set_format(SAMPLE_FORMAT);
        context.set_bit_rate(bit_rate as usize);
        context.set_time_base(time_base);
        if global_header {
            context.set_flags(codec::flag::Flags::GLOBAL_HEADER);
        }
        let encoder = context.open_as(codec).map_err(encode_error)?;
        let mut stream = muxer.output.add_stream(codec).map_err(encode_error)?;
        stream.set_parameters(&encoder);
        stream.set_time_base(time_base);
        let stream = stream.index();
        Ok(Self {
            encoder,
            stream,
            format,
            layout,
            written: 0,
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
        let channels = usize::from(self.format.channels.max(1));
        let first = file_start.to_samples(self.format.sample_rate);
        let end = until.to_samples(self.format.sample_rate);
        // Кодер принимает блоки только своего размера.
        let block = self.encoder.frame_size().max(1) as usize;
        while self.written < end {
            let mut mixed = vec![0.0; block * channels];
            super::reject_issues(mixer.mix(
                timeline,
                self.format,
                first + self.written,
                &mut mixed,
            ))?;
            let mut samples = frame::Audio::new(SAMPLE_FORMAT, block, self.layout.clone());
            samples.set_rate(self.format.sample_rate);
            samples.set_pts(Some(self.written));
            for channel in 0..channels {
                let plane = samples.plane_mut::<f32>(channel);
                for (target, source) in plane.iter_mut().zip(mixed.chunks_exact(channels)) {
                    *target = source[channel];
                }
            }
            self.encoder.send_frame(&samples).map_err(encode_error)?;
            self.written += block as i64;
            self.drain(muxer)?;
        }
        Ok(())
    }

    pub(super) fn finish(&mut self, muxer: &mut Muxer) -> Result<()> {
        self.encoder.send_eof().map_err(encode_error)?;
        self.drain(muxer)
    }

    fn drain(&mut self, muxer: &mut Muxer) -> Result<()> {
        let time_base = Rational::new(1, self.format.sample_rate as i32);
        drain(muxer, &mut self.encoder, self.stream, time_base)
    }
}
