//! Дубль на диске и его волна.
use super::{PEAKS_PER_SECOND, Take, wav::WavFile};
use crate::{
    error::{EngineError, Result},
    time::MediaTime,
};
use std::{path::PathBuf, time::Instant};

pub(super) struct Tape {
    file: WavFile,
    sample_rate: u32,
    /// Самое громкое в недописанном столбике и сколько отсчётов в нём уже есть.
    peak: f32,
    filled: u32,
    peaks: Vec<f32>,
}

impl Tape {
    pub(super) fn create(path: PathBuf, sample_rate: u32) -> Result<Self> {
        Ok(Self {
            file: WavFile::create(path, sample_rate)?,
            sample_rate,
            peak: 0.0,
            filled: 0,
            peaks: Vec::new(),
        })
    }

    pub(super) fn write(&mut self, samples: &[f32]) -> Result<()> {
        let bar = (self.sample_rate / PEAKS_PER_SECOND).max(1);
        for sample in samples {
            self.peak = self.peak.max(sample.abs());
            self.filled += 1;
            if self.filled == bar {
                self.peaks.push(self.peak.min(1.0));
                (self.peak, self.filled) = (0.0, 0);
            }
        }
        self.file.write(samples)
    }

    /// Столбики волны, готовые с прошлого вопроса.
    pub(super) fn take_peaks(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.peaks)
    }

    pub(super) fn finish(
        self,
        captured_at: Instant,
        interrupted: Option<EngineError>,
    ) -> Result<Take> {
        let length = MediaTime::from_samples(self.file.samples() as i64, self.sample_rate);
        let (path, closed) = self.file.close();
        // Последний заголовок мог не записаться, но прежний верен для всего, кроме хвоста.
        let interrupted = interrupted.or(closed.err());
        Ok(Take {
            path,
            length,
            captured_at,
            interrupted,
        })
    }

    /// Записывать было нечего: пустой файл не нужен.
    pub(super) fn discard(self) {
        self.file.discard();
    }
}
