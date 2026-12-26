//! Эффект каталога на цепочке: значения ручек становятся числами шейдера, а проходы — шагами.
//!
//! Рендер не знает ни одного такого эффекта в лицо. Всё, что ему нужно, сказано в описании и в
//! самом шейдере, поэтому встроенный эффект рисуется тем же путём, что и написанный вчера.
use super::{
    colour::Picture,
    fusion::{Chain, Contract, Input, Parameters, Shape, Step, Value, converted},
    machine::{MachineStore, Standing},
    passes::{Passes, TRANSPARENT, canvas as canvas_of},
    tables,
};
use crate::{
    effect_cost::EffectCost,
    error::{EngineError, Result},
    timeline::PixelSize,
};
use effect_catalog::{Canvas, Effect, Pass, PassPicture, Settings, Stage, built_in};
use gpu::{Draw, EmbeddedShader, GpuError, Graph, Load, Sampler};
use property::{ColorKnob, Id, Knob, KnobKind, KnobValue, Opacity, Unit};
use std::{collections::HashMap, num::NonZeroU32, sync::Arc};

const SHRINK: EmbeddedShader = EmbeddedShader {
    file: "effects/shrink.wgsl",
    text: include_str!("shaders/effects/shrink.wgsl"),
};

/// Радиус, который на глаз ничего не меняет.
const VISIBLE_RADIUS: f64 = 0.25;

/// Картинка, на которую кладут эффект.
#[derive(Clone, Copy)]
pub(super) struct Subject {
    /// Какой она была до эффекта. `None` — вызывающий её не готовил.
    pub(super) original: Option<Picture>,
    /// Приходящий клип, если эффект — переход.
    pub(super) incoming: Option<Picture>,
    /// Сколько её пикселей приходится на пиксель проекта.
    pub(super) pixels_per_unit: f64,
}

/// Расчёт эффекта с памятью. У остальных его нет.
pub(super) struct Recall<'a> {
    pub(super) store: &'a mut MachineStore,
    pub(super) standing: Arc<Standing>,
}

/// Нужна ли какому-нибудь проходу картинка до эффекта.
pub(super) fn needs_original(settings: &Settings) -> bool {
    let mut passes = running(settings);
    let original = PassPicture::Original;
    passes.any(|pass| pass.over() == Some(original) || pass.pictures().contains(&original))
}

fn running(settings: &Settings) -> impl Iterator<Item = &Pass> {
    let passes = settings.effect().passes().iter();
    passes.filter(|pass| settings.runs(pass))
}

/// Добавляет в цепочку все проходы эффекта. Негодный эффект выпадает целиком: половина проходов
/// показала бы то, чего автор не задумывал.
pub(super) fn push(
    chain: &mut Chain,
    passes: &mut Passes,
    graph: &mut Graph,
    (settings, cost): (&Settings, EffectCost),
    subject: Subject,
    mut recall: Option<Recall<'_>>,
) -> Result<()> {
    if settings.effect().machine().is_some() && recall.is_none() {
        chain.fail(EngineError::Gpu(
            "эффекту с памятью не подали расчёт".into(),
        ));
        return Ok(());
    }
    let planned: Result<Vec<_>> = running(settings)
        .map(|pass| {
            plan(
                passes,
                settings,
                pass,
                chain.size(),
                subject.pixels_per_unit,
            )
        })
        .collect();
    let planned = match planned {
        Ok(planned) => planned,
        Err(error) => {
            chain.fail(error);
            return Ok(());
        }
    };
    let mut named: HashMap<Id, Picture> = HashMap::new();
    let picture_of = |picture: PassPicture, named: &HashMap<Id, Picture>| {
        let found = match picture {
            PassPicture::Original => subject.original,
            PassPicture::Incoming => subject.incoming,
            PassPicture::Pass(id) => named.get(&id).copied(),
        };
        // Описание проверено: названный проход стоит выше.
        found.ok_or_else(|| EngineError::Gpu("проходу не подали картинку".into()))
    };
    for pass in settings.effect().passes() {
        // Пропущенный проход тоже переводит цепочку на другую картинку: он отдаёт то, что взял.
        if let Some(over) = pass.over() {
            chain.start_over(graph, picture_of(over, &named)?);
        }
        if let (Stage::Quads { over }, Some(recall)) = (pass.stage(), &mut recall) {
            let Some(id) = pass.id() else { continue };
            let plan = planned.iter().find(|plan| std::ptr::eq(plan.pass, pass));
            // Пропущенный проход прямоугольников не ставит: его картинка пуста.
            let Some(plan) = plan else {
                let empty = canvas_of(graph, chain.size());
                graph.clear(empty, TRANSPARENT);
                named.insert(id, Picture::on_screen(empty));
                continue;
            };
            let mut pictures = Vec::new();
            for picture in pass.pictures() {
                pictures.push(picture_of(*picture, &named)?);
            }
            let target = (&mut *passes, &mut *graph);
            match quads(target, recall, (settings, cost, over), plan, &pictures) {
                Ok(picture) => {
                    let tone = chain.tone();
                    named.insert(id, Picture { tone, ..picture });
                }
                Err(error) => {
                    chain.fail(error);
                    return Ok(());
                }
            }
            continue;
        }
        if let Some(plan) = planned.iter().find(|plan| std::ptr::eq(plan.pass, pass)) {
            shrink_to(chain, passes, graph, plan.size)?;
            let mut step = Step::new(
                settings.effect().id().as_str(),
                pass.shader().clone(),
                plan.parameters.clone(),
            )
            .sized(plan.size)
            .costing(cost);
            if let Some(recall) = &recall {
                step = step.recalling(Arc::clone(&recall.standing));
            }
            for picture in pass.pictures() {
                step = step.with_picture(picture_of(*picture, &named)?);
            }
            chain.push(passes, graph, step)?;
        }
        // Пропущенный проход ничего не изменил: его результат — то, что было до него.
        let is_awaited = |id: Id| {
            let asked = PassPicture::Pass(id);
            let mut plans = planned.iter();
            let is_input = plans.any(|plan| plan.pass.pictures().contains(&asked));
            is_input
                || settings
                    .effect()
                    .passes()
                    .iter()
                    .any(|pass| pass.over() == Some(asked))
        };
        if let Some(id) = pass.id().filter(|id| is_awaited(*id)) {
            named.insert(id, chain.settle(passes, graph)?);
        }
    }
    Ok(())
}

