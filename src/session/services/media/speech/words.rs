//! Чтения о речи: `speech.words` отдаёт фразы монтажа, `speech.gaps` — паузы и запинки в них, `speech.status` — как идёт дело.
//!
//! Текст принадлежит файлу, а на место в монтаже его ставят заново для той версии документа, о которой спросили. Поправки человека уже внутри. Ни слов, ни имён файлов в `speech.status`
//! нет: его читают и те, кому содержимое не открыто.
use super::known::Speech;
use crate::{
    engine::{
        automation::SoundAutomation,
        ports::input,
        speech::{SpeechMaterial, SpokenMontage, speech_print},
    },
    model::{
        project::Project,
        time::{Time, TimeRange},
    },
    session::works::{craft::Telling, tools::Memory},
    spoken::{
        SpokenText, TranscriptLine,
        gaps::{FoundGaps, GapKind, GapRules},
    },
};
use kernel::{Reading, ReadingAsked, reasons};
use media_engine::transcript::SpeechProgress;
use operations::wire::{
    Around, Wire as _,
    time::{Length, Moment, Span},
};
use protocol::{ActsOn, Refusal, RefusalCode, Right, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

const WORDS: &str = "speech.words";
const GAPS: &str = "speech.gaps";
const STATUS: &str = "speech.status";
/// Столько строк в ответе, если просящий не сказал, сколько ему надо. Не настройка: он говорит это сам.
const USUAL_PAGE: usize = 500;

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WordsInput {
    /// Только фразы, которые хотя бы краем попадают сюда. Не названо — весь монтаж.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    range: Option<Span>,
}

/// Правила, по которым ищут паузы. Не названное берётся из настроек человека.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GapsInput {
    /// Предлагать ли паузы.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pauses: Option<bool>,
    /// Предлагать ли «эээ» и «ммм».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hums: Option<bool>,
    /// Пауза короче этого — обычное дыхание речи.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    longer_than: Option<Length>,
    /// Сколько тишины остаётся от паузы.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    leave: Option<Length>,
}

/// Фраза на своём месте в монтаже.
#[derive(Serialize, JsonSchema)]
struct Phrase {
    start: Moment,
    end: Moment,
    text: String,
    /// Модель гадала: текст стоит проверить.
    is_doubtful: bool,
    /// Слова в порядке текста. Пусто, пока их места не найдены.
    words: Vec<Word>,
    /// «Эээ» и «ммм», которых в тексте нет.
    hums: Vec<Span>,
}

#[derive(Serialize, JsonSchema)]
struct Word {
    start: Moment,
    end: Moment,
    text: String,
    /// Вырезано: на монтаже его не слышно, но вернуть можно.
    is_cut: bool,
}

