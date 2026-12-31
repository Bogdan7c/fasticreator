//! Чтение `color.path`: какие стадии прошёл цвет и почему его переводили.
//!
//! Стадии записывает рисовальщик, пока рисует этот самый кадр. Порт только называет их словами: словарь лежит в схеме ответа.
use super::{FrameTold, described as measured, told};
use crate::{
    frame_look::layers_above,
    masks::blend_mode,
    model::{
        blend::BlendMode,
        ids::{ClipId, EffectId},
        project::{Place, Project},
    },
    ports::{
        asker::Asker,
        captures::CaptureInput,
        frames::{FrameCraft, FrameInput, FrameOrder, Handing, IfLacking, Look},
        frames::{Quality, Room, frame_of, shown_color},
        input,
        workshop::Kit,
    },
};
use kernel::ReadingAsked;
use media_engine::render::{
    ColourDomain, ColourGround, ColourStage, ColourStep, Conversion, Development, Known,
    SourceColour, WrittenColour,
};
use operations::wire::{
    Around,
    ids::{ClipRef, Numbered as _},
    time::Moment,
};
use protocol::{Capability, Refusal, Right, Value};
use recorder::CapturePoint;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::atomic::AtomicBool};

pub(in crate::ports) const PATH: &str = "color.path";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PathInput {
    /// Момент монтажа.
    at: Moment,
    /// Только стадии этого клипа и слоёв коррекции над ним. Не назван — весь кадр.
    #[serde(default)]
    clip: Option<ClipRef>,
    /// В каком размере рисуют: от него зависит, пойдёт ли обычное видео через свет. Не назван — кадр проекта.
    #[serde(default)]
    within: Option<Room>,
    #[serde(default)]
    quality: Quality,
    #[serde(default)]
    if_lacking: IfLacking,
}

#[derive(Serialize, JsonSchema)]
struct PathTold {
    frame: FrameTold,
    /// Стадии в том порядке, в каком их прошёл цвет: клипы снизу вверх, у каждого — от файла до холста.
    stages: Vec<StageTold>,
}

#[derive(Serialize, JsonSchema)]
struct StageTold {
    /// Чья стадия: от внешнего составного клипа к вложенному. Пусто — это сам холст.
    clips: Vec<String>,
    #[serde(flatten)]
    step: StepTold,
    /// Вид цвета после стадии.
    gives: Domain,
    /// Какой `look` назвать, чтобы получить кадр на этой стадии: ресурсом `project.frame` или числами `color.scopes`. Нет — такой картинки
    /// отдельно не рисуют.
    look: Option<Value>,
    /// Что послать действию `diagnostics.capture`, чтобы снять эту картинку прямо из рисования. Следующий кадр, который нарисуют этой же
    /// программе, — хоть тем же `color.path` — отдаст её такой, какой её видел рисовальщик: кадр файла — светом, без границы сверху.
    /// Нет — точки захвата здесь нет.
    capture: Option<CaptureInput>,
}

