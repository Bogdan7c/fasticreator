//! Чистка нужных минут: по одной — когда готовят впрок, и всех сразу — для экспорта.
//!
//! Своего потока здесь нет: работают в потоке того, кто попросил, и он же решает, какую минуту чистить следующей.
use super::{
    PIECE, Piece, RATE, SEAM, shelf,
    shelf::{CleanPiece, VoiceFolder},
    sound::format_of,
};
use crate::{
    decode::audio::{AudioReader, AudioShape},
    error::{EngineError, Result},
    fingerprint::SeenFile,
    time::MediaTime,
    timeline::{PlaybackSpeed, VoiceFile, VoiceNeed},
};
use neural::{Neural, Urgency, voice::CleanVoice};
use std::{
    collections::HashSet,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// Сколько звука до куска сеть слушает, чтобы привыкнуть к его шуму. Дальше ответ уже почти
/// не отличается от того, что вышел бы при счёте с начала файла.
const LEAD: i64 = 5 * RATE as i64;
/// Сколько звука после куска нужно, чтобы его последние отсчёты слышали своё продолжение.
const AFTER: i64 = RATE as i64 / 10;
/// Как часто проверять, нужен ли ещё ответ.
const CHECK: Duration = Duration::from_millis(30);

/// Чиста ли уже эта минута файла: лежит она на полке. Ходит на диск; недоступный файл чистым не бывает.
pub fn is_clean(voice: &VoiceFile, minute: u64) -> bool {
    VoiceFolder::of(voice).is_ok_and(|folder| folder.has(Piece(minute)))
}

/// Чистая минута, которой на полке ещё нет.
#[must_use = "минута пропадёт, если не положить её на полку"]
pub struct CleanMinute {
    voice: VoiceFile,
    /// Файл, каким его читали.
    file: SeenFile,
    piece: Piece,
    clean: CleanPiece,
}

/// Чистит минуту файла. `watch` получает готовую долю и отвечает, нужен ли ещё ответ. На полку минуту кладут отдельно: пока её считали, полку могли и очистить.
pub fn clean_minute(
    neural: &Neural,
    voice: &VoiceFile,
    minute: u64,
    watch: &mut dyn FnMut(f32) -> bool,
) -> Result<CleanMinute> {
    let piece = Piece(minute);
    let file = SeenFile::of(&voice.source)?;
    let clean = clean_piece(neural, voice, piece, watch)?;
    let voice = voice.clone();
    Ok(CleanMinute {
        voice,
        file,
        piece,
        clean,
    })
}

impl CleanMinute {
    /// Кладёт минуту на полку. `shelf_limit` — сколько байт на диске может занимать чистый звук. Файл тем временем заменили — отказ: голос в минуте прежний.
    pub fn keep(self, shelf_limit: u64) -> Result<()> {
        self.file.check()?;
        let folder = VoiceFolder::seen(&self.file, &self.voice);
        folder.claim()?;
        folder.write(self.piece, &self.clean)?;
        if let Err(error) = shelf::tidy(self.voice.shelf.folder(), shelf_limit) {
            // Работе это не мешает: место освободится в следующий раз.
            eprintln!("Старый чистый звук не удалён: {error}");
        }
        Ok(())
    }
}

/// Чистит всё, чего ещё не хватает, и только потом возвращается: в готовый файл шум попасть
/// не должен. `progress` получает долю сделанного; если всё уже лежит готовым, его не зовут.
pub fn clean_now(
    neural: &Neural,
    needs: &[VoiceNeed],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    let mut missing = Vec::new();
    let mut seen = HashSet::new();
    for need in needs {
        let folder = VoiceFolder::of(&need.voice)?;
        folder.claim()?;
        for piece in &need.pieces {
            if seen.insert((&need.voice, *piece)) && !folder.has(*piece) {
                missing.push((&need.voice, *piece));
            }
        }
    }
    let count = missing.len() as f32;
    for (done, (voice, piece)) in missing.into_iter().enumerate() {
        let mut watch = |share: f32| {
            progress((done as f32 + share) / count);
            !cancel.load(Ordering::Relaxed)
        };
        let file = SeenFile::of(&voice.source)?;
        let clean = clean_piece(neural, voice, piece, &mut watch)?;
        file.check()?;
        VoiceFolder::seen(&file, voice).write(piece, &clean)?;
    }
    Ok(())
}

/// Читает минуту файла с разгоном и чистит. `watch` получает готовую долю и
/// отвечает, нужен ли ещё ответ.
fn clean_piece(
    neural: &Neural,
    voice: &VoiceFile,
    piece: Piece,
    watch: &mut dyn FnMut(f32) -> bool,
) -> Result<CleanPiece> {
    let format = format_of(voice);
    let channels = usize::from(format.channels);
    let from = (piece.start() - LEAD).max(0);
    let lead = (piece.start() - from) as usize;
    let mut reader = AudioReader::open(
        &voice.source,
        AudioShape {
            format,
            speed: PlaybackSpeed::NORMAL,
        },
    )?;
    if from > 0 {
        reader.seek(MediaTime::from_samples(from, RATE))?;
    }
    let kept = (PIECE + SEAM) as usize;
    let mut noisy = vec![0.0; (lead + kept + AFTER as usize) * channels];
    let heard = reader.read(&mut noisy)?;
    // За концом файла чистить нечего: там тишина.
    noisy.truncate(heard);
    let voices = split_channels(&noisy, channels);
    drop(noisy);
    let mut tickets: Vec<_> = voices
        .into_iter()
        .map(|channel| neural.run(Urgency::Background, CleanVoice::new(channel.into())))
        .collect();
    let mut clean = Vec::with_capacity(tickets.len());
    while let Some(ticket) = tickets.first() {
        let count = (clean.len() + tickets.len()) as f32;
        let done: f32 = tickets.iter().map(neural::Ticket::progress).sum();
        if !watch((clean.len() as f32 + done) / count) {
            // Квитанции исчезают вместе с нами, и видеокарта бросает работу.
            return Err(EngineError::Cancelled);
        }
        if let Some(answer) = ticket.wait(CHECK) {
            clean.push(answer?);
            drop(tickets.remove(0));
        }
    }
    let clean: Vec<&[f32]> = clean
        .iter()
        .map(|channel| {
            let end = channel.len().min(lead + kept);
            channel.get(lead..end).unwrap_or_default()
        })
        .collect();
    let length = clean.first().map_or(0, |channel| channel.len());
    let samples = (0..length)
        .flat_map(|index| clean.iter().map(move |channel| channel[index]))
        .collect();
    Ok(CleanPiece {
        channels: clean.len() as u32,
        samples,
    })
}

/// Каналы по отдельности. Одинаковые каналы чистятся один раз: так звучит почти любой
/// микрофон, записанный в стерео.
fn split_channels(samples: &[f32], channels: usize) -> Vec<Vec<f32>> {
    let moments = samples.chunks_exact(channels);
    let is_same = moments
        .clone()
        .all(|moment| moment.iter().all(|sample| *sample == moment[0]));
    let count = if is_same { 1 } else { channels };
    (0..count)
        .map(|channel| moments.clone().map(|moment| moment[channel]).collect())
        .collect()
}