/// Проход, готовый встать в цепочку.
struct Plan<'a> {
    pass: &'a Pass,
    size: PixelSize,
    parameters: Parameters,
}

fn plan<'a>(
    passes: &mut Passes,
    settings: &Settings,
    pass: &'a Pass,
    full: PixelSize,
    pixels_per_unit: f64,
) -> Result<Plan<'a>> {
    let (size, pixels_per_unit) = canvas(settings, pass, full, pixels_per_unit);
    if matches!(pass.stage(), Stage::Quads { .. }) {
        // Свои ручки прямоугольники разбирают сами: у них другие главные функции.
        return Ok(Plan {
            pass,
            size,
            parameters: Parameters::new(),
        });
    }
    let effect = settings.effect();
    let contract = passes.contract(pass.shader(), effect.machine().map(|_| effect))?;
    let refusal = |reason: String| GpuError::Shader {
        label: pass.shader().label().to_owned(),
        fault: reason.into(),
    };
    check_pictures(&contract, pass).map_err(refusal)?;
    let fixed = |field: &str| pass.value(field).cloned();
    let parameters = parameters(settings, fixed, &contract.fields, pixels_per_unit);
    Ok(Plan {
        pass,
        size,
        parameters: parameters.map_err(refusal)?,
    })
}

/// Рисует по прямоугольнику на каждое место памяти: сами по себе, на прозрачном холсте.
fn quads(
    (passes, graph): (&mut Passes, &mut Graph),
    recall: &mut Recall<'_>,
    (settings, cost, over): (&Settings, EffectCost, Id),
    plan: &Plan<'_>,
    pictures: &[Picture],
) -> Result<Picture> {
    let effect: &Effect = settings.effect();
    let shader = plan.pass.shader();
    let place = effect.machine().and_then(|own| own.place_of(over));
    let place = place.ok_or_else(|| EngineError::Gpu("прямоугольникам не из чего расти".into()))?;
    let program = recall.store.quads(passes, effect, (shader, place))?;
    let refusal = |reason: String| GpuError::Shader {
        label: shader.label().to_owned(),
        fault: reason.into(),
    };
    if program.pictures.len() != pictures.len() {
        return Err(refusal(format!(
            "the shader takes {} pictures, but `with` lists {}",
            program.pictures.len(),
            pictures.len()
        ))
        .into());
    }
    let mut inputs = Vec::new();
    for (picture, space) in pictures.iter().zip(&program.pictures) {
        inputs.push(converted(passes, graph, *picture, *space)?.image);
    }
    let fixed = |field: &str| plan.pass.value(field).cloned();
    let per_pixel = recall.standing.height().max(1.0).recip();
    let values = parameters(settings, fixed, program.form.fields(), per_pixel).map_err(refusal)?;
    let (rows, buffers, count) = recall.standing.quads(&program, place, &values);
    let target = canvas_of(graph, plan.size);
    graph.draw(Draw {
        label: effect.id().as_str().to_owned(),
        pipeline: program.pipeline.clone(),
        target,
        load: Load::Clear(TRANSPARENT),
        inputs,
        sampler: Sampler::LINEAR,
        parameters: rows,
        // Прямоугольник из двух треугольников.
        vertices: 6,
        copies: NonZeroU32::new(count).unwrap_or(NonZeroU32::MIN),
        buffers,
        bands: cost.bands(plan.size),
    });
    Ok(Picture {
        image: target,
        space: program.gives,
        ..Picture::on_screen(target)
    })
}