/// Что сделали.
#[derive(Serialize, JsonSchema)]
#[serde(tag = "step", rename_all = "snake_case")]
enum StepTold {
    /// Прочитали кадр файла и проявили его.
    Developed {
        source: SourceTold,
        because: DevelopedBecause,
    },
    /// Картинку нарисовал сам редактор: «text», «shape», «particles», «matter», «plate» или «montage» — вложенный монтаж.
    Drawn { what: &'static str },
    /// Правка человека. У правки из нескольких проходов каждый проход назван отдельно.
    Effect {
        effect: String,
        name: String,
        takes: Domain,
    },
    /// Шаг рисовальщика: выправил дрожь, сложил кадры, почистил край маски, свёл переход.
    Pass { name: String, takes: Domain },
    /// Правка не собралась, и картинка осталась прежней.
    Failed {
        effect: Option<String>,
        name: String,
    },
    /// Перевели цвет в другой вид.
    Converted {
        from: Domain,
        because: ConvertedBecause,
    },
    /// Клип лёг на холст этим режимом смешивания.
    Laid { blend: &'static str },
    /// Готовый кадр: он и на экране, и в `project.frame`.
    Shown { primaries: String, transfer: String },
    /// Тот же кадр в файле видео.
    Written {
        matrix: &'static str,
        range: &'static str,
        primaries: String,
        transfer: String,
    },
}

/// Вид цвета между стадиями.
#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Domain {
    /// Свет без верхней границы, основные цвета BT.709: в нём складывают, размывают и меняют размер.
    Light,
    /// Тот же свет в шкале глаза: в нём работают коррекции.
    Grade,
    /// Сигнал экрана от 0 до 1, BT.709.
    Screen,
}

/// Чем файл записан и почему решили именно так.
#[derive(Serialize, JsonSchema)]
struct SourceTold {
    /// Матрица, которой яркость и цветность становятся тремя цветами: «bt601», «bt709», «bt2020», а у картинок «rgb».
    matrix: KnownTold,
    /// Коды сигнала: «limited» — 16–235, «full» — все.
    range: KnownTold,
    /// Кривая: ключ профиля съёмки.
    curve: KnownTold,
    /// Основные цвета: «bt709», «bt2020», «display_p3», «camera» — собственные цвета камеры, их называет профиль.
    primaries: KnownTold,
    /// Как свет уложат на экран: «screen» — как есть, «hdr» — со сжатием светов, «camera» — с мягким плечом.
    tone: &'static str,
}

#[derive(Serialize, JsonSchema)]
struct KnownTold {
    is: &'static str,
    because: SourceBecause,
}

/// Откуда это известно.
#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SourceBecause {
    /// Так помечен сам файл.
    FileTag,
    /// У файла нет пометки: приняли BT.709.
    #[serde(rename = "no_tag_taken_as_bt709")]
    NoTagTakenAsBt709,
    /// У файла нет пометки, а кадр мельче HD: приняли BT.601, в нём снимали старое видео.
    #[serde(rename = "no_tag_small_taken_as_bt601")]
    NoTagSmallTakenAsBt601,
    /// У файла нет пометки: приняли обычные коды видео, 16–235.
    NoTagTakenAsLimited,
    /// Пометка есть, но такой записи редактор не проявляет: прочитали как BT.709.
    #[serde(rename = "tag_unknown_taken_as_bt709")]
    TagUnknownTakenAsBt709,
    /// Пометки нет, но по виду точек ясно: снимки JPEG занимают все коды.
    PixelFormat,
    /// Материалу назначен профиль съёмки: его назвала камера или выбрал человек, и пометки файла в счёт не идут.
    Profile,
    /// Читали копию, сделанную редактором: она записана так, как редактору удобно.
    Copy,
    /// Точки уже красные, зелёные и синие: переводить нечего.
    NotNeeded,
}

/// Каким путём кадр файла проявили.
#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum DevelopedBecause {
    /// Сигнал готов для экрана, а размер один к одному: числа файла не трогают.
    Straight,
    /// Запись не та, что у экрана: PQ, HLG, Log или другие основные цвета. Идут через свет.
    RecordingDiffers,
    /// Размер меняется, а усреднять точки без потемнения можно только в свете.
    PictureIsResized,
}

/// Кому понадобился другой вид цвета.
#[derive(Clone, Copy, Serialize, JsonSchema)]
enum ConvertedBecause {
    /// Следующая стадия считает только в этом виде.
    #[serde(rename = "step_needs")]
    Step,
    /// Клип ложится на холст, а холст хранит сигнал экрана.
    #[serde(rename = "canvas_needs")]
    Canvas,
    /// Картинку складывают с другой или кладут под маску, и обе должны быть в одном виде.
    #[serde(rename = "mix_needs")]
    Mix,
}

/// Разобранная просьба.
pub(in crate::ports) struct Question {
    order: FrameOrder,
    /// Чьи стадии нужны. `None` — все.
    clips: Option<HashSet<u64>>,
    /// Какая правка какому клипу принадлежит: о других стадиях картинку попросить нельзя.
    owners: HashSet<(ClipId, EffectId)>,
}

impl Question {
    pub fn read(asked: &ReadingAsked<'_>, asker: Asker) -> Result<Self, Refusal> {
        let input: PathInput = input::read(asked.input)?;
        let frozen = &asked.frozen;
        let (names, document) = (input::no_names(), &frozen.document);
        let around = Around::new(document, &names, &frozen.knowledge);
        let clip = input.clip.map(|clip| input::field(clip, &around, "clip"));
        let clips = clip.transpose()?.map(|clip| {
            let mut clips = layers_above(document, clip);
            clips.push(clip);
            clips.into_iter().map(ClipId::value).collect()
        });
        let frame = FrameInput {
            at: input.at,
            within: input.within,
            quality: input.quality,
            if_lacking: input.if_lacking,
            look: Look::Finished,
        };
        let (_, order) = frame_of(frame, (frozen, Place::MAIN), Handing::Texture, asker)?;
        Ok(Self {
            order,
            clips,
            owners: owners_in(document),
        })
    }

