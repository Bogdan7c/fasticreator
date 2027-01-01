//! Файл кадр за кадром для анализа: картинка такая же, как на экране, и остаётся в видеопамяти.
use super::{FrameRenderer, RenderPace, readers::Reading, rim::Ladder};
use crate::{
    decode::stream::Footage,
    error::Result,
    time::{FrameRate, MediaRange, MediaTime},
    timeline::{
        AfterEnd, AudioFormat, BlendMode, Effects, MasterOutput, Material, MediaSegment, PixelSize,
        PlaybackSpeed, StyleSource, Timeline, VisualClip, VisualContent, VisualStyle, VisualTrack,
    },
};
use color::Profile;
use gpu::{Gpu, Texture};
use std::{path::PathBuf, sync::Arc};

/// Единственный клип монтажа, которым читается файл.
const CLIP: u64 = 0;

/// В какую сторону идёт чтение.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StudyDirection {
    Later,
    Earlier,
}

/// Кадр файла и время, когда он виден.
pub(crate) struct StudiedFrame {
    pub(crate) picture: Texture,
    pub(crate) from: MediaTime,
    /// `None` — до конца файла.
    pub(crate) until: Option<MediaTime>,
}

/// Читает один файл подряд. Держит декодер открытым, поэтому живёт не дольше работы.
pub(crate) struct StudyReader {
    renderer: FrameRenderer,
    direction: StudyDirection,
    /// Момент файла, с которого начинается монтаж.
    start: MediaTime,
    timeline: Timeline,
    size: PixelSize,
    file: PathBuf,
    profile: Option<Profile>,
    /// Размер самой картинки файла.
    native: (f64, f64),
}

/// В каком размере показывать кадры.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StudyFit {
    /// Длинная сторона не больше этой.
    Longest(u32),
    /// Короткая сторона не больше этой: так размер называют люди, «1080p».
    Shortest(u32),
}

/// Уменьшенная картинка. Крупнее, чем есть, она не станет.
fn fitted((width, height): (f64, f64), fit: StudyFit) -> PixelSize {
    let fit = match fit {
        StudyFit::Longest(side) => f64::from(side) / width.max(height),
        StudyFit::Shortest(side) => f64::from(side) / width.min(height),
    };
    let fit = fit.min(1.0);
    let side = |length: f64| ((length * fit).round() as u32).max(1);
    PixelSize {
        width: side(width),
        height: side(height),
    }
}

impl StudyReader {
    /// Открывает файл на кадре, который виден в момент `start`. `None` — картинки в файле нет.
    pub(crate) fn open(
        gpu: Gpu,
        file: PathBuf,
        profile: Option<Profile>,
        direction: StudyDirection,
        start: MediaTime,
        fit: StudyFit,
    ) -> Result<Option<Self>> {
        let mut renderer = FrameRenderer::new(gpu, RenderPace::Offline);
        let reading = Reading {
            backward: direction == StudyDirection::Earlier,
            blended: false,
            footage: Footage::Imported,
        };
        let Some((first, _)) = renderer.source_picture(&[CLIP], &file, start, reading)? else {
            return Ok(None);
        };
        let native = first.display_size();
        let size = fitted(native, fit);
        let segment = MediaSegment {
            pace: PlaybackSpeed {
                numerator: match direction {
                    StudyDirection::Later => 1,
                    StudyDirection::Earlier => -1,
                },
                denominator: 1,
            }
            .into(),
            profile,
            ..MediaSegment::new(Material::File(file.clone()), start)
        };
        Ok(Some(Self {
            renderer,
            direction,
            start,
            timeline: only_clip(segment, size),
            size,
            file,
            profile,
            native,
        }))
    }

    pub(crate) fn size(&self) -> PixelSize {
        self.size
    }

    /// Размер картинки файла, если длинная сторона не больше `longest_side`.
    pub(crate) fn native_size(&self, longest_side: u32) -> PixelSize {
        fitted(self.native, StudyFit::Longest(longest_side))
    }

