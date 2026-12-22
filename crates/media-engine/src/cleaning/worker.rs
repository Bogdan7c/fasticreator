//! Работник, который чистит нужные минуты в фоне, и та же работа сразу — для экспорта.
use super::{
    PIECE, Piece, RATE, SEAM, shelf,
    shelf::{CleanPiece, VoiceFolder},
    sound::format_of,
};
use crate::{
    decode::audio::{AudioReader, AudioShape},
    error::{EngineError, Result},
    time::MediaTime,
    timeline::{PlaybackSpeed, VoiceFile, VoiceNeed},
};
use neural::{Neural, Urgency, voice::CleanVoice};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

/// Сколько звука до куска сеть слушает, чтобы привыкнуть к его шуму. Дальше ответ уже почти
/// не отличается от того, что вышел бы при счёте с начала файла.
const LEAD: i64 = 5 * RATE as i64;
/// Сколько звука после куска нужно, чтобы его последние отсчёты слышали своё продолжение.
const AFTER: i64 = RATE as i64 / 10;
/// Как часто проверять, нужен ли ещё ответ.
const CHECK: Duration = Duration::from_millis(30);

/// Как идёт очистка клипа.
#[derive(Clone, Debug, PartialEq)]
pub enum CleaningProgress {
    /// Готовая доля, от нуля до единицы.
    Working(f32),
    Ready,
    Failed(EngineError),
}

/// Кусок одного файла.
type Place = (VoiceFile, Piece);

#[derive(Default)]
struct State {
    needs: Vec<VoiceNeed>,
    ready: HashSet<Place>,
    /// Файлы, с которыми не вышло. Пока клип просит то же самое, повторять незачем.
    failed: HashMap<VoiceFile, EngineError>,
    /// Что считается сейчас и какая доля готова.
    current: Option<(Place, f32)>,
    is_closed: bool,
}

impl State {
    /// Первый нужный кусок, которого ещё нет.
    fn next(&self) -> Option<Place> {
        let mut places = self.needs.iter().flat_map(|need| {
            let pieces = need.pieces.iter();
            pieces.map(|piece| (need.voice.clone(), *piece))
        });
        places.find(|place| !self.failed.contains_key(&place.0) && !self.ready.contains(place))
    }

    fn is_wanted(&self, (voice, piece): &Place) -> bool {
        let mut needs = self.needs.iter();
        !self.is_closed && needs.any(|need| need.voice == *voice && need.pieces.contains(piece))
    }

    fn progress(&self, clip: u64) -> Option<CleaningProgress> {
        let need = self.needs.iter().find(|need| need.clip == clip)?;
        if let Some(error) = self.failed.get(&need.voice) {
            return Some(CleaningProgress::Failed(error.clone()));
        }
        let done: f32 = need
            .pieces
            .iter()
            .map(|piece| {
                let place = (need.voice.clone(), *piece);
                match &self.current {
                    _ if self.ready.contains(&place) => 1.0,
                    Some((current, share)) if *current == place => *share,
                    _ => 0.0,
                }
            })
            .sum();
        let share = done / need.pieces.len().max(1) as f32;
        Some(if share >= 1.0 {
            CleaningProgress::Ready
        } else {
            CleaningProgress::Working(share)
        })
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Под замком только списки: паника соседа их не портит.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Чистит голоса монтажа в своём потоке. Окно говорит, что нужно, и спрашивает, как дела.
pub struct VoiceCleaner {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl VoiceCleaner {
    /// `shelf_limit` — сколько байт на диске может занимать чистый звук. `on_change` зовётся
    /// с потока работника, когда готов ещё кусок или что-то не вышло.
    pub fn start(
        neural: Neural,
        shelf_limit: u64,
        on_change: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let known = shared.clone();
        let worker = std::thread::Builder::new()
            .name("voice-cleaner".into())
            .spawn(move || {
                while let Some(place) = wait_for_work(&known) {
                    fulfil(&known, &neural, place, shelf_limit);
                    on_change();
                }
            })?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    /// Говорит, что нужно теперь. Прежние просьбы забываются, а кусок, который больше не
    /// нужен, бросается на полпути.
    pub fn want(&self, needs: Vec<VoiceNeed>) {
        let mut state = self.shared.lock();
        if state.needs == needs {
            return;
        }
        state
            .failed
            .retain(|voice, _| needs.iter().any(|need| need.voice == *voice));
        state.needs = needs;
        self.shared.changed.notify_all();
    }

    /// Как идёт очистка клипа. `None`: клип о ней не просил.
    pub fn progress(&self, clip: u64) -> Option<CleaningProgress> {
        self.shared.lock().progress(clip)
    }
}

impl Drop for VoiceCleaner {
    fn drop(&mut self) {
        self.shared.lock().is_closed = true;
        self.shared.changed.notify_all();
        let worker = self.worker.take();
        if worker.is_some_and(|worker| worker.join().is_err()) {
            eprintln!("Поток очистки голоса закончился паникой");
        }
    }
}

/// Ждёт следующий кусок. `None`: пора закрываться.
fn wait_for_work(shared: &Shared) -> Option<Place> {
    let mut state = shared.lock();
    loop {
        if state.is_closed {
            return None;
        }
        if let Some(place) = state.next() {
            state.current = Some((place.clone(), 0.0));
            return Some(place);
        }
        state = shared
            .changed
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

/// Готовит кусок и записывает, чем кончилось.
fn fulfil(shared: &Shared, neural: &Neural, place: Place, shelf_limit: u64) {
    let (voice, piece) = &place;
    let outcome = VoiceFolder::of(voice).and_then(|folder| {
        folder.claim()?;
        if folder.has(*piece) {
            return Ok(());
        }
        let mut watch = |share| {
            let mut state = shared.lock();
            state.current = Some((place.clone(), share));
            state.is_wanted(&place)
        };
        clean_piece(neural, voice, &folder, *piece, &mut watch)?;
        if let Err(error) = shelf::tidy(voice.shelf.folder(), shelf_limit) {
            // Работе это не мешает: место освободится в следующий раз.
            eprintln!("Старый чистый звук не удалён: {error}");
        }
        Ok(())
    });
    let mut state = shared.lock();
    state.current = None;
    match outcome {
        Ok(()) => {
            state.ready.insert(place);
        }
        Err(EngineError::Cancelled) => {}
        Err(error) => {
            eprintln!("Голос {} не очищен: {error}", voice.source.display());
            state.failed.insert(place.0, error);
        }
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
        let folder = VoiceFolder::of(voice)?;
        clean_piece(neural, voice, &folder, piece, &mut watch)?;
    }
    Ok(())
}

/// Читает минуту файла с разгоном, чистит и кладёт на диск. `watch` получает готовую долю и
/// отвечает, нужен ли ещё ответ.
fn clean_piece(
    neural: &Neural,
    voice: &VoiceFile,
    folder: &VoiceFolder,
    piece: Piece,
    watch: &mut dyn FnMut(f32) -> bool,
) -> Result<()> {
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
    folder.write(
        piece,
        &CleanPiece {
            channels: clean.len() as u32,
            samples,
        },
    )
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
