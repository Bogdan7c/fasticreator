//! Файл кадр за кадром для анализа: картинка такая же, как на экране, и остаётся в видеопамяти.
use super::{FrameRenderer, RenderPace, readers::Reading};
use crate::{
    error::Result,
    time::{FrameRate, MediaRange, MediaTime},
    timeline::{
        AudioFormat, BlendMode, Effects, MasterOutput, Material, MediaSegment, PixelSize,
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
}

impl StudyReader {
    /// Открывает файл на кадре, который виден в момент `start`. Длинная сторона картинок не
    /// больше `longest_side`. `None` — картинки в файле нет.
    pub(crate) fn open(
        gpu: Gpu,
        file: PathBuf,
        profile: Option<Profile>,
        direction: StudyDirection,
        start: MediaTime,
        longest_side: u32,
    ) -> Result<Option<Self>> {
        let mut renderer = FrameRenderer::new(gpu, RenderPace::Offline);
        let reading = Reading {
            backward: direction == StudyDirection::Earlier,
            blended: false,
        };
        let Some((first, _)) = renderer.source_picture(&[CLIP], &file, start, reading)? else {
            return Ok(None);
        };
        let (width, height) = first.display_size();
        let fit = (f64::from(longest_side) / width.max(height)).min(1.0);
        let side = |length: f64| ((length * fit).round() as u32).max(1);
        let size = PixelSize {
            width: side(width),
            height: side(height),
        };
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
            ..MediaSegment::new(Material::File(file), start)
        };
        Ok(Some(Self {
            renderer,
            direction,
            start,
            timeline: only_clip(segment, size),
            size,
        }))
    }

    pub(crate) fn size(&self) -> PixelSize {
        self.size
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
        canvas: size,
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
                steady: None,
            }],
            transitions: Vec::new(),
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
    }
}

#[derive(Debug)]
struct AsRecorded;

impl StyleSource for AsRecorded {
    fn visual_at(&self, _at: MediaTime) -> VisualStyle {
        VisualStyle::default()
    }

    fn gain_at(&self, _at: MediaTime) -> f32 {
        1.0
    }
}
