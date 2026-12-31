//! Эффекты клипа по порядку: каждый со своей маской и силой, затем экспозиция самого клипа.
//! Собственные шаги рендера — файлы `shaders/effects`, остальное рисует `catalog`.
use super::{
    catalog::{self, Recall, Subject},
    colour::{Picture, Space},
    colour_path::ColourStep,
    fusion::{Chain, Parameters, Step, Value},
    geometry::MaskSpace,
    layers::blend_number,
    lut::LutCache,
    machine::{MachineStore, Need, Standing},
    mask::{self, MaskCache},
    object_mask::Objects,
    passes::Passes,
    waves::rippled,
};
use crate::{
    effect_cost::EffectCost,
    error::Result,
    timeline::{BlendMode, Mask, MaskedEffect, Past, VideoEffect},
};
use ::color::{Curve, Lut, LutInput, Profile, WORKING, conversion};
use effect_catalog::Settings;
use gpu::{EmbeddedShader, Graph, Image};
use std::sync::Arc;

/// Файл эффекта: имя нужно для правки на ходу, текст вшит в программу.
macro_rules! effect_file {
    ($name:literal) => {
        EmbeddedShader {
            file: concat!("effects/", $name, ".wgsl"),
            text: include_str!(concat!("shaders/effects/", $name, ".wgsl")),
        }
    };
}

const LUT: EmbeddedShader = effect_file!("lut");
const LUT_LOG: EmbeddedShader = effect_file!("lut_log");
const STRENGTH: EmbeddedShader = effect_file!("strength");
const STRENGTH_MASKED: EmbeddedShader = effect_file!("strength_masked");
const MIXED: EmbeddedShader = effect_file!("mixed");
const MASKED: EmbeddedShader = effect_file!("masked");
const TOGETHER: EmbeddedShader = effect_file!("together");
const STENCIL: EmbeddedShader = effect_file!("stencil");
const STENCIL_MASKED: EmbeddedShader = effect_file!("stencil_masked");

fn number(name: &'static str, value: f64) -> (&'static str, Value) {
    (name, Value::One(value as f32))
}

/// Чем рисуются эффекты.
pub(super) struct Tools<'a> {
    pub(super) passes: &'a mut Passes,
    pub(super) luts: &'a mut LutCache,
    pub(super) masks: &'a mut MaskCache,
    pub(super) machines: &'a mut MachineStore,
    /// Который это кадр.
    pub(super) frame: u64,
    pub(super) graph: &'a mut Graph,
}

/// Картинка, на которую ложатся эффекты.
pub(super) struct Ground {
    /// Сколько её пикселей приходится на пиксель проекта.
    pub(super) pixels_per_unit: f64,
    /// Её стороны в точках проекта: от того, насколько крупно её показывают, они не зависят.
    pub(super) sides: [f64; 2],
    pub(super) space: MaskSpace,
    /// Вырезанные предметы клипа.
    pub(super) objects: Objects,
}

