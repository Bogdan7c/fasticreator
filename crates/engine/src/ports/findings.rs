//! Чтения о том, чего самому документу не видно: что в проекте не в порядке и что слышат движения.
//!
//! Ответ собирают в потоке того, кто спросил: по снимку документа, диску и шрифтам этого компьютера. Причины находят те же функции, по
//! которым предупреждает окно.
use super::{
    input,
    measures::{ABOUT_NOTHING, described, told},
};
use crate::{
    model::{
        chart::{ChartSpec, skipped_rows},
        creative::EffectKind,
        ear::{Ear, EarTrouble},
        ids::ClipId,
        lead::LeadSource,
        project::{Clip, KeptApart, Place, Project},
        time::Time,
    },
    project_file::unresolved_sources,
};
use kernel::{Frozen, Reading, ReadingAsked, Readings};
use operations::{
    Content,
    wire::{
        Around, Wire as _,
        ids::{ClipRef, Numbered as _},
        keys::KnobRef,
    },
};
use protocol::{Capability, Refusal, RefusalCode, Right};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::num::NonZeroU16;

const PROBLEMS: &str = "project.problems";
const HEARD: &str = "motion.heard";

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Nothing {}

#[derive(Serialize, JsonSchema)]
struct ProblemsTold(Vec<ProblemTold>);

#[derive(Serialize, JsonSchema)]
struct ProblemTold {
    /// О каком объекте речь: «clip:5», «media:2», «compound:4» или «project».
    about: String,
    #[serde(flatten)]
    problem: Problem,
}

/// Что не в порядке.
#[derive(Serialize, JsonSchema)]
#[serde(tag = "problem", rename_all = "snake_case")]
enum Problem {
    /// Файла нет на месте: его клипы не видно и не слышно.
    MediaMissing,
    /// Такого шрифта на этом компьютере нет: титры набраны запасным.
    FontMissing {
        /// Пусто, если права на содержимое нет.
        family: Option<String>,
    },
    /// Таблицу, из которой взята диаграмма, убрали: она хранит последние числа.
    ChartTableGone,
    /// Колонки с числами диаграммы в таблице больше нет.
    ChartColumnGone {
        /// Пусто, если права на содержимое нет.
        column: Option<String>,
    },
    /// Строки таблицы, которых на диаграмме нет: номера с нуля.
    ChartRowsSkipped {
        rows: Vec<usize>,
        because: SkippedBecause,
    },
    /// Числа таблицы, которые можно понять двояко: пока не сказано, что значит запятая, их не берут никуда.
    NumbersUnclear { cells: usize },
    /// Содержимое графики не участвует в физике вместе с тем, что вокруг.
    InsideKeptApart { because: KeptApartBecause },
    /// Формула с ошибкой: ручка стоит на своём значении.
    FormulaBroken {
        knob: KnobRef,
        /// Что не так, словами разбора. В них бывает и сам текст формулы, поэтому без права на содержимое здесь пусто.
        mistake: Option<String>,
        /// Байты текста формулы, в которых ошибка.
        from: usize,
        to: usize,
    },
    /// Эффекта в этой программе нет, а копия его кода в проекте не читается: он хранится, но не рисуется.
    EffectUnknown {
        effect: String,
        /// Имя вида: «кто сделал/что это».
        kind: String,
    },
    /// Движение ничего не слышит.
    NothingHeard { knob: KnobRef, because: DeafBecause },
}

#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SkippedBecause {
    /// Вместо числа что-то другое.
    NotNumbers,
    /// Число можно понять двояко: выбрать, как читать, надо в таблице.
    TwoWays,
}

#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum KeptApartBecause {
    /// Скорость или обратный ход: время внутри идёт не так, как снаружи.
    Retimed,
    /// Растянута по одной стороне.
    Stretched,
    /// Сдвинута, а на ней самой стоят эффекты, маски или движения.
    Dressed,
    /// Вынесенные наружу ручки движутся.
    Driven,
}

impl From<KeptApart> for KeptApartBecause {
    fn from(reason: KeptApart) -> Self {
        match reason {
            KeptApart::Retimed => Self::Retimed,
            KeptApart::Stretched => Self::Stretched,
            KeptApart::Dressed => Self::Dressed,
            KeptApart::Driven => Self::Driven,
        }
    }
}

