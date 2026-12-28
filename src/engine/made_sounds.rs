//! Звук инструментов, послушанный отдельно от монтажа: волна для таймлайна и частоты для движений под звук.
//!
//! Слушают то, что инструмент сыграл сам, без обработок и громкости клипа, — как у файла слушают сам файл. Считает всегда
//! процессорный эталон с обычными настройками: окно и помощники обязаны услышать одно и то же до последнего разряда, иначе
//! кадр, посчитанный впрок, не сойдётся с показанным.
use super::{
    ears::spectrum_of,
    plan::track::PlaybackClip,
    sound_graphs::{SoundChoices, SoundGraphs},
    timeline::{instrument_alone, to_media_range},
};
use crate::{
    media::payload::{Waveform, WaveformPeak},
    model::{
        ear::SoundSpectrum,
        project::{PlayedKey, Project},
        time::{Time, TimeRange},
    },
};
use media_engine::{
    analysis::listen_to_montage, error::EngineError, playback::Wake, timeline::Timeline,
};
use std::{
    collections::HashMap,
    fmt::{Debug, Formatter},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
};

/// Точек волны в секунде: столько же, сколько у файла, поэтому рисуют их одинаково.
pub(crate) const PEAKS_PER_SECOND: u32 = super::provider::WAVEFORM_PEAKS_PER_SECOND;

/// Что слышно в клипе с инструментом. Время идёт от начала клипа.
#[derive(Clone, Debug)]
pub(crate) struct MadeSound {
    /// Огибающая того же вида, что у файла.
    #[cfg_attr(not(test), expect(dead_code, reason = "нарисует её клип с нотами"))]
    pub(crate) waveform: Waveform,
    /// Сила частот: под неё двигаются клипы.
    pub(crate) spectrum: Arc<dyn SoundSpectrum>,
}

/// Слушает инструмент с приметой `key`. `None` — играть за него некому или нечего.
pub(crate) fn listen(
    project: &Project,
    key: PlayedKey,
    cancel: &AtomicBool,
) -> Result<Option<MadeSound>, EngineError> {
    let graphs = SoundGraphs::on_processor(SoundChoices::default());
    let clip = project.player_of(key);
    let clip = clip.and_then(|(place, clip)| PlaybackClip::player_in(project, place, clip));
    let montage = clip.and_then(|clip| Some((instrument_alone(&clip, &graphs)?, clip.timeline())));
    montage
        .map(|(montage, within)| hear(&montage, within, cancel))
        .transpose()
}

fn hear(
    montage: &Timeline,
    within: TimeRange,
    cancel: &AtomicBool,
) -> Result<MadeSound, EngineError> {
    let range = to_media_range(within);
    let heard = listen_to_montage(montage, range, PEAKS_PER_SECOND, cancel)?;
    let peaks = heard.sound.peaks.into_iter();
    let peaks = peaks.map(|peak| WaveformPeak::new(-peak, peak)).collect();
    let length = TimeRange::new(Time::ZERO, within.duration())
        .map_err(|error| EngineError::InvalidRequest(format!("{error:?}")))?;
    Ok(MadeSound {
        waveform: Waveform::new(length, peaks).with_loudness(heard.sound.loudness),
        spectrum: spectrum_of(Arc::new(heard.bands)),
    })
}

/// Больше послушанного не держат: ноту ведут мышью, и каждый её шаг — другой звук. Это предел памяти, а не вкуса.
const MOST_KEPT: usize = 256;

/// Слушает инструменты открытого проекта в своём потоке. Пока никто не просил, потока нет.
pub(crate) struct MadeSounds {
    wake: Wake,
    /// `None` вместо звука — его не получилось послушать, и просить снова незачем.
    ready: HashMap<PlayedKey, Option<Arc<MadeSound>>>,
    /// Что слушают сейчас и как это остановить.
    active: HashMap<PlayedKey, Arc<AtomicBool>>,
    listener: Option<Listener>,
}

struct Listener {
    orders: Sender<Order>,
    answers: Receiver<Answer>,
}

struct Order {
    project: Project,
    key: PlayedKey,
    cancelled: Arc<AtomicBool>,
}

