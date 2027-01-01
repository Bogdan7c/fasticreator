//! Исходный звук файла, смешанный с готовыми чистыми кусками.
use super::{
    PIECE, Piece, RATE, SEAM,
    shelf::{OpenPiece, VoiceFolder},
};
use crate::{
    decode::{
        audio::{AudioReader, AudioShape},
        plain_sound::{FileSound, PlainSound},
    },
    error::{EngineError, Result},
    timeline::{AudioFormat, PlaybackSpeed, VoiceCleaning, VoiceFile},
};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

/// За сколько отсчётов сила очистки доходит до новой: перемена на ходу не щёлкает.
const GLIDE: f32 = RATE as f32 / 100.0;

/// Сила очистки, общая у микшера и у читателя: ползунок двигают, пока звук идёт.
#[derive(Clone, Default)]
struct Strength(Arc<AtomicU32>);

impl Strength {
    fn set(&self, strength: f32) {
        // Не число превратило бы в тишину весь клип.
        let strength = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.0.store(strength.to_bits(), Ordering::Relaxed);
    }

    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

/// С чего начинает читатель.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Entrance {
    /// Сразу с нужной силой.
    Settled,
    /// Клип уже звучал без очистки: чистый звук наплывает поверх исходного.
    OverOriginal,
}

/// Голос клипа, который открыл микшер.
pub(crate) struct OpenVoice {
    voice: VoiceFile,
    strength: Strength,
    entrance: Entrance,
}

impl OpenVoice {
    pub(crate) fn new(cleaning: &VoiceCleaning, entrance: Entrance) -> Self {
        let open = Self {
            voice: cleaning.voice.clone(),
            strength: Strength::default(),
            entrance,
        };
        open.strength.set(cleaning.strength);
        open
    }

    /// Годится ли этот читатель для клипа. Выключенную очистку он тоже умеет: сила станет
    /// нулевой, и открывать файл заново незачем.
    pub(crate) fn accepts(&self, voice: &VoiceFile) -> bool {
        self.voice == *voice
    }

    pub(crate) fn source(&self) -> &std::path::Path {
        &self.voice.source
    }

    /// Меняет силу прямо во время звучания.
    pub(crate) fn follow(&self, cleaning: Option<&VoiceCleaning>) {
        self.strength
            .set(cleaning.map_or(0.0, |cleaning| cleaning.strength));
    }

    pub(crate) fn sound(&self) -> Result<Box<dyn PlainSound>> {
        let format = format_of(&self.voice);
        let shape = AudioShape {
            format,
            speed: PlaybackSpeed::NORMAL,
        };
        let original = AudioReader::open(&self.voice.source, shape)?;
        Ok(Box::new(CleanedSound {
            original: FileSound::new(original),
            pieces: Pieces {
                folder: VoiceFolder::of(&self.voice)?,
                channels: usize::from(format.channels),
                open: HashMap::new(),
            },
            strength: self.strength.clone(),
            share: match self.entrance {
                Entrance::Settled => None,
                Entrance::OverOriginal => Some(0.0),
            },
            next: None,
        }))
    }
}

/// Каким сеть слышит этот голос.
pub(super) fn format_of(voice: &VoiceFile) -> AudioFormat {
    AudioFormat {
        sample_rate: RATE,
        channels: voice.channels.clamp(1, 2),
    }
}

struct CleanedSound {
    original: FileSound,
    pieces: Pieces,
    strength: Strength,
    /// Какая доля чистого звука слышна сейчас. `None`: переходить не от чего.
    share: Option<f32>,
    /// Отсчёт, на котором закончили прошлое чтение.
    next: Option<i64>,
}

impl PlainSound for CleanedSound {
    fn format(&self) -> AudioFormat {
        self.original.format()
    }

    fn read_at(&mut self, at: i64, target: &mut [f32]) -> Result<()> {
        self.original.read_at(at, target)?;
        if self.next.is_some_and(|next| next != at) {
            // После прыжка плавно переходить не от чего.
            self.share = None;
        }
        let channels = self.pieces.channels;
        let mut from = at;
        let mut rest = target;
        while !rest.is_empty() {
            let left = (rest.len() / channels) as i64;
            let run = left.min(same_kind_until(from) - from);
            let (part, later) = rest.split_at_mut(run as usize * channels);
            let clean = self.pieces.read(from, part.len())?;
            self.blend(part, clean.as_ref());
            rest = later;
            from += run;
        }
        self.next = Some(from);
        Ok(())
    }

