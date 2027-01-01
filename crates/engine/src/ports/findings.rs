//! Чтения о том, чего самому документу не видно: что в проекте не в порядке и что слышат движения.
//!
//! Ответ собирают в потоке того, кто спросил: по снимку документа, диску и шрифтам этого компьютера. Причины находят те же функции, по
//! которым предупреждает окно.
use super::{
    input,
    measures::{ABOUT_NOTHING, described, told},
};
use crate::{
    effect_trial::{EffectStanding, KnownEffects},
    model::{
        chart::{ChartSpec, skipped_rows},
        creative::EffectKind,
        ear::{Ear, EarTrouble, HeardSounds},
        ids::ClipId,
        project::{Clip, FormerWork, KeptApart, Place, Project},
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
        /// Имя вида. Пусто, если права на содержимое нет.
        kind: Option<String>,
    },
    /// Эффект не прошёл пробу на этом компьютере, и в кадре его нет. Подробности и повтор — `effect.trials` и `effect.check`.
    EffectFailed {
        effect: String,
        /// Имя вида. Пусто, если права на содержимое нет.
        kind: Option<String>,
        /// То же слово, что `why` в `effect.trials`: `broken`, `interrupted`, `not_started`, `stopped`.
        because: &'static str,
    },
    /// Видео подменили другим под тем же именем, а это осталось от прежнего: маска может идти мимо лица, которое закрывала. Найти путь заново — `tracking.object.track_again`, оставить
    /// как есть — `tracking.looks_right` и `mask.looks_right`.
    MadeForFormerVideo {
        /// Предметы, за которыми едет клип, его маски и концы линий.
        paths: Vec<String>,
        /// Маски, вырезающие предмет, который показали на прежнем видео.
        cut_outs: Vec<String>,
    },
    /// Клип ждёт своего же места: его держат те, кого держит он сам. Он стоит, как его нарисовали, пока одну из связей не снимут.
    WaitsInCircle {
        /// Клипы круга по порядку: каждый ждёт следующего, последний — первого. Один клип ждёт сам себя: плашка стоит рядом с текстом, по которому
        /// себя меряет.
        circle: Vec<String>,
    },
    /// В файле этот клип держался за другие по кругу: за родителя, соседа или маску. Такую связь не удержать, и при открытии её сняли. Сказано об
    /// этом, пока проект открыт; привязать клип заново можно сразу.
    TieLetGo,
    /// Движение ничего не слышит.
    NothingHeard {
        #[serde(flatten)]
        by: Listener,
        because: DeafBecause,
    },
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
pub(super) fn seen(frozen: &Frozen) -> Result<Project, Refusal> {
    let seen = frozen.document.seen_from(Place::MAIN, &frozen.knowledge);
    seen.map_err(|gone| Refusal::from(operations::fault_of_place(gone)))
}

/// Слова человека видит только тот, у кого есть право на содержимое.
fn shown(words: &str, content: Content) -> Option<String> {
    (content == Content::Shown).then(|| words.to_owned())
}

fn problems(
    frozen: &Frozen,
    effects: &KnownEffects,
    content: Content,
) -> Result<ProblemsTold, Refusal> {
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
    for (clip, circle) in document.circles_everywhere() {
        let circle = circle.into_iter().map(|clip| clip.name()).collect();
        say(clip.name(), Problem::WaitsInCircle { circle });
    }
    let heard = frozen.knowledge.heard();
    for clip in document.clips_everywhere() {
        if frozen.untied.contains(&clip.id()) {
            say(clip.id().name(), Problem::TieLetGo);
        }
        let kept = document.kept_apart(clip).filter(|_| clip.joins_in());
        let kept = kept.map(|because| Problem::InsideKeptApart {
            because: because.into(),
        });
        let own = kept
            .into_iter()
            .chain(of_former_video(&document, clip))
            .chain(of_effects(clip, effects, content))
            .chain(of_formulas(clip, content))
            .chain(of_ears(clip, heard));
        own.for_each(|problem| say(clip.id().name(), problem));
    }
    Ok(ProblemsTold(found))
}

/// Что на клипе держится на видео, которого в файле уже нет.
fn of_former_video(document: &Project, clip: &Clip) -> Option<Problem> {
    let (mut paths, mut cut_outs) = (Vec::new(), Vec::new());
    for work in document.former_work_on(clip) {
        match work {
            FormerWork::Path(object) => paths.push(object.name()),
            FormerWork::CutOut(mask) => cut_outs.push(mask.name()),
        }
    }
    let has_any = !(paths.is_empty() && cut_outs.is_empty());
    has_any.then_some(Problem::MadeForFormerVideo { paths, cut_outs })
}

fn of_effects<'a>(
    clip: &'a Clip,
    known: &'a KnownEffects,
    content: Content,
) -> impl Iterator<Item = Problem> + 'a {
    let effects = clip.effects().instances().iter();
    effects.filter_map(move |effect| match effect.kind() {
        EffectKind::Unknown(unknown) => Some(Problem::EffectUnknown {
            effect: effect.id().name(),
            kind: shown(&unknown.kind_id, content),
        }),
        EffectKind::Catalog(settings) => match known.standing(settings.effect())? {
            EffectStanding::Refused(refusal) => Some(Problem::EffectFailed {
                effect: effect.id().name(),
                kind: shown(settings.effect().id().as_str(), content),
                because: refusal.name(),
            }),
            EffectStanding::Checking | EffectStanding::Passed(_) => None,
        },
        EffectKind::Lut(_) => None,
    })
}

