//! Что услышано в файлах. Каждый файл слушают один раз, и дальше автоматика файлов не читает.
use super::{VOICE_LUFS, waves::Waves};
use crate::media::payload::Waveform;
use crate::model::ear::SoundKey;
use crate::model::ids::MediaId;
use crate::model::media::{MediaContentKey, MediaKind};
use crate::model::project::ClipContent;
use crate::plan::{PlaybackPlan, PlaybackSource, track::PlaybackClip};
use media_engine::analysis::{self, LoudnessProfile};
use media_engine::error::EngineError;
use media_engine::time::MediaRange;
use media_engine::timeline::GainCurve;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Файл, который уже послушали, и выводы о нём: их просят при каждой правке монтажа.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HeardSource {
    phrases: Vec<MediaRange>,
    loudness: Option<f64>,
    speech: Option<bool>,
    levelling: GainCurve,
}

impl HeardSource {
    pub(crate) fn new(profile: &LoudnessProfile) -> Self {
        Self {
            phrases: profile.phrases(),
            loudness: profile.loudness(),
            speech: profile.sounds_like_speech(),
            levelling: profile.levelling(VOICE_LUFS),
        }
    }

    /// Отрезки файла, где говорят.
    pub(super) fn phrases(&self) -> &[MediaRange] {
        &self.phrases
    }

    pub(super) fn sounds_like_speech(&self) -> Option<bool> {
        self.speech
    }

    /// Кривая полного выравнивания во времени файла.
    pub(super) fn levelling(&self) -> &GainCurve {
        &self.levelling
    }
}

/// Всё прослушанное. Ключ — содержимое: после перепривязки прежние выводы не годятся. Копия дешёвая: окно берёт её в каждом кадре.
#[derive(Debug, Clone, Default)]
pub struct Hearing {
    sources: Arc<HashMap<MediaContentKey, Arc<HeardSource>>>,
    /// Нарисованное. Выводов автоматики оно не касается, и версии не меняет.
    waves: Waves,
    /// Растёт с каждым новым файлом: по нему видно, что кривые пора пересчитать.
    version: u64,
}

impl Hearing {
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Слушали ли уже этот файл.
    pub fn knows(&self, content: MediaContentKey) -> bool {
        self.sources.contains_key(&content)
    }

    pub fn learn(&mut self, content: MediaContentKey, profile: &LoudnessProfile) {
        let heard = Arc::new(HeardSource::new(profile));
        Arc::make_mut(&mut self.sources).insert(content, heard);
        self.version += 1;
    }

    /// Рисунок звука, который уже прослушали. `None` — его нет: не слушали или с тех пор забыли.
    pub fn wave(&self, sound: impl Into<SoundKey>) -> Option<&Waveform> {
        self.waves.of(sound.into())
    }

    /// Кладёт нарисованное. `shown` — что рисуют прямо сейчас: этого не забывают, сколько бы его ни было.
    pub fn draw(&mut self, sound: impl Into<SoundKey>, wave: Arc<Waveform>, shown: &[SoundKey]) {
        self.waves.draw(sound.into(), wave, shown);
    }

    /// Добавляет то, что услышал другой: слушать эти файлы второй раз незачем.
    pub fn join(&mut self, other: &Self) {
        self.waves.join(&other.waves);
        if Arc::ptr_eq(&self.sources, &other.sources) {
            return;
        }
        let news = other.sources.iter();
        let news: Vec<_> = news.filter(|(content, _)| !self.knows(**content)).collect();
        for (content, heard) in news {
            Arc::make_mut(&mut self.sources).insert(*content, Arc::clone(heard));
            self.version += 1;
        }
    }

    /// Файлы, без которых автоматика этого монтажа неполна, в порядке дорожек.
    pub fn unheard(&self, plan: &PlaybackPlan) -> Vec<MediaContentKey> {
        let sources = Sources::new(plan, self);
        let mut seen = HashSet::new();
        plan.every_montage()
            .flat_map(|montage| montage.clips())
            .filter_map(|clip| Some(sources.of_sound(clip)?.content_key()))
            .filter(|content| !self.knows(*content) && seen.insert(*content))
            .collect()
    }
}

/// Материалы монтажа и всё, что в них услышано.
pub(super) struct Sources<'a> {
    hearing: &'a Hearing,
    /// Указатель по номеру: поиск по большой библиотеке для каждого клипа был бы долгим.
    by_media: HashMap<MediaId, &'a PlaybackSource>,
}

impl<'a> Sources<'a> {
    pub(super) fn new(plan: &'a PlaybackPlan, hearing: &'a Hearing) -> Self {
        let sources = plan.sources().iter();
        Self {
            hearing,
            by_media: sources
                .map(|source| (source.resolved().media(), source))
                .collect(),
        }
    }

    /// Материал, из которого клип берёт звук.
    pub(super) fn of_sound(&self, clip: &PlaybackClip) -> Option<&'a PlaybackSource> {
        let ClipContent::Media(media) = clip.content() else {
            return None;
        };
        if clip.selected_stream().of_material() != Some(MediaKind::Audio) {
            return None;
        }
        self.by_media.get(media).copied()
    }

    /// Файл клипа, если клип берёт из него звук и файл уже услышан.
    pub(super) fn heard(&self, clip: &PlaybackClip) -> Option<&'a HeardSource> {
        let content = self.of_sound(clip)?.content_key();
        self.hearing.sources.get(&content).map(Arc::as_ref)
    }
}

/// Слушает всё, от чего зависит звук монтажа. Нужен экспорту: помощник не знает того, что уже
/// услышал редактор. Недоступные файлы пропускаются, о них сообщает сам экспорт.
pub fn listen_to(plan: &PlaybackPlan, cancel: &AtomicBool) -> Result<Hearing, EngineError> {
    let mut hearing = Hearing::default();
    let is_automated = plan.every_montage().any(|montage| {
        let mut tracks = montage.audio().tracks().iter();
        tracks.any(|track| track.mix().ducking.is_on())
            || montage
                .clips()
                .any(|clip| clip.voice_care().is_even_needed())
    });
    if !is_automated {
        return Ok(hearing);
    }
    hear_out(&mut hearing, plan, || cancel.load(Ordering::Relaxed))?;
    Ok(hearing)
}

/// Дослушивает файлы монтажа, которых ещё нет в `hearing`. Недоступные и испорченные
/// пропускаются: из-за одного файла не должна пропасть работа над остальными. `should_stop` спрашивают то и дело, хоть бы файл и длился часами.
pub fn hear_out(
    hearing: &mut Hearing,
    plan: &PlaybackPlan,
    should_stop: impl Fn() -> bool,
) -> Result<(), EngineError> {
    let wanted: HashSet<MediaContentKey> = hearing.unheard(plan).into_iter().collect();
    let sources = plan.sources().iter();
    for source in sources.filter(|source| wanted.contains(&source.content_key())) {
        let Some(path) = source.resolved().asset_path() else {
            continue;
        };
        match analysis::listen(Path::new(path.as_str()), PEAKS_NOT_NEEDED, |_| {
            should_stop()
        }) {
            Ok(heard) => hearing.learn(source.content_key(), &heard.loudness),
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(EngineError::SourceMissing(_)) => {}
            // Такой файл молчит и в плеере, а о поломке скажет тот, кто его играет или пишет.
            Err(error) => eprintln!("Файл {} не удалось прослушать: {error}", path.as_str()),
        }
    }
    Ok(())
}

/// Картинку волны экспорт не рисует: хватит самой грубой.
const PEAKS_NOT_NEEDED: u32 = 1;