/// Добавляет в цепочку эффекты по порядку.
pub(super) fn apply(
    chain: &mut Chain,
    tools: &mut Tools<'_>,
    effects: &[MaskedEffect],
    ground: &Ground,
) -> Result<()> {
    for MaskedEffect {
        effect,
        masks,
        origin,
    } in effects
    {
        chain.belong_to(*origin);
        let mix = effect.mix();
        if mix <= 0.0 {
            continue;
        }
        // Вода, до которой расчёт ещё не дошёл, картинку не меняет.
        let flow = match effect {
            VideoEffect::Ripples { waves, .. } => match waves.0.flow() {
                Some(flow) => Some(flow),
                None => continue,
            },
            _ => None,
        };
        // Правка, которая должна лечь на один предмет, без него легла бы на весь кадр.
        if ground.objects.awaits(masks) {
            continue;
        }
        let size = chain.size();
        // Маске по цвету нужна картинка перед эффектом.
        let source = if masks.iter().any(Mask::reads_picture) {
            Some(chain.settle(tools.passes, tools.graph)?)
        } else {
            None
        };
        let place = mask::Place {
            space: &ground.space,
            size,
            source,
            pixels_per_unit: ground.pixels_per_unit,
            objects: &ground.objects,
        };
        let mask = tools
            .masks
            .picture(tools.passes, tools.graph, masks, &place)?;
        if let VideoEffect::Stencil(level) = effect {
            let shader = if mask.is_some() {
                STENCIL_MASKED
            } else {
                STENCIL
            };
            let step = Step::new("Stencil", shader, vec![number("level", *level)]).with_data(mask);
            chain.push(tools.passes, tools.graph, step)?;
            continue;
        }
        // Снаружи маски и под полупрозрачным эффектом видна картинка до него.
        let is_partial = mask.is_some() || mix < 1.0;
        let original = if is_partial || needs_original(effect) {
            Some(chain.settle(tools.passes, tools.graph)?)
        } else {
            None
        };
        match effect {
            VideoEffect::Catalog {
                settings,
                cost,
                head_start,
                past,
            } => {
                chain.run_ahead(*head_start);
                let recall = match past {
                    Some(past) => recall(tools, settings, (past, *cost), ground),
                    None => Ok(None),
                };
                let recall = match recall {
                    Ok(recall) => recall,
                    // Без своего расчёта эффект не нарисовать, но картинка под ним цела.
                    Err(error) => {
                        chain.fail(error);
                        continue;
                    }
                };
                let subject = Subject {
                    original,
                    incoming: None,
                    pixels_per_unit: ground.pixels_per_unit,
                };
                let recall = recall.map(|standing| Recall {
                    store: tools.machines,
                    standing,
                });
                let what = (settings, *cost);
                catalog::push(chain, tools.passes, tools.graph, what, subject, recall)?;
            }
            VideoEffect::Lut {
                table,
                input,
                strength,
            } => match lut_step(
                (&mut *tools.luts, tools.passes.gpu(), &mut *tools.graph),
                table,
                *input,
                *strength,
            ) {
                Ok(step) => chain.push(tools.passes, tools.graph, step)?,
                Err(error) => chain.fail(error),
            },
            VideoEffect::Ripples { look, .. } => {
                let Some(flow) = &flow else { continue };
                // Блик прибавляют в шкале глаза, и яркое в кадре при этом не обрезают.
                let before = chain.settle_as(tools.passes, tools.graph, Space::Grade)?;
                let target = (&mut *tools.passes, &mut *tools.graph);
                let bent = rippled(target, (flow, look), (before, size), &ground.space)?;
                tools.passes.note(|| ColourStep::Worked {
                    label: "Ripples".to_owned(),
                    effect: *origin,
                    takes: before.space.into(),
                    gives: bent.space.into(),
                });
                chain.start_over(tools.graph, bent);
            }
            VideoEffect::SideBySide(members) => side_by_side(chain, tools, members, ground)?,
            // Уже нарисован выше: смешивать его с нетронутой картинкой не нужно.
            VideoEffect::Stencil(_) => {}
        }
        let untouched = original.filter(|before| is_partial && !chain.is_still(*before));
        if let Some(untouched) = untouched {
            let shader = if mask.is_some() { MASKED } else { MIXED };
            let step = Step::new("Effect mix", shader, vec![number("amount", mix)])
                .with_picture(untouched)
                .with_data(mask);
            chain.push(tools.passes, tools.graph, step)?;
        }
    }
    chain.belong_to(None);
    Ok(())
}

/// Доводит расчёт эффекта с памятью до показанного момента.
fn recall(
    tools: &mut Tools<'_>,
    settings: &Settings,
    (past, cost): (&Past, EffectCost),
    ground: &Ground,
) -> Result<Option<Arc<Standing>>> {
    let need = Need {
        past,
        cost,
        sides: ground.sides,
        frame: tools.frame,
    };
    tools
        .machines
        .standing(tools.passes, settings.effect(), need)
}