    fn length(&self) -> i64 {
        self.original.length()
    }
}

impl CleanedSound {
    /// Подмешивает чистый звук. Кончается он — доля плавно уходит к исходному.
    fn blend(&mut self, target: &mut [f32], clean: Option<&CleanPart>) {
        let goes_on = clean.is_some_and(|clean| clean.goes_on);
        let wanted = if goes_on { self.strength.get() } else { 0.0 };
        let mut share = self.share.unwrap_or(wanted);
        let channels = self.pieces.channels;
        for (index, moment) in target.chunks_exact_mut(channels).enumerate() {
            share += (wanted - share).clamp(-1.0 / GLIDE, 1.0 / GLIDE);
            // Чистого звука нет, а доля ещё не дошла до нуля: такое бывает, только если кусок
            // пропал посреди звучания. Тогда вместо него исходный.
            let Some(clean) = clean else { continue };
            for (channel, sample) in moment.iter_mut().enumerate() {
                *sample += (clean.samples[index * channels + channel] - *sample) * share;
            }
        }
        self.share = Some(share);
    }
}

/// Где кончается участок, который читается одинаково: шов в начале куска или остальной кусок.
fn same_kind_until(at: i64) -> i64 {
    let start = Piece::of_sample(at).start();
    if at < start + SEAM {
        start + SEAM
    } else {
        start + PIECE
    }
}

/// Чистый звук участка.
struct CleanPart {
    samples: Vec<f32>,
    /// Продолжится ли он дальше. Нет — это хвост последней готовой минуты, и к его концу от чистого звука не должно остаться ничего: иначе на границе был бы щелчок.
    goes_on: bool,
}

/// Готовые куски одного файла.
struct Pieces {
    folder: VoiceFolder,
    channels: usize,
    open: HashMap<Piece, OpenPiece>,
}

impl Pieces {
    /// Чистый звук участка внутри одного куска. `None`: кусок ещё не посчитан.
    fn read(&mut self, at: i64, length: usize) -> Result<Option<CleanPart>> {
        let piece = Piece::of_sample(at);
        let inside = at - piece.start();
        // Нужны текущий кусок и хвост прошлого; остальные файлы держать незачем.
        self.open
            .retain(|open, _| *open == piece || Some(*open) == piece.previous());
        let Some(mut clean) = self.part(piece, inside, length)? else {
            // Этой минуты ещё нет, а начало её есть: им кончается прошлая.
            let previous = piece.previous().filter(|_| inside < SEAM);
            let tail = previous.map(|previous| self.part(previous, PIECE + inside, length));
            let tail = tail.transpose()?.flatten();
            return Ok(tail.map(|samples| CleanPart {
                samples,
                goes_on: false,
            }));
        };
        if inside < SEAM
            && let Some(previous) = piece.previous()
            && let Some(tail) = self.part(previous, PIECE + inside, length)?
        {
            let moments = clean.chunks_exact_mut(self.channels);
            let tails = tail.chunks_exact(self.channels);
            for (index, (moment, tail)) in moments.zip(tails).enumerate() {
                let share = ((inside + index as i64) as f32 + 0.5) / SEAM as f32;
                for (sample, before) in moment.iter_mut().zip(tail) {
                    *sample = before + (*sample - before) * share;
                }
            }
        }
        Ok(Some(CleanPart {
            samples: clean,
            goes_on: true,
        }))
    }

    fn part(&mut self, piece: Piece, inside: i64, length: usize) -> Result<Option<Vec<f32>>> {
        if !self.open.contains_key(&piece) {
            let Some(open) = self.folder.open(piece) else {
                return Ok(None);
            };
            self.open.insert(piece, open);
        }
        let Some(open) = self.open.get(&piece) else {
            return Ok(None);
        };
        let mut samples = vec![0.0; length];
        open.read(inside, self.channels, &mut samples)
            .map_err(|error| {
                EngineError::Neural(format!("чистый звук не читается: {error}").into())
            })?;
        Ok(Some(samples))
    }
}