    /// Показывает подряд все кадры отрезка. Файл, который кончился раньше, проходит до конца.
    pub(crate) fn walk(
        &mut self,
        span: MediaRange,
        mut visit: impl FnMut(&StudiedFrame) -> Result<()>,
    ) -> Result<()> {
        let mut next = Some(span.start);
        let mut seen = None;
        while let Some(at) = next.filter(|at| seen.is_none() || *at < span.end) {
            let Some(frame) = self.frame(at)? else {
                return Ok(());
            };
            // Файл кончился: читатель удерживает последний кадр.
            if seen == Some(frame.from) {
                return Ok(());
            }
            visit(&frame)?;
            seen = Some(frame.from);
            next = frame.until;
        }
        Ok(())
    }

    /// Кадр момента `at` размера `size`, света которого не сжаты: так его хранят, а не показывают.
    pub(crate) fn coded(
        &mut self,
        at: MediaTime,
        size: PixelSize,
    ) -> Result<Option<(Texture, Ladder)>> {
        let reading = Reading {
            backward: self.direction == StudyDirection::Earlier,
            blended: false,
            footage: Footage::Imported,
        };
        self.renderer
            .coded_picture(&[CLIP], &self.file, self.profile, at, reading, size)
    }

    /// Кадр, который виден в момент файла `at`. `None` — кадров нет.
    pub(crate) fn frame(&mut self, at: MediaTime) -> Result<Option<StudiedFrame>> {
        let passed = match self.direction {
            StudyDirection::Later => at.saturating_sub(self.start),
            StudyDirection::Earlier => self.start.saturating_sub(at),
        };
        let frame = self.renderer.render(&self.timeline, passed, self.size)?;
        if let Some(issue) = frame.issues.into_iter().next() {
            return Err(issue.error);
        }
        // Тот же вопрос ещё раз ничего не декодирует: кадр только что показан.
        let clip = [CLIP];
        let open = self.renderer.readers.get(clip.as_slice());
        let shown = open.and_then(|open| open.remembered(at).or(open.newest()));
        Ok(shown.map(|kept| StudiedFrame {
            picture: frame.texture,
            from: kept.from,
            until: kept.until,
        }))
    }
}

/// Монтаж из одного клипа без оформления, который не кончается раньше файла.
fn only_clip(segment: MediaSegment, size: PixelSize) -> Timeline {
    let endless = MediaTime::from_ticks(i64::MAX / 4);
    Timeline {
        after_end: AfterEnd::Empty,
        felt_tracks: Vec::new(),
        canvas: size,
        material_frame: size,
        duration: endless,
        visual_tracks: vec![VisualTrack {
            clips: vec![VisualClip {
                id: CLIP,
                range: MediaRange::new(MediaTime::ZERO, endless),
                content: VisualContent::Media(segment),
                style: Arc::new(AsRecorded),
                effects: Effects::default(),
                masks: Effects::default(),
                blend: BlendMode::Normal,
                veil: None,
                matte: None,
                pins: None,
                fall: None,
                copies: None,
                steady: Default::default(),
                shutter: None,
                reckoning: None,
            }],
            ..VisualTrack::default()
        }],
        // Звука у такого монтажа нет, а кадры выбирает тот, кто читает.
        frame_rate: FrameRate {
            numerator: 30,
            denominator: 1,
        },
        audio: AudioFormat {
            sample_rate: 48_000,
            channels: 2,
        },
        audio_tracks: Vec::new(),
        master: MasterOutput::default(),
        audio_clips: Vec::new(),
        audio_layers: Vec::new(),
        contents: Default::default(),
        echoes: Vec::new(),
    }
}

#[derive(Debug)]
struct AsRecorded;

impl StyleSource for AsRecorded {
    fn visual_at(&self, _at: crate::timeline::Moment<'_>) -> VisualStyle {
        VisualStyle::default()
    }

    fn gain_at(&self, _at: MediaTime) -> f32 {
        1.0
    }
}