/// Значения полей `fields` в единицах шейдера. `fixed` — те, что заданы в описании, а не ручкой.
pub(super) fn parameters(
    settings: &Settings,
    fixed: impl Fn(&str) -> Option<KnobValue>,
    fields: &[(impl AsRef<str>, Shape)],
    pixels_per_unit: f64,
) -> std::result::Result<Parameters, String> {
    fields
        .iter()
        .map(|(field, wanted)| {
            let field = field.as_ref();
            let value = field_value(settings, fixed(field).as_ref(), field, pixels_per_unit)?;
            if value.shape() != *wanted {
                return Err(format!(
                    "`Params` field `{field}` is {wanted}, but its knob gives {}",
                    value.shape()
                ));
            }
            // Поле нашлось у ручки или в описании, поэтому имя у него уже постоянное.
            let name =
                Id::new(field).ok_or_else(|| format!("`{field}` is not a valid field name"))?;
            Ok((name.as_str(), value))
        })
        .collect()
}

/// Картинки, которых ждёт шейдер, должны совпасть с теми, что обещает описание.
fn check_pictures(contract: &Contract, pass: &Pass) -> std::result::Result<(), String> {
    let inputs = contract.signature.inputs();
    if inputs.contains(&Input::Data) {
        return Err("take an extra picture as a colour: `Light`, `Grade` or `Screen`".into());
    }
    if inputs.len() != pass.pictures().len() {
        return Err(format!(
            "the shader takes {} extra pictures, but `with` lists {}",
            inputs.len(),
            pass.pictures().len()
        ));
    }
    Ok(())
}

/// Размер холста прохода и сколько его пикселей приходится на пиксель проекта.
fn canvas(
    settings: &Settings,
    pass: &Pass,
    full: PixelSize,
    pixels_per_unit: f64,
) -> (PixelSize, f64) {
    match pass.canvas() {
        Canvas::Share(share) => {
            let share = f64::from(share);
            let side = |full: u32| ((f64::from(full) * share).round() as u32).max(1);
            let size = PixelSize {
                width: side(full.width),
                height: side(full.height),
            };
            (size, pixels_per_unit * share)
        }
        Canvas::Within { knob, most } => {
            let length = settings.value(knob).and_then(KnobValue::number);
            let length = f64::from(length.unwrap_or_default()) * pixels_per_unit;
            let shrink = shrink_within(length, f64::from(most));
            (shrunk(full, shrink), pixels_per_unit / f64::from(shrink))
        }
    }
}

/// Во сколько раз уменьшить холст, чтобы длина `pixels` уложилась в `most` его пикселей.
pub(super) fn shrink_within(pixels: f64, most: f64) -> u32 {
    let mut shrink = 1;
    while pixels / f64::from(shrink) > most {
        shrink *= 2;
    }
    shrink
}

pub(super) const fn shrunk(size: PixelSize, times: u32) -> PixelSize {
    PixelSize {
        width: size.width.div_ceil(times),
        height: size.height.div_ceil(times),
    }
}

/// Уменьшает картинку до `size`, усредняя её точки: одна выборка из большой картинки пропустила
/// бы мелкие детали, и они мерцали бы.
fn shrink_to(
    chain: &mut Chain,
    passes: &mut Passes,
    graph: &mut Graph,
    size: PixelSize,
) -> Result<()> {
    let times = f64::from(chain.reached_size().width) / f64::from(size.width.max(1));
    let times = times.round() as u32;
    if times < 2 {
        return Ok(());
    }
    // Одна выборка между пикселями усредняет сразу два по каждой оси.
    let taps = Value::One(times.div_ceil(2) as f32);
    let step = Step::new("Shrink", SHRINK, vec![("taps", taps)]).sized(size);
    chain.push(passes, graph, step)
}