#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum DeafBecause {
    /// На выбранной дорожке здесь ничего не звучит.
    NothingSounds,
    /// Эти частоты здесь тише порога.
    TooQuiet,
    /// Звук ещё слушают. У службы без окна слушают его, только когда рисуют кадр.
    StillListening,
    /// Прослушать файл не вышло.
    Unreadable,
}

impl From<EarTrouble> for DeafBecause {
    fn from(trouble: EarTrouble) -> Self {
        match trouble {
            EarTrouble::NothingSounds => Self::NothingSounds,
            EarTrouble::TooQuiet => Self::TooQuiet,
            EarTrouble::StillListening => Self::StillListening,
            EarTrouble::Unreadable => Self::Unreadable,
        }
    }
}

/// Документ вместе с услышанным: таким его видят клипы.
fn seen(frozen: &Frozen) -> Result<Project, Refusal> {
    let seen = frozen.document.seen_from(Place::MAIN, &frozen.knowledge);
    seen.map_err(|gone| Refusal::from(operations::fault_of_place(gone)))
}

/// Слова человека видит только тот, у кого есть право на содержимое.
fn shown(words: &str, content: Content) -> Option<String> {
    (content == Content::Shown).then(|| words.to_owned())
}

fn problems(frozen: &Frozen, content: Content) -> Result<ProblemsTold, Refusal> {
    let document = seen(frozen)?;
    let mut found = Vec::new();
    let mut say = |about: String, problem| found.push(ProblemTold { about, problem });
    for media in unresolved_sources(&document) {
        say(media.name(), Problem::MediaMissing);
    }
    for family in document.font_families() {
        if !lettering::Fonts::shared().has_family(&family) {
            let family = shown(&family, content);
            say("project".to_owned(), Problem::FontMissing { family });
        }
    }
    for table in document.tables().iter() {
        let cells = table.two_ways().count();
        if cells > 0 {
            say(table.id().name(), Problem::NumbersUnclear { cells });
        }
    }
    for graphic in document.compounds() {
        let Some(chart) = graphic.chart() else {
            continue;
        };
        for problem in of_chart(&document, &chart.spec, content) {
            say(graphic.id().name(), problem);
        }
    }
    let heard = frozen.knowledge.heard();
    for clip in document.clips_everywhere() {
        let kept = document.kept_apart(clip).filter(|_| clip.joins_in());
        if let Some(because) = kept {
            let because = because.into();
            say(clip.id().name(), Problem::InsideKeptApart { because });
        }
        for effect in clip.effects().instances() {
            if let EffectKind::Unknown(unknown) = effect.kind() {
                let kind = format!("{}/{}", unknown.provider_id, unknown.kind_id);
                let effect = effect.id().name();
                say(clip.id().name(), Problem::EffectUnknown { effect, kind });
            }
        }
        for (parameter, lead) in clip.leads().filter(|(_, lead)| lead.is_on) {
            let knob = KnobRef::write(&parameter);
            let problem = match &lead.source {
                LeadSource::Formula(formula) => {
                    formula.mistake().map(|mistake| Problem::FormulaBroken {
                        knob: knob.clone(),
                        mistake: shown(&mistake.text, content),
                        from: mistake.at.start,
                        to: mistake.at.end,
                    })
                }
                LeadSource::Sound(ear) => ear
                    .trouble(clip.duration(), |sound| heard.knows(sound))
                    .map(|because| Problem::NothingHeard {
                        knob: knob.clone(),
                        because: because.into(),
                    }),
                // Пропавшую ведущую документ сам превращает в ключи: потерянной связи в нём не бывает.
                LeadSource::Knob { .. } => None,
            };
            if let Some(problem) = problem {
                say(clip.id().name(), problem);
            }
        }
    }
    Ok(ProblemsTold(found))
}

