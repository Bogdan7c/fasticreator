//! Файл WAV с одним каналом. Заголовок обновляется по ходу записи, поэтому даже после
//! внезапного выключения файл открывается почти целиком.
use crate::error::{EngineError, Result};
use std::{
    fs::{File, OpenOptions},
    io::{Seek, SeekFrom, Write},
    path::PathBuf,
};

const SAMPLE_BYTES: u32 = size_of::<f32>() as u32;
/// Код «числа с плавающей точкой»: слишком громкий голос не обрезается.
const FLOAT_FORMAT: u16 = 3;
const HEADER_BYTES: u32 = 56;
/// Размеры в заголовке 32-битные; у одного канала 48 кГц это больше шести часов.
const LARGEST_SAMPLES: u64 = ((u32::MAX - HEADER_BYTES) / SAMPLE_BYTES) as u64;

pub(super) struct WavFile {
    file: File,
    path: PathBuf,
    sample_rate: u32,
    samples: u64,
    /// Сколько отсчётов обещает заголовок на диске.
    promised: u64,
}

impl WavFile {
    /// Создаёт файл. Существующий не трогает: в нём может быть прошлый дубль.
    pub(super) fn create(path: PathBuf, sample_rate: u32) -> Result<Self> {
        let opened = OpenOptions::new().write(true).create_new(true).open(&path);
        let file = opened.map_err(|error| EngineError::Output {
            path: path.clone(),
            reason: error.to_string(),
        })?;
        let mut wav = Self {
            file,
            path,
            sample_rate,
            samples: 0,
            promised: 0,
        };
        if let Err(error) = wav.write_header() {
            wav.discard();
            return Err(error);
        }
        Ok(wav)
    }

    pub(super) fn samples(&self) -> u64 {
        self.samples
    }

    pub(super) fn write(&mut self, samples: &[f32]) -> Result<()> {
        if samples.is_empty() {
            return Ok(());
        }
        if self.samples + samples.len() as u64 > LARGEST_SAMPLES {
            return Err(self.failure("запись длиннее, чем вмещает файл"));
        }
        let bytes: Vec<u8> = samples.iter().flat_map(|one| one.to_le_bytes()).collect();
        self.file
            .write_all(&bytes)
            .map_err(|error| self.failure(error))?;
        self.samples += samples.len() as u64;
        // Раз в секунду: чаще незачем, реже — больше потеряется при сбое.
        if self.samples - self.promised >= u64::from(self.sample_rate) {
            self.write_header()?;
        }
        Ok(())
    }

    /// Дописывает заголовок. Путь отдаётся и при сбое: записанное раньше осталось на диске.
    pub(super) fn close(mut self) -> (PathBuf, Result<()>) {
        let closed = self.write_header();
        (self.path, closed)
    }

    pub(super) fn discard(self) {
        if let Err(error) = std::fs::remove_file(&self.path) {
            eprintln!("Не удалось убрать {}: {error}", self.path.display());
        }
    }

    fn write_header(&mut self) -> Result<()> {
        let header = header(self.sample_rate, self.samples as u32);
        let written = self
            .file
            .seek(SeekFrom::Start(0))
            .and_then(|_| self.file.write_all(&header))
            .and_then(|()| self.file.seek(SeekFrom::End(0)));
        written.map_err(|error| self.failure(error))?;
        self.promised = self.samples;
        Ok(())
    }

    fn failure(&self, reason: impl std::fmt::Display) -> EngineError {
        EngineError::Output {
            path: self.path.clone(),
            reason: reason.to_string(),
        }
    }
}

fn header(sample_rate: u32, samples: u32) -> Vec<u8> {
    let sound_bytes = samples * SAMPLE_BYTES;
    let mut header = Vec::with_capacity(HEADER_BYTES as usize);
    header.extend(b"RIFF");
    // Размер всего после этого поля.
    header.extend((HEADER_BYTES - 8 + sound_bytes).to_le_bytes());
    header.extend(b"WAVEfmt ");
    header.extend(16u32.to_le_bytes()); // размер описания звука
    header.extend(FLOAT_FORMAT.to_le_bytes());
    header.extend(1u16.to_le_bytes()); // каналов
    header.extend(sample_rate.to_le_bytes());
    header.extend((sample_rate * SAMPLE_BYTES).to_le_bytes()); // байт в секунде
    header.extend((SAMPLE_BYTES as u16).to_le_bytes()); // байт в отсчёте всех каналов
    header.extend((SAMPLE_BYTES as u16 * 8).to_le_bytes()); // бит в отсчёте
    // Для звука с плавающей точкой число отсчётов пишется отдельно.
    header.extend(b"fact");
    header.extend(4u32.to_le_bytes());
    header.extend(samples.to_le_bytes());
    header.extend(b"data");
    header.extend(sound_bytes.to_le_bytes());
    header
}