    pub fn answer(
        self,
        craft: &mut FrameCraft,
        kit: &Kit,
        stop: &AtomicBool,
    ) -> Result<Value, Refusal> {
        let drawn = craft.colour_path(self.order, kit, stop)?;
        let is_asked = |stage: &&ColourStage| {
            let outer = stage.clip.first();
            // Холст, на котором сводят переход, общий: без него путь клипа был бы неполон.
            self.clips
                .as_ref()
                .is_none_or(|clips| outer.is_none_or(|outer| clips.contains(outer)))
        };
        let stages = drawn.path.0.iter().filter(is_asked);
        let mut now = Domain::Screen;
        let mut stages: Vec<_> = stages
            .map(|stage| {
                now = gives(&stage.step, now);
                StageTold {
                    clips: stage.clip.iter().map(|id| clip_name(*id)).collect(),
                    look: look_after(stage, &self.owners),
                    capture: capture_at(stage),
                    gives: now,
                    step: step_of(&stage.step),
                }
            })
            .collect();
        stages.extend(endings());
        told(&PathTold {
            frame: FrameTold::of(&drawn.about),
            stages,
        })
    }
}

/// Готовый кадр и то, как он лежит в файле.
fn endings() -> [StageTold; 2] {
    let color = shown_color();
    let written = WrittenColour::to_file();
    let own = |step, capture| StageTold {
        clips: Vec::new(),
        step,
        gives: Domain::Screen,
        look: None,
        capture,
    };
    [
        StageTold {
            look: Some(serde_json::json!({ "show": "finished" })),
            ..own(
                StepTold::Shown {
                    primaries: color.primaries.clone(),
                    transfer: color.transfer.clone(),
                },
                Some(CaptureInput::of_own_frame(CapturePoint::Frame, None)),
            )
        },
        own(
            StepTold::Written {
                matrix: written.matrix,
                range: written.range,
                primaries: color.primaries,
                transfer: color.transfer,
            },
            None,
        ),
    ]
}

fn owners_in(document: &Project) -> HashSet<(ClipId, EffectId)> {
    let clips = document.tracks().iter().flat_map(|track| track.clips());
    clips
        .flat_map(|clip| {
            let effects = clip.effects().instances().iter();
            effects.map(|effect| (clip.id(), effect.id()))
        })
        .collect()
}

fn clip_name(id: u64) -> String {
    ClipId::from_value(id).name()
}

fn effect_name(id: u64) -> String {
    EffectId::from_value(id).name()
}

/// `look`, который покажет кадр сразу после этой правки. Внутрь составного клипа с главного монтажа не заглянуть.
fn look_after(stage: &ColourStage, owners: &HashSet<(ClipId, EffectId)>) -> Option<Value> {
    let ColourStep::Worked {
        effect: Some(effect),
        ..
    } = stage.step
    else {
        return None;
    };
    let [clip] = stage.clip[..] else { return None };
    let own = (ClipId::from_value(clip), EffectId::from_value(effect));
    owners.contains(&own).then(|| {
        serde_json::json!({
            "show": "after_effect",
            "clip": clip_name(clip),
            "effect": effect_name(effect),
        })
    })
}

/// Просьба, которая снимет картинку этой стадии. Место в рисовании у записи и у снимка одно: проявка — кадр файла, а перед тем как лечь на
/// холст, клип готов.
fn capture_at(stage: &ColourStage) -> Option<CaptureInput> {
    let point = match stage.step {
        ColourStep::Developed { .. } => CapturePoint::Source,
        ColourStep::Laid { .. } => CapturePoint::Clip,
        _ => return None,
    };
    let clip = stage.clip.last().copied()?;
    Some(CaptureInput::of_own_frame(point, Some(clip)))
}