fn of_chart(document: &Project, spec: &ChartSpec, content: Content) -> Vec<Problem> {
    let table = spec.table.and_then(|table| document.tables().get(table));
    let Some(table) = table else {
        return vec![Problem::ChartTableGone];
    };
    if table.sheet().column(&spec.values).is_none() {
        let column = shown(&spec.values, content);
        return vec![Problem::ChartColumnGone { column }];
    }
    let skipped = skipped_rows(spec, table);
    [
        (skipped.two_ways, SkippedBecause::TwoWays),
        (skipped.not_numbers, SkippedBecause::NotNumbers),
    ]
    .into_iter()
    .filter(|(rows, _)| !rows.is_empty())
    .map(|(rows, because)| Problem::ChartRowsSkipped { rows, because })
    .collect()
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct HeardInput {
    clip: ClipRef,
    /// На сколько частей делить клип.
    #[serde(default = "usual_parts")]
    #[schemars(range(min = 1, max = 1000))]
    parts: NonZeroU16,
}

/// Частей в ответе, если не сказано сколько, и больше скольких не бывает.
const USUAL_PARTS: NonZeroU16 = NonZeroU16::new(50).unwrap();
const MOST_PARTS: u16 = 1_000;

const fn usual_parts() -> NonZeroU16 {
    USUAL_PARTS
}

#[derive(Serialize, JsonSchema)]
struct HeardTold {
    clip: String,
    /// Связи этого клипа со звуком.
    ears: Vec<EarTold>,
}

#[derive(Serialize, JsonSchema)]
struct EarTold {
    /// Ручка, которую ведёт звук.
    knob: KnobRef,
    /// Почему ничего не слышно. Пусто — слышно.
    trouble: Option<DeafBecause>,
    /// Отклик от 0 до 1 в начале каждой равной части клипа: по нему и движется ручка.
    levels: Vec<f32>,
}

fn heard_by(frozen: &Frozen, asked: HeardInput) -> Result<HeardTold, Refusal> {
    let names = input::no_names();
    let around = Around::new(&frozen.document, &names, &frozen.knowledge);
    let id: ClipId = input::field(asked.clip, &around, "clip")?;
    let document = seen(frozen)?;
    let clip = document.clip(id);
    let clip = clip.ok_or_else(|| Refusal::new(RefusalCode::NotFound).in_field("clip"))?;
    let parts = asked.parts.get().min(MOST_PARTS);
    let ears = clip.leads().filter_map(|(parameter, lead)| {
        let ear = lead.ear()?;
        Some(ear_told(
            frozen,
            clip,
            (KnobRef::write(&parameter), ear),
            parts,
        ))
    });
    Ok(HeardTold {
        clip: id.name(),
        ears: ears.collect(),
    })
}

fn ear_told(frozen: &Frozen, clip: &Clip, (knob, ear): (KnobRef, &Ear), parts: u16) -> EarTold {
    let length = clip.duration();
    let heard = frozen.knowledge.heard();
    let at = |part: u16| Time::from_ticks(length.ticks() / i64::from(parts) * i64::from(part));
    EarTold {
        knob,
        trouble: ear
            .trouble(length, |sound| heard.knows(sound))
            .map(DeafBecause::from),
        levels: (0..parts).map(|part| ear.level_at(at(part), 0)).collect(),
    }
}

/// Порт этих чтений. Своего состояния у него нет.
pub struct Findings;

impl Readings for Findings {
    fn list(&self) -> Vec<Capability> {
        vec![
            described::<Nothing, ProblemsTold>(
                PROBLEMS,
                "Что в проекте не в порядке: пропавшие файлы и шрифты, диаграммы без чисел, формулы с ошибкой, связи, которым нечего \
                 слушать или не за кем следовать. Пусто — всё в порядке.",
                Right::ReadProject,
                &ABOUT_NOTHING,
            ),
            described::<HeardInput, HeardTold>(
                HEARD,
                "Что слышат движения клипа: отклик по времени и причина, если не слышно ничего.",
                Right::ReadProject,
                &ABOUT_NOTHING,
            ),
        ]
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        let items = match asked.query {
            PROBLEMS => {
                input::read::<Nothing>(asked.input)?;
                told(&problems(&asked.frozen, asked.content)?)?
            }
            HEARD => told(&heard_by(&asked.frozen, input::read(asked.input)?)?)?,
            other => {
                return Err(Refusal::new(RefusalCode::UnknownOperation).with("got", other));
            }
        };
        Ok(Reading { items, next: None })
    }
}