/// Место, которое можно укоротить.
#[derive(Serialize, JsonSchema)]
struct Gap {
    kind: Kind,
    /// Сколько длится сама пауза или запинка.
    length: Length,
    /// Что вырезать из монтажа, чтобы осталось сколько велено.
    cut: Span,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Pause,
    Hum,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum State {
    /// Никто ничего не просил.
    Idle,
    Working,
    /// Известно всё, что есть в монтаже.
    Ready,
    /// Показано то, что расслышали раньше, а остального ещё не слушали.
    Incomplete,
    Failed,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Material {
    Speech,
    OnlyMusic,
    Nothing,
}

#[derive(Serialize, JsonSchema)]
struct Status {
    state: State,
    /// Готовая доля, от нуля до единицы.
    share: f32,
    /// Догоняет ли текст правки сам.
    listens: bool,
    /// Что звучит в показанной ветке. Нет поля — ещё не смотрели.
    #[serde(skip_serializing_if = "Option::is_none")]
    material: Option<Material>,
    /// Почему не вышло.
    #[serde(skip_serializing_if = "Option::is_none")]
    refusal: Option<Value>,
}

pub(super) fn readings() -> Vec<Telling> {
    let list = |item: Value| json!({ "type": "array", "items": item });
    vec![
        Telling {
            id: WORDS,
            summary: "Фразы и слова монтажа на своих местах: с поправками человека и без музыки. Слушать новое чтение не начинает: чего ещё не расслышали, того в ответе нет, а всё ли \
                      расслышано, говорит `speech.status`.",
            input: input::schema_of::<WordsInput>(),
            output: list(input::schema_of::<Phrase>()),
            rights: &[Right::ReadContent],
            acts_on: ActsOn::OneVariant,
            refusals: &[],
        },
        Telling {
            id: GAPS,
            summary: "Паузы и запинки в речи монтажа: что вырезать, чтобы речь шла ровнее. Ищут по тем же правилам, что и окно, а чего вы не назвали, берут из настроек. Расслышано не \
                      всё — `speech.not_heard`: нерасслышанное выглядело бы паузой.",
            input: input::schema_of::<GapsInput>(),
            output: list(input::schema_of::<Gap>()),
            rights: &[Right::ReadContent],
            acts_on: ActsOn::OneVariant,
            refusals: &[reasons::SPEECH_NOT_HEARD],
        },
        Telling {
            id: STATUS,
            summary: "Как идёт расшифровка речи: состояние, готовая доля, есть ли что слушать и почему не вышло. Слов здесь нет.",
            input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            output: input::schema_of::<Status>(),
            rights: &[Right::ReadProject],
            acts_on: ActsOn::Whole,
            refusals: &[],
        },
    ]
}

pub(super) fn read(asked: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
    let speech = &memory.media.speech;
    match asked.query {
        WORDS => {
            let names = input::no_names();
            let around = Around::new(&asked.frozen.document, &names, &asked.frozen.knowledge);
            let own: WordsInput = input::read(asked.input)?;
            let range = own.range.map(|range| input::field(range, &around, "range"));
            let range = range.transpose()?;
            speech.is_needed();
            let lines = spoken(asked, memory)?.lines.into_iter();
            let lines = lines.filter(|line| range.is_none_or(|range| touches(line, range)));
            paged(asked, lines.map(|line| json!(phrase(&line))))
        }
        GAPS => {
            speech.is_needed();
            let rules = rules(input::read(asked.input)?, asked, speech)?;
            let SpokenText { lines, seams } = spoken(asked, memory)?;
            // Спрашивают после того, как взяли текст: перестали слышать всё посреди этого — ответа нет.
            if !is_heard(asked, memory) {
                return Err(not_heard());
            }
            let rate = asked.frozen.document.settings().frame_rate();
            let found = FoundGaps::find(&lines, &seams, &rules, rate)
                .open
                .into_iter();
            let gaps = found.map(|gap| {
                json!(Gap {
                    kind: match gap.kind {
                        GapKind::Pause => Kind::Pause,
                        GapKind::Hum => Kind::Hum,
                    },
                    length: Length::write(&gap.length),
                    cut: Span::write(&gap.cut),
                })
            });
            paged(asked, gaps)
        }
        _ => Ok(Reading {
            items: json!(status(speech)),
            next: None,
        }),
    }
}

/// Расслышано ли всё, что звучит именно в той версии ветки, о которой спросили.
fn is_heard(asked: &ReadingAsked<'_>, memory: &Memory) -> bool {
    let frozen = &asked.frozen;
    let print = speech_print(&frozen.document);
    let heard = memory.heard.in_project(frozen.project).version();
    let speech = &memory.media.speech;
    speech.has_heard(frozen.project, (frozen.variant, print), heard)
}

fn not_heard() -> Refusal {
    Refusal::new(RefusalCode::NotAllowedHere).because(reasons::SPEECH_NOT_HEARD)
}

/// Речь той ветки, о которой спросили, для её нынешней версии. Собирается план: недёшево, зато текст всегда стоит там, где его клип.
fn spoken(asked: &ReadingAsked<'_>, memory: &Memory) -> Result<SpokenText, Refusal> {
    let frozen = &asked.frozen;
    let document: Project = frozen.knowledge.hear(&frozen.document);
    let plan = super::plan_of(&document)?;
    let hearing = memory.heard.in_project(frozen.project);
    let automation = SoundAutomation::of(&plan, &hearing);
    let speech = &memory.media.speech;
    let lost = speech.lost();
    let montage = SpokenMontage::new(&plan, &automation, &lost, document.speech_fixes());
    Ok(montage.text(&speech.transcripts()))
}

fn touches(line: &TranscriptLine, range: TimeRange) -> bool {
    line.start < range.end() && line.end > range.start()
}

fn phrase(line: &TranscriptLine) -> Phrase {
    let words = line.words.iter().map(|word| Word {
        start: Moment::write(&word.start),
        end: Moment::write(&word.end),
        text: line.text[word.text.clone()].to_owned(),
        is_cut: word.cut.is_some(),
    });
    Phrase {
        start: Moment::write(&line.start),
        end: Moment::write(&line.end),
        text: line.text.clone(),
        is_doubtful: line.is_doubtful,
        words: words.collect(),
        hums: line.hums.iter().map(Span::write).collect(),
    }
}

fn rules(own: GapsInput, asked: &ReadingAsked<'_>, speech: &Speech) -> Result<GapRules, Refusal> {
    let names = input::no_names();
    let around = Around::new(&asked.frozen.document, &names, &asked.frozen.knowledge);
    let time = |own: Option<Length>, name, usual: Time| match own {
        Some(own) => input::field(own, &around, name),
        None => Ok(usual),
    };
    // Служба ещё ни разу не смотрела на настройки — значит, и слушать было некогда.
    let usual = speech.rules().ok_or_else(not_heard)?;
    Ok(GapRules {
        shortens_pauses: own.pauses.unwrap_or(usual.shortens_pauses),
        cuts_hums: own.hums.unwrap_or(usual.cuts_hums),
        longer_than: time(own.longer_than, "longer_than", usual.longer_than)?,
        leave: time(own.leave, "leave", usual.leave)?,
    })
}

/// Страница списка. Продолжают её номером строки: речь одной версии монтажа не переставляют.
fn paged(asked: &ReadingAsked<'_>, items: impl Iterator<Item = Value>) -> Result<Reading, Refusal> {
    let first = match asked.page.and_then(|page| page.after.as_deref()) {
        Some(after) => after.parse::<usize>().map_err(|_| {
            let moved = Refusal::new(RefusalCode::Malformed);
            moved.in_field("after")
        })?,
        None => 0,
    };
    let most = asked.page.map_or(USUAL_PAGE, |page| page.most as usize);
    let mut rest = items.skip(first);
    let own: Vec<Value> = rest.by_ref().take(most.max(1)).collect();
    let next = rest.next().map(|_| (first + own.len()).to_string());
    Ok(Reading {
        items: Value::Array(own),
        next,
    })
}

fn status(speech: &Speech) -> Status {
    let refusal = speech.refusal();
    let progress = speech.progress();
    let state = match &progress {
        _ if refusal.is_some() => State::Failed,
        // О нынешнем монтаже слух ещё мог и не узнать: его ответ тогда о прежнем, и готовым такое не зовут.
        _ if speech.is_working() => State::Working,
        None => State::Idle,
        Some(SpeechProgress::Ready) => State::Ready,
        Some(SpeechProgress::Failed(_)) => State::Failed,
        // Начатое бросили: прежде расслышанное показано, а остального никто не слушает.
        Some(SpeechProgress::Missing | SpeechProgress::Working(_)) => State::Incomplete,
    };
    Status {
        share: match (&state, progress) {
            (State::Ready, _) => 1.0,
            (_, Some(SpeechProgress::Working(share))) => share,
            _ => 0.0,
        },
        state,
        listens: speech.listens(),
        material: speech.material().map(|material| match material {
            SpeechMaterial::Present => Material::Speech,
            SpeechMaterial::OnlyMusic => Material::OnlyMusic,
            SpeechMaterial::Absent => Material::Nothing,
        }),
        refusal: refusal.map(|refusal| json!(refusal)),
    }
}