/// Складывает изменения, которые каждый эффект вносит в одну и ту же картинку.
fn side_by_side(
    chain: &mut Chain,
    tools: &mut Tools<'_>,
    members: &[MaskedEffect],
    ground: &Ground,
) -> Result<()> {
    let untouched = chain.settle(tools.passes, tools.graph)?;
    let mut together: Option<Picture> = None;
    for member in members {
        chain.start_over(tools.graph, untouched);
        apply(chain, tools, std::slice::from_ref(member), ground)?;
        // Эффект ничего не сделал: выключен своей силой или не собрался.
        if chain.is_still(untouched) {
            continue;
        }
        if let Some(earlier) = together {
            let step = Step::new("Side by side", TOGETHER, Vec::new())
                .with_picture(earlier)
                .with_picture(untouched);
            chain.push(tools.passes, tools.graph, step)?;
        }
        together = Some(chain.settle(tools.passes, tools.graph)?);
    }
    chain.start_over(tools.graph, together.unwrap_or(untouched));
    Ok(())
}

/// Кладёт результат слоя эффектов на нетронутый холст: `amount` 0.0 — эффектов не видно, маска
/// ограничивает место, режим решает, как смешиваются цвета.
pub(super) fn strength(
    untouched: Picture,
    mask: Option<Image>,
    amount: f64,
    mode: BlendMode,
) -> Step {
    let shader = if mask.is_some() {
        STRENGTH_MASKED
    } else {
        STRENGTH
    };
    let parameters = vec![
        number("amount", amount),
        ("mode", Value::One(blend_number(mode))),
    ];
    Step::new("Layer strength", shader, parameters)
        .with_picture(untouched)
        .with_data(mask)
}

fn needs_original(effect: &VideoEffect) -> bool {
    match effect {
        VideoEffect::Catalog { settings, .. } => catalog::needs_original(settings),
        VideoEffect::Lut { .. }
        | VideoEffect::Ripples { .. }
        | VideoEffect::SideBySide(_)
        | VideoEffect::Stencil(_) => false,
    }
}

/// Шаг таблицы цвета. Первым идёт то, где лежат её текстуры и куда их подключить.
pub(super) fn lut_step(
    (luts, gpu, graph): (&mut LutCache, &gpu::Gpu, &mut Graph),
    table: &Arc<Lut>,
    input: LutInput,
    strength: f64,
) -> Result<Step> {
    let loaded = luts.load(gpu, table)?;
    let mut parameters = loaded.parameters();
    parameters.push(number("strength", strength));
    let camera = match input {
        LutInput::Screen => None,
        LutInput::Log(profile) => log_parameters(profile),
    };
    let shader = if camera.is_some() { LUT_LOG } else { LUT };
    parameters.extend(camera.into_iter().flatten());
    let stages = [&loaded.curve, &loaded.cube].map(|stage| graph.external(stage));
    Ok(Step::new("LUT", shader, parameters).with_data(stages))
}

/// Как упаковать свет в Log камеры. `None`: у профиля другая кривая, и картинка идёт как есть.
fn log_parameters(profile: Profile) -> Option<Parameters> {
    let recording = profile.recording();
    let Curve::Log(log) = recording.curve else {
        return None;
    };
    let to_camera = conversion(WORKING, recording.primaries);
    let [red, green, blue] = to_camera.rows().map(|row| row.map(|number| number as f32));
    let light = [log.rate, log.shift, log.lift, log.decode(log.cut)];
    let shadows = [log.gain, log.offset, log.power];
    Some(vec![
        ("camera_red", Value::Three(red)),
        ("camera_green", Value::Three(green)),
        ("camera_blue", Value::Three(blue)),
        ("log_light", Value::Four(light.map(|number| number as f32))),
        (
            "log_shadows",
            Value::Three(shadows.map(|number| number as f32)),
        ),
    ])
}