/// Вид цвета после стадии. `before` — каким он был.
fn gives(step: &ColourStep, before: Domain) -> Domain {
    match step {
        ColourStep::Developed { development, .. } => match development {
            Development::Straight => Domain::Screen,
            Development::RecordingDiffers | Development::PictureIsResized => Domain::Light,
        },
        ColourStep::Drawn { .. } | ColourStep::Laid { .. } => Domain::Screen,
        ColourStep::Worked { gives, .. } => (*gives).into(),
        ColourStep::Converted { to, .. } => (*to).into(),
        ColourStep::Failed { .. } => before,
    }
}

fn step_of(step: &ColourStep) -> StepTold {
    match step {
        ColourStep::Developed {
            source,
            development,
        } => StepTold::Developed {
            source: source.into(),
            because: (*development).into(),
        },
        ColourStep::Drawn { what } => StepTold::Drawn { what },
        ColourStep::Worked {
            label,
            effect: Some(effect),
            takes,
            ..
        } => StepTold::Effect {
            effect: effect_name(*effect),
            name: label.clone(),
            takes: (*takes).into(),
        },
        ColourStep::Worked { label, takes, .. } => StepTold::Pass {
            name: label.clone(),
            takes: (*takes).into(),
        },
        ColourStep::Failed { label, effect } => StepTold::Failed {
            effect: effect.map(effect_name),
            name: label.clone(),
        },
        ColourStep::Converted { from, because, .. } => StepTold::Converted {
            from: (*from).into(),
            because: (*because).into(),
        },
        ColourStep::Laid { blend } => StepTold::Laid {
            blend: blend_name(*blend),
        },
    }
}

/// Имя режима, каким его зовёт документ.
fn blend_name(mode: media_engine::timeline::BlendMode) -> &'static str {
    let own = BlendMode::all().find(|own| blend_mode(*own) == mode);
    own.unwrap_or_default().key()
}

impl From<ColourDomain> for Domain {
    fn from(domain: ColourDomain) -> Self {
        match domain {
            ColourDomain::Light => Self::Light,
            ColourDomain::Grade => Self::Grade,
            ColourDomain::Screen => Self::Screen,
        }
    }
}

impl From<ColourGround> for SourceBecause {
    fn from(ground: ColourGround) -> Self {
        match ground {
            ColourGround::FileTag => Self::FileTag,
            ColourGround::NoTagTakenAsBt709 => Self::NoTagTakenAsBt709,
            ColourGround::NoTagSmallTakenAsBt601 => Self::NoTagSmallTakenAsBt601,
            ColourGround::NoTagTakenAsLimited => Self::NoTagTakenAsLimited,
            ColourGround::TagUnknownTakenAsBt709 => Self::TagUnknownTakenAsBt709,
            ColourGround::PixelFormat => Self::PixelFormat,
            ColourGround::Profile => Self::Profile,
            ColourGround::Copy => Self::Copy,
            ColourGround::NotNeeded => Self::NotNeeded,
        }
    }
}

impl From<Development> for DevelopedBecause {
    fn from(development: Development) -> Self {
        match development {
            Development::Straight => Self::Straight,
            Development::RecordingDiffers => Self::RecordingDiffers,
            Development::PictureIsResized => Self::PictureIsResized,
        }
    }
}

impl From<Conversion> for ConvertedBecause {
    fn from(because: Conversion) -> Self {
        match because {
            Conversion::StepNeeds => Self::Step,
            Conversion::CanvasNeeds => Self::Canvas,
            Conversion::MixNeeds => Self::Mix,
        }
    }
}

impl From<Known> for KnownTold {
    fn from(known: Known) -> Self {
        Self {
            is: known.is,
            because: known.because.into(),
        }
    }
}

impl From<&SourceColour> for SourceTold {
    fn from(source: &SourceColour) -> Self {
        Self {
            matrix: source.matrix.into(),
            range: source.range.into(),
            curve: source.curve.into(),
            primaries: source.primaries.into(),
            tone: source.tone,
        }
    }
}

pub(super) fn described() -> Capability {
    measured::<PathInput, PathTold>(
        PATH,
        "Путь цвета кадра или одного клипа: как прочитан файл, каждая правка и каждый перевод цвета по порядку, вид цвета и причина, \
         а в конце — экран и файл. Стадии записывает сам рисовальщик, пока рисует этот кадр.",
        Right::ReadFrames,
        &super::ABOUT_FRAME,
    )
}