/// Число или вектор для поля `field` структуры `Params`.
fn field_value(
    settings: &Settings,
    fixed: Option<&KnobValue>,
    field: &str,
    pixels_per_unit: f64,
) -> std::result::Result<Value, String> {
    if let Some(value) = fixed {
        return plain(value).ok_or_else(|| format!("the fixed value `{field}` is not a number"));
    }
    let unknown = || format!("`Params` has the field `{field}`, but the effect has no such knob");
    let knob = settings.effect().knob_of_field(field).ok_or_else(unknown)?;
    let value = settings.value(knob.id()).ok_or_else(unknown)?;
    knob_numbers(knob, value, pixels_per_unit)
        .ok_or_else(|| format!("the value of the knob `{field}` has a wrong type"))
}

/// Значение ручки в единицах шейдера: доли вместо процентов, радианы вместо градусов, пиксели
/// его холста вместо пикселей проекта.
fn knob_numbers(knob: &Knob, value: &KnobValue, pixels_per_unit: f64) -> Option<Value> {
    match (knob.kind(), value) {
        (KnobKind::Number(number), KnobValue::Number(value)) => {
            Some(Value::One(match number.unit() {
                Unit::Percent => value / 100.0,
                Unit::Pixels => (f64::from(*value) * pixels_per_unit) as f32,
                Unit::Degrees => value.to_radians(),
                Unit::Plain | Unit::Seconds | Unit::Decibels | Unit::Hertz | Unit::Ratio => *value,
            }))
        }
        (KnobKind::Flag { .. }, KnobValue::Flag(flag)) => {
            Some(Value::One(f32::from(u8::from(*flag))))
        }
        (KnobKind::Choice(choice), KnobValue::Choice(id)) => {
            let mut options = choice.options().iter();
            let number = options.position(|option| option.id == *id)?;
            Some(Value::One(number as f32))
        }
        (KnobKind::Color(knob), KnobValue::Color(color)) => Some(shader_color(*knob, *color)),
        (
            KnobKind::Vector(_) | KnobKind::Wheel(_) | KnobKind::Tones(_) | KnobKind::Range(_),
            value,
        ) => plain(value),
        (KnobKind::Curve(_), KnobValue::Curve(curve)) => {
            Some(Value::Table(tables::of_curve(curve)))
        }
        (KnobKind::Gradient(knob), KnobValue::Gradient(gradient)) => {
            Some(Value::Table(tables::of_gradient(gradient, knob.space())))
        }
        (KnobKind::Grid(_) | KnobKind::Warper(_), KnobValue::Grid(grid)) => {
            Some(Value::Table(tables::of_grid(grid)))
        }
        _ => None,
    }
}

/// Цвет в виде, который назван в описании.
fn shader_color(knob: ColorKnob, color: [f32; 4]) -> Value {
    let [red, green, blue, alpha] = tables::in_space(knob.space(), color);
    match knob.opacity() {
        Opacity::Solid => Value::Three([red, green, blue]),
        Opacity::Adjustable => Value::Four([red, green, blue, alpha]),
    }
}

const fn plain(value: &KnobValue) -> Option<Value> {
    match value {
        KnobValue::Number(number) => Some(Value::One(*number)),
        KnobValue::Vector2(numbers) => Some(Value::Two(*numbers)),
        KnobValue::Vector3(numbers) => Some(Value::Three(*numbers)),
        KnobValue::Vector4(numbers) => Some(Value::Four(*numbers)),
        KnobValue::Flag(_)
        | KnobValue::Choice(_)
        | KnobValue::Color(_)
        | KnobValue::Curve(_)
        | KnobValue::Gradient(_)
        | KnobValue::Grid(_)
        | KnobValue::Form(_) => None,
    }
}

/// Размытие, которое нужно самому рендеру для теней титров. Радиус — в пикселях
/// картинки.
pub(super) fn blur(
    chain: &mut Chain,
    passes: &mut Passes,
    graph: &mut Graph,
    radius: f64,
) -> Result<()> {
    if radius < VISIBLE_RADIUS {
        return Ok(());
    }
    let settings = Settings::new(Arc::clone(built_in::gaussian_blur()));
    let knob = Id::new("radius");
    let tuned = knob.and_then(|knob| settings.with_value(knob, &KnobValue::Number(radius as f32)));
    let settings =
        tuned.ok_or_else(|| EngineError::Gpu("у встроенного размытия нет радиуса".into()))?;
    let subject = Subject {
        original: None,
        incoming: None,
        pixels_per_unit: 1.0,
    };
    push(
        chain,
        passes,
        graph,
        (&settings, EffectCost::BUILT_IN),
        subject,
        None,
    )
}
