//! `sound.hear`: слушает файлы и инструменты.
//!
//! Никто об этом не просит: служба сама видит, чего не хватает. Ответов два, и живут они в разных местах. Частоты, под которые движутся клипы, узнаёт документ
//! ([`Knowledge`]): без них правка не пройдёт и кадр не выйдет. Рисунок и громкость окно берёт из общей памяти ([`Heard`]), и документу до них дела нет.
//!
//! «Не расслышали» — тоже ответ. Без него о пропавшем файле спрашивали бы вечно, а правка, которой нужен его звук, ждала бы до своего срока.
//!
//! [`Heard`]: crate::session::works::Heard
use crate::{
    engine::{ears, made_sounds, ports::input},
    media::payload::Waveform,
    model::{
        ear::{HeardSounds, SoundKey, SoundSpectrum},
        ids::{ClipId, MediaId},
        knowledge::{Knowledge, Question},
        media::{MediaContentKey, MediaSource},
        project::{Clip, PlayedKey, Project},
        time::Time,
    },
    session::works::{
        craft::{
            About, Answers, Asking, Craft, Described, Inputs, Made, Occupation, Ordered,
            SignsOfLife, Wanted,
        },
        standing::Situation,
        tools::Memory,
        underway::{Underway, left},
    },
};
use kernel::{Frozen, reasons};
use media_engine::error::EngineError;
use operations::wire::{
    Around,
    ids::{Numbered as _, Ref},
};
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, Value, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

pub const HEAR: &str = "sound.hear";
/// Под какими именами в итоге лежат файл, ревизия его содержимого, клип с инструментом и то, расслышали ли.
const MEDIA: &str = "media";
const VERSION: &str = "version";
const CLIP: &str = "clip";
const HEARD: &str = "heard";
/// Что слушали: рисунок или частоты.
const FOR: &str = "for";

/// Файл, волну которого слушали, и вышло ли. Про частоты окну рассказывает сам документ.
pub fn drawn(told: &Value) -> Option<(MediaId, u64, bool)> {
    if told.get(FOR)? != Reason::Picture.word() {
        return None;
    }
    let media = MediaId::of_name(&told.get(MEDIA)?.as_str()?.parse().ok()?)?;
    Some((
        media,
        told.get(VERSION)?.as_u64()?,
        told.get(HEARD)?.as_bool()?,
    ))
}

/// Слышит, сколько уже прослушано, и отвечает, не пора ли бросить.
pub(super) type Watch<'a> = &'a dyn Fn(Time) -> bool;

/// Звук, разложенный по частотам.
type Spectrum = Arc<dyn SoundSpectrum>;

/// Чем слушают файлы. Своё у проверок: монтаж в них бывает из выдуманных файлов.
#[derive(Clone, Copy)]
pub(super) struct Ears {
    pub draw: fn(&MediaSource, Watch<'_>) -> Result<Waveform, EngineError>,
    pub spectrum: fn(&MediaSource, Watch<'_>) -> Result<Spectrum, EngineError>,
}

impl Ears {
    pub const REAL: Self = Self {
        draw: |source, watch| ears::draw_file(path_of(source)?, watch),
        spectrum: |source, watch| ears::hear_file(path_of(source)?, watch),
    };
}

pub(super) fn path_of(source: &MediaSource) -> Result<&Path, EngineError> {
    let path = source.asset_path().map(Path::new);
    path.ok_or_else(|| EngineError::SourceMissing(Default::default()))
}

/// Что слушают.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Sought {
    /// Волна и громкость файла.
    Drawing(MediaContentKey),
    /// Частоты файла: под них движутся клипы.
    Spectrum(MediaContentKey),
    /// Инструмент: и волна, и частоты за один раз.
    Played(PlayedKey),
}

impl From<SoundKey> for Sought {
    fn from(sound: SoundKey) -> Self {
        sound.split(Self::Spectrum, Self::Played)
    }
}

impl Sought {
    /// Содержимое файла и примета инструмента: другой файл или другая нота — уже другое дело.
    fn key(self) -> String {
        let file = |file: MediaContentKey, what: Reason| {
            let (media, version) = (file.media().value(), file.revision().value());
            format!("media:{media}@{version}/{}", what.word())
        };
        match self {
            Self::Drawing(own) => file(own, Reason::Picture),
            Self::Spectrum(own) => file(own, Reason::Motion),
            Self::Played(own) => format!("played:{:x}", own.value()),
        }
    }

