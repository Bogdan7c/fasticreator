//! `voice.clean`: чистит голоса клипов от шума.
//!
//! Обычно об этом никто не просит: служба сама видит, у каких клипов очистка включена и каких минут на полке ещё нет. Документ о готовом не знает: чистого нет —
//! звучит исходный звук, а экспорт досчитывает недостающее сам. Одна минута файла — одна работа: первой идёт та, что ближе к плейхеду, и после каждой выбирают заново.
use super::clean_voices::{CleanVoices, Cleaner, CleaningProgress, NotCleaned};
use crate::{
    engine::{
        cache_care::CacheKind,
        cache_gate::Writing,
        ports::input,
        voice_cleaning::{Voice, VoiceToClean, voices_to_clean},
    },
    model::{ids::ClipId, knowledge::Knowledge, project::Project, time::Time},
    session::works::{
        craft::{
            About, Asking, Craft, Described, Inputs, Made, Occupation, Ordered, SignsOfLife,
            Telling, Wanted,
        },
        standing::Situation,
        tools::Memory,
        underway::{Underway, left},
    },
};
use kernel::{Frozen, ProjectTurn, Reading, ReadingAsked, reasons};
use media_engine::{
    cleaning::{clean_minute, is_clean},
    error::EngineError,
    timeline::VoiceFile,
};
use operations::{
    reasons::CLIP_NOT_FOUND,
    wire::{
        Around,
        ids::{Numbered, Ref},
    },
};
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

pub const CLEAN: &str = "voice.clean";
const STATUS: &str = "voice.status";
/// Под каким именем в просьбе, итоге и чтении лежит клип.
const CLIP: &str = "clip";
const MINUTES: &str = "minutes";

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VoiceInput {
    /// Клип с голосом, у которого включена очистка.
    clip: Ref<ClipId>,
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
}

#[cfg(test)]
impl VoiceInput {
    pub fn of(clip: ClipId) -> Self {
        use operations::wire::Wire as _;
        Self {
            clip: Ref::write(&clip),
            variant: Some(VariantId::MAIN),
        }
    }
}

pub struct VoiceErrand {
    document: Project,
    voice: Voice,
    /// Что чистить.
    minutes: Vec<u64>,
    /// Что заодно узнать: лежит ли уже готовым. Спрашивать об этом по минуте за работу было бы долго.
    around: Vec<u64>,
    /// Клип, о котором попросили. `None` — служба взялась сама.
    clip: Option<ClipId>,
}

/// Настоящая чистка: сеть на видеокарте.
pub fn by_network() -> Cleaner {
    Arc::new(|underway, voice, minute, watch| {
        let kit = underway.kit().map_err(NotCleaned::Refused)?;
        let limit = underway.settings().media.cache.limit;
        let clean = clean_minute(&kit.neural, voice, minute, watch).map_err(NotCleaned::Engine)?;
        Ok(Box::new(move || clean.keep(limit)))
    })
}

pub(super) struct CleanVoice;

/// Занимает полку чистого звука. Её очищают — ждёт.
fn shelf_for(underway: &Underway<'_>) -> Result<Writing, NotCleaned> {
    let steps = underway.steps();
    let cache = &underway.tools().media.cache;
    let writing = cache.write(CacheKind::CleanVoices, &|| steps.should_stop());
    writing.ok_or(NotCleaned::Engine(EngineError::Cancelled))
}

/// Узнаёт, какие из этих минут уже лежат на полке.
fn look_at_shelf(
    voice: &Voice,
    file: &VoiceFile,
    minutes: &[u64],
    underway: &Underway<'_>,
) -> Result<(), NotCleaned> {
    let voices = &underway.tools().media.memory.voices;
    let _writing = shelf_for(underway)?;
    for minute in voices.missing(voice, minutes) {
        if underway.should_stop() {
            return Err(NotCleaned::Engine(EngineError::Cancelled));
        }
        if is_clean(file, minute) {
            voices.is_ready(voice, minute);
        }
    }
    Ok(())
}

/// Чем кончится работа, если минуты нет. Сюда сходятся все отказы: память о голосе не должна остаться при «ещё идёт».
fn not_cleaned(
    why: NotCleaned,
    errand: &VoiceErrand,
    (project, voices): (Option<ProjectTurn>, &CleanVoices),
) -> Refusal {
    let refusal = match why {
        NotCleaned::Engine(EngineError::Cancelled) => {
            voices.has_stopped();
            return left();
        }
        NotCleaned::Engine(error) => {
            eprintln!("Голос не очищен: {error}");
            input::engine_failed_in(&errand.document, &error)
        }
        NotCleaned::Refused(refusal) => refusal,
    };
    voices.has_failed(project, &errand.voice, &refusal);
    refusal
}