/// Ручки, формула которых не считается. Пропавшую ведущую документ сам превращает в ключи: потерянной связи в нём не бывает.
fn of_formulas(clip: &Clip, content: Content) -> impl Iterator<Item = Problem> + '_ {
    let leads = clip.leads().filter(|(_, lead)| lead.is_on);
    leads.filter_map(move |(parameter, lead)| {
        let mistake = lead.formula()?.mistake()?;
        Some(Problem::FormulaBroken {
            knob: KnobRef::write(&parameter),
            mistake: shown(&mistake.text, content),
            from: mistake.at.start,
            to: mistake.at.end,
        })
    })
}

fn of_ears(clip: &Clip, heard: &HeardSounds) -> impl Iterator<Item = Problem> {
    let ears = ears_of(clip).filter(|ear| ear.is_on);
    ears.filter_map(|Listening { by, ear, .. }| {
        let trouble = ear.trouble(clip.duration(), |sound| heard.knows(sound))?;
        let because = trouble.into();
        Some(Problem::NothingHeard { by, because })
    })
}

/// Кто в клипе слушает звук.
#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Listener {
    /// Ручка, которую ведёт звук.
    Knob(KnobRef),
    /// Движение, которое отвечает на звук, а не повторяется само.
    Motion(String),
}

struct Listening<'a> {
    by: Listener,
    ear: &'a Ear,
    is_on: bool,
}

/// Движения и связи клипа, которые слушают звук.
fn ears_of(clip: &Clip) -> impl Iterator<Item = Listening<'_>> {
    let motions = clip.motions().as_slice().iter().filter_map(|motion| {
        Some(Listening {
            by: Listener::Motion(motion.id().name()),
            ear: motion.kind().ear()?,
            is_on: motion.is_on(),
        })
    });
    let leads = clip.leads().filter_map(|(parameter, lead)| {
        Some(Listening {
            by: Listener::Knob(KnobRef::write(&parameter)),
            ear: lead.ear()?,
            is_on: lead.is_on,
        })
    });
    motions.chain(leads)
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
    /// Движения и связи этого клипа, которые слушают звук: выключенные тоже.
    ears: Vec<EarTold>,
}

#[derive(Serialize, JsonSchema)]
struct EarTold {
    #[serde(flatten)]
    by: Listener,
    is_on: bool,
    /// Почему ничего не слышно. Пусто — слышно.
    trouble: Option<DeafBecause>,
    /// Отклик от 0 до 1 в начале каждой равной части клипа: по нему клип и движется.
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
    let ears = ears_of(clip).map(|listening| ear_told(frozen, clip, listening, parts));
    Ok(HeardTold {
        clip: id.name(),
        ears: ears.collect(),
    })
}

fn ear_told(frozen: &Frozen, clip: &Clip, listening: Listening<'_>, parts: u16) -> EarTold {
    let Listening { by, ear, is_on } = listening;
    let length = clip.duration();
    let heard = frozen.knowledge.heard();
    let at = |part: u16| Time::from_ticks(length.ticks() / i64::from(parts) * i64::from(part));
    EarTold {
        by,
        is_on,
        trouble: ear
            .trouble(length, |sound| heard.knows(sound))
            .map(DeafBecause::from),
        levels: (0..parts).map(|part| ear.level_at(at(part), 0)).collect(),
    }
}

/// Порт этих чтений. Своего состояния у него нет.
#[derive(Default)]
pub struct Findings {
    /// Что известно об эффектах, которых программа не знает сама.
    effects: KnownEffects,
}

impl Findings {
    pub const fn beside(effects: KnownEffects) -> Self {
        Self { effects }
    }
}

impl Readings for Findings {
    fn list(&self) -> Vec<Capability> {
        vec![
            described::<Nothing, ProblemsTold>(
                PROBLEMS,
                "Что в проекте не в порядке: пропавшие файлы и шрифты, диаграммы без чисел, формулы с ошибкой, эффекты, которых нет или которые не прошли пробу, пути и маски от прежнего видео, связи, которым нечего \
                 слушать или не за кем следовать, клипы, которые держатся друг за друга по кругу. Пусто — всё в порядке.",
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
                told(&problems(&asked.frozen, &self.effects, asked.content)?)?
            }
            HEARD => told(&heard_by(&asked.frozen, input::read(asked.input)?)?)?,
            other => {
                return Err(Refusal::new(RefusalCode::UnknownOperation).with("got", other));
            }
        };
        Ok(Reading { items, next: None })
    }
}