    /// Тот ли это ещё файл в этом документе. За инструмент отвечает тот, кто его назвал: ищут его прямо среди клипов.
    fn is_in(self, document: &Project) -> bool {
        match self {
            Self::Drawing(file) | Self::Spectrum(file) => {
                let source = document.media_source(file.media());
                source.is_some_and(|source| source.content_key() == file)
            }
            Self::Played(_) => true,
        }
    }

    /// От чего зависит, что услышат. Пусто — этого в документе больше нет. `under_sound` — он же, но со звуком: ручку инструмента могло вести услышанное.
    fn inputs_in(self, document: &Project, under_sound: impl FnOnce() -> Project) -> Inputs {
        match self {
            Self::Drawing(file) | Self::Spectrum(file) => {
                Inputs::default().with_files(document.media_source(file.media()))
            }
            Self::Played(played) => {
                let project = under_sound();
                let Some((_, clip)) = project.player_of(played) else {
                    return Inputs::default();
                };
                let mut clips = project.clips_everywhere();
                let start = clips.find(|own| own.id() == clip).map(Clip::source_start);
                // Рисунок повторяется, и примета у каждого круга одна, а шум барабана в нём свой: на слух не отличить, но разряды другие.
                let round = start.unwrap_or_default().ticks().cast_unsigned();
                Inputs::of([
                    ("sound".to_owned(), played.value()),
                    ("round".to_owned(), round),
                ])
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Reason {
    Picture,
    Motion,
}

impl Reason {
    const fn word(self) -> &'static str {
        match self {
            Self::Picture => "picture",
            Self::Motion => "motion",
        }
    }
}

/// Кому это понадобилось.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    /// Правка ждёт ответа и без него не пройдёт.
    Edit,
    Motion,
    /// На экране волна или движение, которое примеряют.
    Window,
}

/// Чего не хватает и в какой по счёту ветке.
struct Need {
    at: usize,
    why: Why,
    sought: Sought,
}

impl Need {
    fn of(self, documents: &[Frozen]) -> Wanted<'_, HearErrand> {
        let (why, sought) = (self.why, self.sought);
        let frozen = &documents[self.at];
        let wanted = Wanted::new(sought.key(), move || {
            let errand = HearErrand {
                is_for_motion: why == Why::Motion,
                ..HearErrand::of(sought, frozen)
            };
            Ordered::ahead(frozen.clone(), errand)
        });
        if why == Why::Edit {
            wanted.overtaking()
        } else {
            wanted
        }
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HearInput {
    /// Что послушать.
    sound: Sounding,
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Sounding {
    /// Файл из библиотеки.
    Media(Ref<MediaId>),
    /// Клип с инструментом. Слушают то, что он сыграл сам, без громкости и обработок клипа.
    Clip(Ref<ClipId>),
}

#[cfg(test)]
#[path = "hear_tests.rs"]
mod tests;

#[cfg(test)]
impl HearInput {
    pub fn of_clip(clip: ClipId) -> Self {
        use operations::wire::Wire as _;
        Self {
            sound: Sounding::Clip(Ref::write(&clip)),
            variant: Some(VariantId::MAIN),
        }
    }
}

pub struct HearErrand {
    sought: Sought,
    /// Слушают ради движения этого монтажа, а не ради программы или мыши над плиткой. Движение убрали — не нужен и ответ.
    is_for_motion: bool,
    /// Монтаж под звуком, который уже известен.
    project: Project,
    frozen: Frozen,
}

impl HearErrand {
    fn of(sought: Sought, frozen: &Frozen) -> Self {
        Self {
            sought,
            is_for_motion: false,
            project: frozen.knowledge.hear(&frozen.document),
            frozen: frozen.clone(),
        }
    }

    /// Рассказ о файле: чей звук слушали, зачем и вышло ли.
    fn told_of_file(
        &self,
        file: MediaContentKey,
        why: Reason,
        is_heard: bool,
    ) -> Map<String, Value> {
        Map::from_iter([
            (MEDIA.to_owned(), json!(file.media().name())),
            (VERSION.to_owned(), json!(file.revision().value())),
            (FOR.to_owned(), json!(why.word())),
            (HEARD.to_owned(), json!(is_heard)),
        ])
    }

    fn source(&self, file: MediaContentKey) -> Result<&MediaSource, Refusal> {
        let source = self.project.media_source(file.media());
        source.ok_or_else(|| Refusal::new(RefusalCode::NotFound))
    }

    /// Ответ, который узнаёт документ.
    fn learned(&self, sound: SoundKey, heard: Option<Spectrum>, told: Map<String, Value>) -> Made {
        let seen = &self.frozen.knowledge;
        Made::learned(Answers {
            seen: seen.clone(),
            known: seen.with_heard(seen.heard().with(sound, heard)),
            told,
        })
    }
}

pub(super) struct Hear {
    ears: Ears,
    /// Рисунок, который дослушивают: осталось меньше половины.
    ending: Mutex<Option<MediaContentKey>>,
    /// Чего ещё не слышали движения каждой открытой ветки. Раздать звук клипам недёшево, а спрашивают после каждой правки, хотя изменилась одна ветка из многих.
    asked: Mutex<Vec<Asked>>,
}

/// Ветка, о которой уже спросили.
#[derive(Clone)]
struct Asked {
    document: Project,
    heard: HeardSounds,
    unheard: Arc<[SoundKey]>,
}

impl Default for Hear {
    fn default() -> Self {
        #[cfg(not(test))]
        let ears = Ears::REAL;
        #[cfg(test)]
        let ears = super::fake::ears_by_name();
        Self::with(ears)
    }
}

impl Hear {
    pub fn with(ears: Ears) -> Self {
        Self {
            ears,
            ending: Mutex::default(),
            asked: Mutex::default(),
        }
    }

    /// Чего не слышали движения каждой из веток, в том же порядке.
    fn unheard_in(&self, documents: &[Frozen]) -> Vec<Arc<[SoundKey]>> {
        let mut asked = lock(&self.asked);
        let answered = documents.iter().map(|own| {
            let heard = own.knowledge.heard();
            let mut known = asked.iter();
            let known =
                known.find(|known| known.heard == *heard && known.document.is_same(&own.document));
            known.cloned().unwrap_or_else(|| Asked {
                document: own.document.clone(),
                heard: heard.clone(),
                unheard: if own.document.listens() {
                    let project = own.knowledge.hear(&own.document);
                    project.unheard_sounds(&own.knowledge).into()
                } else {
                    Arc::default()
                },
            })
        });
        let answered: Vec<Asked> = answered.collect();
        asked.clone_from(&answered);
        drop(asked);
        answered.into_iter().map(|own| own.unheard).collect()
    }
}

impl Craft for Hear {
    type Input = HearInput;
    type Errand = HearErrand;

    fn described(&self) -> Described {
        Described {
            id: HEAR,
            summary: "Слушает файл или инструмент, под который движутся клипы. Редактор делает это сам, как только звук кому-нибудь понадобился. Итог называет \
                      предмет и говорит, вышло ли: нечитаемый файл — тоже ответ, движения под него стоят.",
            doing: "Listening",
            occupation: Occupation::Ahead("sounds"),
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::ReadContent],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                operations::reasons::MEDIA_NOT_FOUND,
                operations::reasons::CLIP_NOT_FOUND,
                reasons::MEDIA_HAS_NO_SOUND,
                reasons::SOUND_SILENT,
            ],
        }
    }

    fn variant_of(&self, input: &HearInput) -> Option<VariantId> {
        input.variant
    }

    fn order(&self, input: HearInput, asking: &Asking<'_>) -> Result<Ordered<HearErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let names = input::no_names();
        let around = Around::new(&frozen.document, &names, &frozen.knowledge);
        let nothing = |reason: &str| Refusal::new(RefusalCode::NotAllowedHere).because(reason);
        let sought = match input.sound {
            Sounding::Media(media) => {
                let media = input::field(media, &around, "sound")?;
                let source = frozen.document.media_source(media);
                let source = source.filter(|source| source.streams().audio);
                let source = source.ok_or_else(|| nothing(reasons::MEDIA_HAS_NO_SOUND))?;
                Sought::Spectrum(source.content_key())
            }
            Sounding::Clip(clip) => {
                let clip = input::field(clip, &around, "sound")?;
                let project = frozen.knowledge.hear(&frozen.document);
                let mut clips = project.clips_everywhere();
                let clip = clips.find(|own| own.id() == clip);
                let key = clip.and_then(|clip| project.played_key(clip));
                Sought::Played(key.ok_or_else(|| nothing(reasons::SOUND_SILENT))?)
            }
        };
        let errand = HearErrand::of(sought, &frozen);
        Ok(Ordered::about(frozen, errand))
    }

    /// Первыми — звуки, которых ждёт чья-то правка, за ними то, без чего стоят движения на экране, потом рисунки и, наконец, движения остальных веток.
    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, HearErrand>> {
        let documents = &now.open.documents;
        let sought = now.memory.attention.sounds_sought();
        let hearing = now.memory.heard.in_project(now.open.project);
        let unheard = self.unheard_in(documents);
        let mut shown = documents.iter();
        let shown = shown.position(|own| own.variant == now.open.shown);
        let shown = shown.unwrap_or_default();
        let need = |at: usize, why: Why| {
            move |sound: &SoundKey| Need {
                at,
                why,
                sought: (*sound).into(),
            }
        };
        let edits = now.open.awaited.iter().filter_map(|question| {
            let Question::Sound(sound) = question else {
                return None;
            };
            // Чья это правка, вопрос не говорит. Файл есть у всех веток, а инструмент ищут там, где под него движутся.
            let at = sound.split(
                |_| Some(shown),
                |_| unheard.iter().position(|own| own.contains(sound)),
            );
            Some(need(at?, Why::Edit)(sound))
        });
        // Карточку прокрутили мимо, но дослушать осталось меньше, чем уже прослушали. Бросай такое всегда — и листая туда-сюда, не дослушали бы ничего.
        let ending = *lock(&self.ending);
        let drawings = sought.waves.iter().chain(&sought.loudness).chain(&ending);
        let drawings = drawings.map(|file| Need {
            at: shown,
            why: Why::Window,
            sought: Sought::Drawing(*file),
        });
        let elsewhere = unheard.iter().enumerate();
        let elsewhere = elsewhere.flat_map(|(at, own)| own.iter().map(need(at, Why::Motion)));
        let needs = edits
            .chain(unheard[shown].iter().map(need(shown, Why::Motion)))
            .chain(sought.tried.iter().map(need(shown, Why::Window)))
            .chain(drawings)
            .chain(elsewhere);
        let is_missing = |need: &Need| {
            let frozen = &documents[need.at];
            // Окно могло говорить ещё о прежнем проекте или о файле, которого уже нет.
            need.sought.is_in(&frozen.document)
                && !match need.sought {
                    // Рисунок забывают, а громкость помнят: кривым монтажа её хватает.
                    Sought::Drawing(file) => {
                        let is_drawn = hearing.wave(file).is_some();
                        is_drawn || hearing.knows(file) && !sought.waves.contains(&file)
                    }
                    Sought::Spectrum(file) => frozen.knowledge.heard().knows(file),
                    Sought::Played(played) => frozen.knowledge.heard().knows(played),
                }
        };
        let mut seen = HashSet::new();
        needs
            .filter(|need| is_missing(need) && seen.insert(need.sought))
            .map(|need| need.of(documents))
            .collect()
    }

    /// О ходе не спрашивают, а «не расслышано» и есть ответ: о звуке по-прежнему ничего не известно.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    /// Файл сменили, ноту поправили — слушали уже не то. Убрали движение, ради которого слушали, — ответ не нужен никому. Остальное
    /// звуку предмета не помеха: ни место клипа, ни его громкость.
    fn inputs(&self, errand: &HearErrand, document: &Project, knowledge: &Knowledge) -> Inputs {
        let sought = errand.sought;
        if errand.is_for_motion {
            let under_sound = knowledge.hear(document);
            let mut unheard = under_sound.unheard_sounds(knowledge).into_iter();
            if !unheard.any(|sound| Sought::from(sound) == sought) {
                return Inputs::default();
            }
        }
        sought.inputs_in(document, || knowledge.hear(document))
    }

    fn make(&self, errand: &HearErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let tools = underway.tools();
        let turn = errand.frozen.project;
        let shown = || -> Vec<SoundKey> {
            let sought = tools.attention.sounds_sought();
            sought.waves.iter().map(|file| (*file).into()).collect()
        };
        match errand.sought {
            Sought::Drawing(file) => {
                let source = errand.source(file)?;
                let _ending = Ending(&self.ending);
                let wave = (self.ears.draw)(source, &|heard| {
                    if heard.ticks() * 2 > source.duration().ticks() {
                        *lock(&self.ending) = Some(file);
                    }
                    must_stop(underway, heard, source.duration())
                });
                let wave = answered(wave)?;
                let is_heard = wave.is_some();
                if let Some(wave) = wave {
                    let mut hearing = tools.heard.in_project(turn);
                    if !hearing.knows(file) {
                        hearing.learn(file, wave.loudness());
                    }
                    hearing.draw(file, Arc::new(wave), &shown());
                    tools.heard.learn(turn, &hearing);
                }
                Ok(Made::told(errand.told_of_file(
                    file,
                    Reason::Picture,
                    is_heard,
                )))
            }
            Sought::Spectrum(file) => {
                let source = errand.source(file)?;
                let heard = (self.ears.spectrum)(source, &|heard| {
                    must_stop(underway, heard, source.duration())
                });
                let heard = answered(heard)?;
                let told = errand.told_of_file(file, Reason::Motion, heard.is_some());
                Ok(errand.learned(file.into(), heard, told))
            }
            Sought::Played(played) => {
                let clip = errand.project.player_of(played);
                let length = clip.and_then(|(_, id)| {
                    let mut clips = errand.project.clips_everywhere();
                    clips.find(|clip| clip.id() == id).map(Clip::duration)
                });
                let made = made_sounds::listen(&errand.project, played, |heard| {
                    must_stop(underway, heard, length.unwrap_or_default())
                });
                let made = answered(made)?.flatten();
                let mut told = Map::from_iter([(HEARD.to_owned(), json!(made.is_some()))]);
                told.extend(clip.map(|(_, clip)| (CLIP.to_owned(), json!(clip.name()))));
                let spectrum = made.map(|made| {
                    let mut hearing = tools.heard.in_project(turn);
                    hearing.draw(played, Arc::new(made.waveform), &shown());
                    tools.heard.learn(turn, &hearing);
                    made.spectrum
                });
                Ok(errand.learned(played.into(), spectrum, told))
            }
        }
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::fake::trial_of_hearing()
    }
}

/// Рассказывает, сколько прослушано, и отвечает, не пора ли бросить.
fn must_stop(underway: &Underway<'_>, heard: Time, whole: Time) -> bool {
    // О длине файл мог и соврать: доля больше единицы не бывает.
    let share = heard.as_secs_f64() / whole.as_secs_f64().max(f64::EPSILON);
    underway.report_in_loop(share.min(1.0) as f32);
    underway.should_stop()
}

/// Дослушивать больше нечего, чем бы дело ни кончилось.
struct Ending<'a>(&'a Mutex<Option<MediaContentKey>>);

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        *lock(self.0) = None;
    }
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// «Не вышло» — тоже ответ: `None`. Подробности с путями остаются владельцу, а заказчик узнаёт только, что звука нет.
fn answered<T>(heard: Result<T, EngineError>) -> Result<Option<T>, Refusal> {
    match heard {
        Ok(heard) => Ok(Some(heard)),
        Err(EngineError::Cancelled) => Err(left()),
        Err(error) => {
            eprintln!("Послушать не вышло: {error}");
            Ok(None)
        }
    }
}