/// Что нужно этому клипу, если его голос велено чистить.
fn need_of(document: &Project, clip: ClipId) -> Option<VoiceToClean> {
    let mut needs = voices_to_clean(document, Time::ZERO).into_iter();
    needs.find(|need| need.clip == clip)
}

/// Минуты файла идут подряд, и хватает краёв.
fn print(minutes: &[u64]) -> u64 {
    let ends = minutes.iter().min().zip(minutes.iter().max());
    ends.map_or(0, |(first, last)| first << 32 | last)
}

/// Начало ключа всех дел этого голоса.
fn key_of(voice: &Voice) -> String {
    let file = voice.source.display();
    let Voice {
        channels, revision, ..
    } = voice;
    format!("{file}@{revision}x{channels}/")
}

/// Чистит всё заказанное, чего на полке ещё нет.
fn clean(errand: &VoiceErrand, underway: &Underway<'_>) -> Result<(), NotCleaned> {
    let tools = underway.tools();
    let (voices, voice) = (&tools.media.memory.voices, &errand.voice);
    let shelves = tools.workshop.shelves().map_err(NotCleaned::Refused)?;
    let file = voice.on(&shelves.voices);
    look_at_shelf(voice, &file, &errand.around, underway)?;
    loop {
        // Полку могли очистить и посреди дела: пока чистили одну минуту, пропали прежние.
        let missing = voices.missing(voice, &errand.minutes);
        if missing.is_empty() {
            return Ok(());
        }
        for (done, minute) in missing.iter().copied().enumerate() {
            let before = done as f32 / missing.len() as f32;
            let mut watch = |share: f32| {
                voices.is_at(underway.project(), voice, minute, share);
                underway.report_in_loop(before + share / missing.len() as f32);
                !underway.should_stop()
            };
            let keep = (tools.media.cleaner)(underway, &file, minute, &mut watch)?;
            let _writing = shelf_for(underway)?;
            keep().map_err(NotCleaned::Engine)?;
            voices.is_ready(voice, minute);
        }
    }
}

impl Craft for CleanVoice {
    type Input = VoiceInput;
    type Errand = VoiceErrand;