type Answer = (PlayedKey, Option<Arc<MadeSound>>);

impl MadeSounds {
    pub(crate) fn new(wake: Wake) -> Self {
        Self {
            wake,
            ready: HashMap::new(),
            active: HashMap::new(),
            listener: None,
        }
    }

    /// Просит послушать эти звуки проекта. Прежние просьбы, которых здесь нет, отменяются.
    pub(crate) fn want(&mut self, project: &Project, wanted: &[PlayedKey]) {
        self.active.retain(|key, cancelled| {
            let is_wanted = wanted.contains(key);
            cancelled.fetch_or(!is_wanted, Ordering::Relaxed);
            is_wanted
        });
        if self.ready.len() > MOST_KEPT {
            self.ready.retain(|key, _| wanted.contains(key));
        }
        for key in wanted {
            if self.ready.contains_key(key) || self.active.contains_key(key) {
                continue;
            }
            let cancelled = Arc::new(AtomicBool::new(false));
            let order = Order {
                project: project.clone(),
                key: *key,
                cancelled: cancelled.clone(),
            };
            let wake = &self.wake;
            let listener = self
                .listener
                .get_or_insert_with(|| Listener::start(wake.clone()));
            if listener.orders.send(order).is_ok() {
                self.active.insert(*key, cancelled);
            } else {
                // Поток не запустился или упал: об этом уже сказано, и без звука живут.
                self.ready.insert(*key, None);
            }
        }
    }

    /// Забирает послушанное с прошлого раза.
    pub(crate) fn follow(&mut self) {
        let answers = self.listener.iter().flat_map(|own| own.answers.try_iter());
        for (key, sound) in answers {
            self.active.remove(&key);
            self.ready.insert(key, sound);
        }
    }

    /// Звук с такой приметой: и волна для таймлайна, и частоты. `None` — ещё не готов, просят его через [`Self::want`];
    /// `Some(None)` — послушать не вышло.
    pub(crate) fn sound(&self, key: PlayedKey) -> Option<Option<&Arc<MadeSound>>> {
        self.ready.get(&key).map(Option::as_ref)
    }
}

impl Listener {
    fn start(wake: Wake) -> Self {
        let (orders, waiting) = channel::<Order>();
        let (sender, answers) = channel();
        let started = std::thread::Builder::new()
            .name("made-sounds".into())
            .spawn(move || {
                for order in waiting {
                    let sound = match listen(&order.project, order.key, &order.cancelled) {
                        Ok(sound) => sound.map(Arc::new),
                        Err(EngineError::Cancelled) => continue,
                        Err(error) => {
                            eprintln!("Инструмент не удалось послушать: {error}");
                            None
                        }
                    };
                    if sender.send((order.key, sound)).is_err() {
                        return;
                    }
                    wake();
                }
            });
        if let Err(error) = started {
            eprintln!("Инструменты никто не слушает: поток не запустился: {error}");
        }
        Self { orders, answers }
    }
}

