//! Кусок звука с текстом от начала до конца: разложить, послушать, найти слова.
use super::{
    HOP, ROWS, Word,
    letters::{Sounds, Spelled},
    model::{COLUMNS, TimingModel},
    path::{self, Scores},
    run::Listener,
};
use crate::error::Result;
use gpu::{Download, Gpu, Submission};
use std::{sync::Arc, time::Duration};

/// Дольше исправная видеокарта один шаг не считает.
const PATIENCE: Duration = Duration::from_secs(20);
/// Добавка, без которой полная тишина делилась бы на ноль.
const QUIET: f64 = 1e-7;

/// Ищет слова в одном куске за раз.
pub(crate) struct Timekeeper {
    listener: Listener,
    work: Option<Work>,
}

struct Work {
    sound: Vec<f32>,
    /// Слова каждой фразы.
    phrases: Vec<Vec<Spelled>>,
    /// Какие буквы оценить: пусто, граница и все буквы текста.
    wanted: Vec<u32>,
    portion: usize,
    scores: Option<(Download, Submission)>,
}

impl Timekeeper {
    pub(crate) fn new(gpu: &Gpu, model: Arc<TimingModel>) -> Result<Self> {
        Ok(Self {
            listener: Listener::new(gpu, model)?,
            work: None,
        })
    }

    pub(crate) const fn is_busy(&self) -> bool {
        self.work.is_some()
    }

    /// Берётся за кусок не длиннее 30 секунд. Прежний, если был, забывается.
    pub(crate) fn start<'t>(&mut self, sound: &[f32], texts: impl IntoIterator<Item = &'t str>) {
        let letters = &self.listener.model().letters;
        let phrases: Vec<_> = texts.into_iter().map(|text| letters.spell(text)).collect();
        let mut wanted = vec![letters.blank, letters.space];
        for word in phrases.iter().flatten() {
            let Sounds::Letters(letters) = &word.sounds else {
                continue;
            };
            for letter in letters {
                // Последний столбец занят самой вероятной буквой. Не поместиться может разве что
                // иероглиф: он встанет по соседям.
                if !wanted.contains(letter) && wanted.len() + 1 < COLUMNS as usize {
                    wanted.push(*letter);
                }
            }
        }
        self.work = Some(Work {
            sound: level(sound),
            phrases,
            wanted,
            portion: 0,
            scores: None,
        });
    }

    /// Отправляет следующую порцию работы. `None`: отправлять нечего.
    pub(crate) fn step(&mut self, gpu: &Gpu) -> Result<Option<Submission>> {
        let Some(work) = self.work.as_mut().filter(|work| work.scores.is_none()) else {
            return Ok(None);
        };
        let mut computation = gpu.computation()?;
        let scores =
            self.listener
                .listen(&mut computation, work.portion, &work.sound, &work.wanted)?;
        let submission = computation.submit()?;
        work.portion += 1;
        work.scores = scores.map(|scores| (scores, submission));
        Ok(Some(submission))
    }

    /// Забирает готовый ответ: слова каждой фразы. Если текст не от этого звука, слов нет.
    pub(crate) fn finish(&mut self, gpu: &Gpu) -> Result<Option<Vec<Vec<Word>>>> {
        let Some(work) = self.work.take_if(|work| work.scores.is_some()) else {
            return Ok(None);
        };
        let Some((download, submission)) = work.scores else {
            return Ok(None);
        };
        let bytes = download.read(gpu, submission, PATIENCE)?;
        let numbers = bytes.as_chunks::<4>().0.iter();
        let mut numbers: Vec<f32> = numbers.map(|bytes| f32::from_le_bytes(*bytes)).collect();
        // Тишина, которой дополнен короткий кусок, словам не принадлежит.
        let rows = (work.sound.len().div_ceil(HOP as usize)).min(ROWS as usize);
        numbers.truncate(rows * COLUMNS as usize);
        let sounds: Vec<Sounds> = work
            .phrases
            .iter()
            .flatten()
            .map(|word| word.sounds.clone())
            .collect();
        let scores = Scores {
            numbers: &numbers,
            width: COLUMNS as usize,
        };
        let Some(places) = path::place(&sounds, &work.wanted, scores) else {
            return Ok(Some(vec![Vec::new(); work.phrases.len()]));
        };
        let mut places = places.into_iter();
        let phrases = work.phrases.into_iter().map(|words| {
            let words = words.into_iter().zip(places.by_ref());
            words
                .map(|(word, seconds)| Word {
                    seconds,
                    text: word.text,
                })
                .collect()
        });
        Ok(Some(phrases.collect()))
    }
}

/// Приводит громкость к той, на которой сеть училась: нулевое среднее, единичный разброс.
fn level(sound: &[f32]) -> Vec<f32> {
    let count = sound.len().max(1) as f64;
    let mean = sound.iter().map(|sample| f64::from(*sample)).sum::<f64>() / count;
    let spread = sound
        .iter()
        .map(|sample| (f64::from(*sample) - mean).powi(2))
        .sum::<f64>()
        / count;
    let scale = (spread + QUIET).sqrt().recip();
    sound
        .iter()
        .map(|sample| ((f64::from(*sample) - mean) * scale) as f32)
        .collect()
}