    fn described(&self) -> Described {
        Described {
            id: CLEAN,
            summary: "Чистит от шума голос клипа, у которого включена очистка. Редактор делает это сам, минуту за минутой от плейхеда: просить нужно, только чтобы \
                      дождаться одного клипа или попробовать снова после неудачи. Монтажа готовое не меняет: до него звучит исходный звук.",
            doing: "Cleaning voices",
            occupation: Occupation::Ahead("voices"),
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::EditDirectly],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[CLIP_NOT_FOUND, reasons::VOICE_NOT_CLEANED],
        }
    }

    fn variant_of(&self, input: &VoiceInput) -> Option<VariantId> {
        input.variant
    }

    fn order(
        &self,
        input: VoiceInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<VoiceErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let names = input::no_names();
        let around = Around::new(&frozen.document, &names, &frozen.knowledge);
        let clip = input::field(input.clip, &around, CLIP)?;
        let need = need_of(&frozen.document, clip).ok_or_else(|| {
            let refusal = Refusal::new(RefusalCode::NotAllowedHere);
            refusal.because(reasons::VOICE_NOT_CLEANED).in_field(CLIP)
        })?;
        let errand = VoiceErrand {
            document: frozen.document.clone(),
            voice: need.voice,
            around: need.minutes.clone(),
            minutes: need.minutes,
            clip: Some(clip),
        };
        Ok(Ordered::about(frozen, errand))
    }

    /// Первой — показанная ветка, в ней — клип ближе к плейхеду, а в клипе — минута.
    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, VoiceErrand>> {
        let voices = &now.memory.media.voices;
        let looked_at = now.memory.attention.looked_at().moment;
        let mut documents: Vec<&Frozen> = now.open.documents.iter().collect();
        documents.sort_by_key(|own| own.variant != now.open.shown);
        let needs = documents.into_iter().flat_map(|frozen| {
            let is_shown = frozen.variant == now.open.shown;
            let near = if is_shown { looked_at } else { Time::ZERO };
            let needs = voices_to_clean(&frozen.document, near).into_iter();
            needs.map(move |need| (frozen, need))
        });
        let needs: Vec<_> = needs.collect();
        let mut asked = HashMap::<Voice, HashSet<_>>::new();
        for (frozen, need) in &needs {
            let clips = asked.entry(need.voice.clone()).or_default();
            clips.insert((frozen.variant, need.clip));
        }
        voices.turn_to(now.open.project, asked);
        let mut seen = HashSet::new();
        let mut wanted = Vec::new();
        for (frozen, need) in needs {
            let Some(attempt) = voices.attempt_at(&need.voice) else {
                continue;
            };
            let missing: Arc<[u64]> = voices.missing(&need.voice, &need.minutes).into();
            for minute in missing.iter().copied() {
                let voice = need.voice.clone();
                if !seen.insert((voice.clone(), minute)) {
                    continue;
                }
                let key = format!("{}{minute}#{attempt}", key_of(&voice));
                let around = Arc::clone(&missing);
                wanted.push(Wanted::new(key, move || {
                    let errand = VoiceErrand {
                        document: frozen.document.clone(),
                        voice,
                        minutes: vec![minute],
                        around: around.to_vec(),
                        clip: None,
                    };
                    Ordered::about(frozen.clone(), errand)
                }));
            }
        }
        wanted
    }

    fn will_not_retry(&self, key: &str, memory: &Memory, why: &Refusal) {
        let is_own = |voice: &Voice| key.starts_with(&key_of(voice));
        memory.media.voices.is_given_up(is_own, why);
    }

    /// Сам файл и то, что эти минуты ещё велено чистить.
    fn inputs(&self, errand: &VoiceErrand, document: &Project, _: &Knowledge) -> Inputs {
        let needs = voices_to_clean(document, Time::ZERO).into_iter();
        let mut needs = needs.filter(|need| need.voice == errand.voice);
        let inputs = match errand.clip {
            Some(clip) => {
                let need = needs.find(|need| need.clip == clip);
                let minutes =
                    need.map(|need| (format!("{}.voice", clip.name()), print(&need.minutes)));
                minutes.map(|minutes| Inputs::of([minutes]))
            }
            None => {
                let has_all = |need: VoiceToClean| {
                    errand.minutes.iter().all(|own| need.minutes.contains(own))
                };
                needs.any(has_all).then(Inputs::default)
            }
        };
        let mut sources = document.media_sources().iter();
        let source = sources.find(|own| {
            own.asset_path()
                .is_some_and(|own| errand.voice.source.as_os_str() == own)
        });
        // Чистить больше не велят — нет и входа: такая перемена тоже видна.
        inputs.map_or_else(Inputs::default, |inputs| inputs.with_files(source))
    }

    fn make(&self, errand: &VoiceErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let memory = &underway.tools().media.memory;
        let cleaned = clean(errand, underway);
        let of_whom = (underway.project(), &memory.voices);
        cleaned.map_err(|why| not_cleaned(why, errand, of_whom))?;
        let mut told = Map::from_iter([(MINUTES.to_owned(), json!(errand.minutes))]);
        told.extend(
            errand
                .clip
                .map(|clip| (CLIP.to_owned(), json!(clip.name()))),
        );
        // Час голоса — больше гигабайта: пора посмотреть, умещается ли кеш в предел.
        memory.cache.has_grown();
        Ok(Made::told(told))
    }

    fn readings(&self) -> Vec<Telling> {
        vec![Telling {
            id: STATUS,
            summary: "Как идёт очистка голоса у клипов, где она включена: клип, состояние, готовая доля от нуля до единицы и причина неудачи. Пока чистого звука нет, \
                      звучит исходный.",
            input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            output: json!({
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        CLIP: { "type": "string" },
                        "state": { "enum": ["working", "ready", "failed"] },
                        "share": { "type": "number" },
                        "refusal": { "type": "object", "description": "Почему не вышло." },
                    },
                },
            }),
            rights: &[Right::ReadProject],
            acts_on: ActsOn::OneVariant,
            refusals: &[],
        }]
    }

    fn read(&self, asked: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        let needs = voices_to_clean(&asked.frozen.document, Time::ZERO).into_iter();
        let told = needs.map(|need| {
            let clip = need.clip.name();
            match memory.media.voices.progress(&need) {
                CleaningProgress::Working(share) => {
                    json!({ CLIP: clip, "state": "working", "share": share })
                }
                CleaningProgress::Ready => json!({ CLIP: clip, "state": "ready", "share": 1.0 }),
                CleaningProgress::Failed(refusal) => {
                    json!({ CLIP: clip, "state": "failed", "refusal": refusal })
                }
            }
        });
        Ok(Reading {
            items: Value::Array(told.collect()),
            next: None,
        })
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::fake::trial_of_voice()
    }
}