impl Debug for MadeSounds {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("MadeSounds")
            .field("ready", &self.ready.len())
            .field("active", &self.active.len())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::{
            ears::hear_for_motions,
            music_tests::{after, clip_named, opened},
        },
        model::knowledge::Knowledge,
    };
    use protocol::ObjectId;
    use serde_json::json;
    use std::{sync::mpsc, time::Duration};

    /// Барабан бьёт каждую секунду; клип начинается со второй.
    fn drums() -> Project {
        opened(json!([
            {"op": "instrument.place", "input": {"new": {
                "name": "Барабан", "sound": {"name": "drum"}, "values": {"decay": 0.2},
                "timeline": {"start": "2s", "end": "6s"},
                "plays": {"notes": {"length": "1s", "repeats": "round", "notes": [
                    {"from": "0.5s", "to": "0.6s", "pitch": 33}]}}}}}
        ]))
    }

    fn key_of(project: &Project) -> PlayedKey {
        let clip = project.clip(clip_named(project, "Барабан")).unwrap();
        project.played_key(clip).unwrap()
    }

    #[test]
    fn the_wave_rises_where_the_notes_are() {
        let project = drums();
        let sound = listen(&project, key_of(&project), &AtomicBool::new(false));
        let sound = sound.unwrap().unwrap();
        let peaks = sound.waveform.peaks();
        assert_eq!(peaks.len(), 4 * PEAKS_PER_SECOND as usize);
        assert_eq!(
            sound.waveform.range().duration(),
            Time::from_ticks(4 * crate::model::time::TICKS_PER_SECOND)
        );
        for second in 0..4 {
            let loudest = |from: usize, to: usize| {
                let own = &peaks[second * 100 + from..second * 100 + to];
                own.iter().map(WaveformPeak::max).fold(0.0, f32::max)
            };
            assert!(loudest(50, 60) > 0.2, "секунда {second}");
            assert!(loudest(30, 50) < 0.01, "секунда {second}");
        }
        let low = sound.spectrum.power_between(20.0, 150.0);
        assert!(low[52] > 100.0 * low[40].max(1e-9));
    }

    /// Одно и то же слушают один раз, а поправленную ноту — заново. Прошлую просьбу при этом бросают.
    #[test]
    fn the_listener_answers_what_is_wanted_now() {
        let (told, news) = mpsc::channel();
        let told = std::sync::Mutex::new(told);
        let wake: Wake = Arc::new(move || told.lock().unwrap().send(()).unwrap());
        let mut sounds = MadeSounds::new(wake);
        let first = drums();
        let key = key_of(&first);
        sounds.want(&first, &[key]);
        assert!(sounds.sound(key).is_none());
        news.recv_timeout(Duration::from_secs(60)).unwrap();
        sounds.follow();
        let heard = sounds.sound(key).flatten().unwrap().clone();
        sounds.want(&first, &[key]);
        assert!(sounds.active.is_empty(), "второй раз не слушают");

        let clip = ObjectId::Clip(clip_named(&first, "Барабан").value()).to_string();
        let moved = json!([{"op": "key.set", "input": {
            "clip": clip, "knob": "instrument.level", "at": "0s", "value": 10}}]);
        let second = after(&first, moved);
        let other = key_of(&second);
        assert_ne!(key, other);
        sounds.want(&second, &[other]);
        news.recv_timeout(Duration::from_secs(60)).unwrap();
        sounds.follow();
        let quiet = sounds.sound(other).flatten().unwrap();
        let peak = |sound: &MadeSound| {
            let peaks = sound.waveform.peaks().iter();
            peaks.map(WaveformPeak::max).fold(0.0, f32::max)
        };
        assert!(peak(quiet) < 0.5 * peak(&heard));
    }

    /// Помощник слышит инструмент сам и слышит то же, что окно: под удар титр прыгает и у него.
    #[test]
    fn a_helper_hears_the_instruments_of_the_project() {
        let project = after(
            &drums(),
            json!([
                {"op": "clip.connect", "as": "title", "input": {"new": {
                    "name": "Титр", "content": {"shape": {"kind": "ellipse"}},
                    "timeline": {"start": "0s", "end": "6s"}}}},
                {"op": "motion.add", "input": {"clip": {"$created": "title"}, "motion": {"cycle": {
                    "kind": "pulse", "unit": "whole", "strength": 100, "period": "1s",
                    "ear": {"low": 20, "high": 150, "hears": "loudness", "quiet": 10, "fade": "0.3s"}}}}},
            ]),
        );
        let heard = hear_for_motions(project, &Knowledge::default(), &AtomicBool::new(false));
        let (project, knowledge) = heard.unwrap();
        assert!(knowledge.heard().knows(key_of(&project)));
        let clip = project.clip(clip_named(&project, "Титр")).unwrap();
        let grown = |at: f64| {
            let at = Time::try_from_secs_f64(at).unwrap();
            let poses = clip
                .motions()
                .poses_at(at, clip.duration(), clip.crowd(), |_| 1);
            poses[0].poses[0].scale
        };
        assert!(grown(2.52) > 105.0 && grown(3.52) > 105.0);
        assert!(grown(2.4) < 101.0 && grown(1.0) == 100.0);
    }
}
