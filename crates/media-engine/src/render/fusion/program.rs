//! Склейка эффектов в один шейдер и раскладка их ручек по буферу.
use super::{
    guard,
    shader::EffectShader,
    source::{EffectSource, Input, Reads, Signature},
    table::{Table, TableKind},
};
use crate::render::{
    colour::Space,
    machine::memory::{Access, Remembered, Slot, moment},
};
use color::Tone;
use effect_catalog::Effect;
use gpu::{Blend, Gpu, GpuError, ParameterKind, Pipeline, PipelineSpec, ShaderFault, Topology};
use std::{fmt::Write as _, sync::Arc};

/// Значение ручки: число, несколько сразу (цвет, направление) или таблица.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::render) enum Value {
    One(f32),
    Two([f32; 2]),
    Three([f32; 3]),
    Four([f32; 4]),
    Table(Table),
}

impl Value {
    pub(in crate::render) fn shape(&self) -> Shape {
        match self {
            Self::Table(table) => Shape::Table(table.kind),
            _ => Shape::Numbers(self.numbers().len() as u32),
        }
    }

    /// У таблицы чисел в самом поле нет: туда встанет место её начала.
    pub(in crate::render) fn numbers(&self) -> &[f32] {
        match self {
            Self::One(number) => std::slice::from_ref(number),
            Self::Two(numbers) => numbers,
            Self::Three(numbers) => numbers,
            Self::Four(numbers) => numbers,
            Self::Table(_) => &[],
        }
    }
}

/// Чем занято поле структуры `Params`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::render) enum Shape {
    /// Столько чисел.
    Numbers(u32),
    Table(TableKind),
}

impl Shape {
    /// Вид поля по его типу в шейдере.
    pub(in crate::render) fn of_type(name: &str) -> Option<Self> {
        let all = [TableKind::Curve, TableKind::Gradient, TableKind::Grid];
        Some(match name {
            "f32" => Self::Numbers(1),
            "vec2f" | "vec2<f32>" => Self::Numbers(2),
            "vec3f" | "vec3<f32>" => Self::Numbers(3),
            "vec4f" | "vec4<f32>" => Self::Numbers(4),
            _ => Self::Table(all.into_iter().find(|kind| kind.type_name() == name)?),
        })
    }

    /// Сколько чисел такое поле занимает: у таблицы это место её начала.
    pub(in crate::render) const fn numbers(self) -> usize {
        match self {
            Self::Numbers(count) => count as usize,
            Self::Table(_) => 1,
        }
    }
}

impl std::fmt::Display for Shape {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Numbers(1) => write!(formatter, "`f32`"),
            Self::Numbers(count) => write!(formatter, "`vec{count}f`"),
            Self::Table(kind) => write!(formatter, "`{}`", kind.type_name()),
        }
    }
}

/// Ручки по именам полей структуры `Params` в файле эффекта.
pub(in crate::render) type Parameters = Vec<(&'static str, Value)>;

/// Имя ручки и вид её значения.
pub(super) type ParameterShape = (&'static str, Shape);

pub(super) fn shapes(parameters: &Parameters) -> Vec<ParameterShape> {
    parameters
        .iter()
        .map(|(name, value)| (*name, value.shape()))
        .collect()
}

/// Одна часть будущего шейдера.
#[derive(Clone, Debug)]
pub(super) struct Part {
    pub(super) shader: EffectShader,
    pub(super) text: String,
    /// Дополнительные картинки, которые даёт рендер; у цветных — вид, в котором они хранятся.
    pub(super) inputs: Vec<Input>,
    pub(super) parameters: Vec<ParameterShape>,
    /// Эффект, память которого эта часть читает.
    pub(super) recalls: Option<Arc<Effect>>,
}

/// Всё, что нужно для сборки. Собирать можно в любом потоке.
#[derive(Clone, Debug)]
pub(super) struct Recipe {
    pub(super) common: String,
    /// Вид цвета картинки, над которой работает цепочка. `None` — картинку даёт первая часть.
    pub(super) start: Option<Space>,
    pub(super) parts: Vec<Part>,
    /// Вид цвета результата. `None` — какой останется после последней части.
    pub(super) end: Option<Space>,
}

/// Готовый шейдер цепочки.
#[derive(Clone)]
pub(in crate::render) struct Program {
    pub(super) pipeline: Pipeline,
    /// Вид цвета результата.
    pub(super) space: Space,
    /// Номер первого числа каждой ручки в буфере, по эффектам.
    places: Vec<Vec<usize>>,
    /// Память инструмента, которую проход читает. `None` — он обходится без неё.
    pub(super) slots: Option<Vec<Slot>>,
}

/// Чисел в начале буфера, которые нужны любой цепочке: расстояние до соседнего пикселя, показ
/// света на экране, время эффекта и ход перехода.
const COMMON_NUMBERS: usize = 8;
/// Сколько это полей вместе с таблицами в конце буфера.
const COMMON_FIELDS: usize = 8;
/// Буфер с моментом расчёта у прохода, который читает память.
const MOMENT: &str = "moment_rows";
/// Чисел в строке таблицы.
const ROW: usize = 4;

/// Собранный текст шейдера.
struct Assembled {
    wgsl: String,
    /// Строка, с которой начинаются тексты эффектов.
    modules_at: u32,
    space: Space,
    slots: Option<Vec<Slot>>,
}

/// Текст шейдера, который дописывается часть за частью.
#[derive(Default)]
struct Draft {
    modules: String,
    fields: String,
    calls: String,
    /// Сколько картинок уже занято.
    textures: usize,
    /// Вид цвета в переменной `color`. `None` — в ней ещё ничего нет.
    space: Option<Space>,
    recalled: Option<Remembered>,
}

impl Draft {
    fn next_picture(&mut self) -> String {
        let name = format!("picture_{}", self.textures);
        self.textures += 1;
        name
    }

    /// Дописывает вызов одного эффекта и переводы цвета вокруг него.
    fn add(&mut self, index: usize, part: &Part) -> Result<(), String> {
        let source = EffectSource::parse(&part.text)?;
        let signature = source.signature();
        let mut arguments = Vec::new();
        let mut expected = signature.inputs.clone();
        let function = match signature.reads {
            Reads::Pixel => {
                let space = self.space.ok_or("цепочку может начать только area")?;
                arguments.push(space.convert(signature.takes.unwrap_or(space), "color"));
                "pixel"
            }
            Reads::Area => {
                if index > 0 {
                    return Err("эффект по соседям может стоять только первым".into());
                }
                match self.space {
                    // Источник рисует свои картинки, и первая из них тоже его.
                    None => expected.insert(0, Input::Data),
                    Some(space) if signature.takes.is_none_or(|wanted| wanted == space) => {
                        arguments.push("picture_0".to_owned());
                    }
                    Some(space) => {
                        return Err(format!(
                            "картинка пришла в виде {space:?}, а нужна в другом"
                        ));
                    }
                }
                "area"
            }
        };
        if expected.len() != part.inputs.len() {
            return Err(format!(
                "эффект ждёт картинок: {}, а рендер даёт {}",
                expected.len(),
                part.inputs.len()
            ));
        }
        for (wanted, given) in expected.into_iter().zip(&part.inputs) {
            let picture = self.next_picture();
            arguments.push(match (wanted, *given) {
                (Input::Data, Input::Data) => picture,
                (Input::Colour(wanted), Input::Colour(stored)) => {
                    stored.convert(wanted, &format!("look({picture}, at.uv)"))
                }
                (Input::Picture(wanted), Input::Colour(stored)) if wanted == stored => picture,
                (Input::Picture(wanted), Input::Colour(stored)) => {
                    return Err(format!(
                        "картинка пришла в виде {stored:?}, а нужна {wanted:?}"
                    ));
                }
                // Рендер подаёт готовые картинки, а как их читать, решает шейдер.
                (_, Input::Picture(_)) => {
                    return Err("вид входа со стороны рендера неизвестен".into());
                }
                (Input::Colour(_) | Input::Picture(_), Input::Data) => {
                    return Err("вместо цвета рендер даёт таблицу или маску".into());
                }
                (Input::Data, Input::Colour(_)) => {
                    return Err("цветную картинку эффект обязан принять с видом цвета".into());
                }
            });
        }
        arguments.push("at".to_owned());
        if signature.takes_now {
            if self.recalled.is_none() {
                return Err("`Now` is known only to an effect with `[[memory]]`".into());
            }
            arguments.push("now".to_owned());
        }
        // Запись в строку не бывает неудачной.
        if source.has_parameters() {
            let _ = writeln!(self.fields, "    step_{index}: m{index}_Params,");
            arguments.push(format!("program.step_{index}"));
        }
        let _ = writeln!(
            self.calls,
            "    color = m{index}_{function}({});",
            arguments.join(", ")
        );
        let given = self.recalled.as_ref().map_or(&[][..], |own| &own.names);
        self.modules += &source.text().with_prefix(&prefix(index), given);
        self.modules.push('\n');
        self.space = signature.gives.or(self.space);
        Ok(())
    }
}

/// Чего ждёт шейдер каталога; выяснено до видеокарты.
#[derive(Clone, Debug)]
pub(in crate::render) struct Contract {
    pub(in crate::render) signature: Signature,
    /// Поля структуры `Params` и что в них лежит.
    pub(in crate::render) fields: Vec<(String, Shape)>,
}

/// Переменные одной точки живут в памяти видеокарты сразу у многих тысяч точек.
const MAX_LOCAL_BYTES: u64 = 64 * 1024;

/// Собирает эффект один, как это сделает цепочка, и проверяет получившийся текст целиком.
pub(super) fn check(
    shader: EffectShader,
    text: String,
    common: String,
    recalls: Option<Arc<Effect>>,
) -> gpu::Result<Contract> {
    let label = shader.label().to_owned();
    let refusal = |reason: String| GpuError::Shader {
        label: label.clone(),
        fault: reason.into(),
    };
    let source = EffectSource::parse(&text).map_err(refusal)?;
    let signature = source.signature().clone();
    let recipe = Recipe {
        common,
        // Вид цвета перед эффектом заранее неизвестен; перевод из любого рендер вставит сам.
        start: Some(signature.takes.unwrap_or(Space::Light)),
        parts: vec![Part {
            shader,
            inputs: signature
                .inputs
                .iter()
                .map(|input| input.stored())
                .collect(),
            parameters: Vec::new(),
            text,
            recalls,
        }],
        end: None,
    };
    let assembled = recipe.assemble()?;
    let lines = recipe.parts.iter().map(|part| part.text.lines().count());
    let own_lines = lines.sum::<usize>() as u32;
    let facts = gpu::check_shader(&label, &assembled.wgsl).map_err(|error| match error {
        GpuError::Shader { label, fault } => GpuError::Shader {
            label,
            fault: in_own_lines(fault, assembled.modules_at, own_lines),
        },
        other => other,
    })?;
    if facts.local_bytes > MAX_LOCAL_BYTES {
        return Err(refusal(format!(
            "variables take {} bytes per pixel, the limit is {MAX_LOCAL_BYTES}",
            facts.local_bytes
        )));
    }
    let mut fields = Vec::new();
    for field in facts.interface.parameters {
        let Some(name) = field.name.strip_prefix("step_0.") else {
            continue;
        };
        let known = match (name.split_once('.'), field.kind) {
            (None, ParameterKind::Float(count)) => Some((name, Shape::Numbers(count))),
            // Единственное поле структуры `Curve`, `Gradient` или `Grid`.
            (Some((name, inner)), ParameterKind::Float(1)) => {
                TableKind::of_field(inner).map(|kind| (name, Shape::Table(kind)))
            }
            _ => None,
        };
        let Some((name, shape)) = known else {
            return Err(refusal(format!(
                "`Params` field `{name}` must be `f32`, a vector of them, `Curve`, `Gradient` or `Grid`"
            )));
        };
        fields.push((name.to_owned(), shape));
    }
    Ok(Contract { signature, fields })
}

/// Переводит место ошибки из склеенного текста в файл эффекта и убирает приставки имён.
pub(in crate::render) fn in_own_lines(fault: ShaderFault, start: u32, length: u32) -> ShaderFault {
    let own = |line: u32| line.checked_sub(start).filter(|line| *line < length);
    ShaderFault {
        summary: fault.summary.replace(&prefix(0), ""),
        line: fault.line.and_then(own).map(|line| line + 1),
        report: fault.report,
    }
}

/// Приставка к именам эффекта, который стоит в цепочке под номером `index`.
fn prefix(index: usize) -> String {
    format!("m{index}_")
}

impl Recipe {
    pub(super) fn label(&self) -> String {
        if self.parts.is_empty() {
            return "colour conversion".to_owned();
        }
        let files: Vec<_> = self.parts.iter().map(|part| part.shader.label()).collect();
        files.join(" + ")
    }

    fn error(&self, reason: impl std::fmt::Display) -> GpuError {
        GpuError::Shader {
            label: self.label(),
            fault: reason.to_string().into(),
        }
    }

    pub(super) fn compile(&self, gpu: &Gpu) -> gpu::Result<Program> {
        let Assembled {
            wgsl, space, slots, ..
        } = self.assemble()?;
        let pipeline = gpu.create_pipeline(&PipelineSpec {
            label: &self.label(),
            wgsl: &wgsl,
            vertex_entry: "fullscreen",
            fragment_entry: "chain",
            vertices: None,
            topology: Topology::TriangleStrip,
            blend: Blend::Replace,
            target: crate::render::passes::WORKING_FORMAT,
        })?;
        let buffers = slots.as_ref().map_or(0, |slots| slots.len() + 1);
        let places = self.places(&pipeline, buffers)?;
        Ok(Program {
            pipeline,
            space,
            places,
            slots,
        })
    }

    /// Порядок текстур: картинка цепочки, если она есть, затем картинки каждого эффекта.
    fn assemble(&self) -> gpu::Result<Assembled> {
        let mut draft = Draft {
            space: self.start,
            ..Draft::default()
        };
        if self.start.is_some() {
            let picture = draft.next_picture();
            let reads_itself = self.parts.first().is_some_and(|part| {
                EffectSource::parse(&part.text)
                    .is_ok_and(|source| source.signature().reads == Reads::Area)
            });
            if !reads_itself {
                draft.calls = format!("    color = look({picture}, at.uv);\n");
            }
        }
        draft.recalled = self.recalled(draft.textures);
        for (index, part) in self.parts.iter().enumerate() {
            draft
                .add(index, part)
                .map_err(|reason| self.error(format!("{}: {reason}", part.shader.label())))?;
        }
        let left = draft
            .space
            .ok_or_else(|| self.error("неизвестно, в каком виде цвет результата"))?;
        let space = self.end.unwrap_or(left);
        let result = left.convert(space, "color");
        let mut wgsl = self.common.clone();
        wgsl += &guard::prologue();
        for index in 0..draft.textures {
            let _ = writeln!(
                wgsl,
                "@group(0) @binding({index}) var picture_{index}: texture_2d<f32>;"
            );
        }
        let Draft {
            modules,
            fields,
            calls,
            textures,
            recalled,
            ..
        } = draft;
        let _ = write!(
            wgsl,
            "@group(0) @binding({textures}) var linear_sampler: sampler;
struct Program {{
    texel: vec2f,
    tone: Tone,
    time: f32,
    loop_budget: f32,
    progress: f32,
{fields}    tables: array<vec4f>,
}}
@group(0) @binding({}) var<storage, read> program: Program;
",
            textures + 1,
        );
        let mut prepared = String::new();
        if let Some(own) = &recalled {
            let _ = write!(
                wgsl,
                "@group(0) @binding({}) var<storage, read> {MOMENT}: array<vec4f>;\n{}{}",
                textures + 2,
                moment(MOMENT),
                own.text
            );
            prepared = format!("{}\n    let now = moment_at(0u, 0u);", own.sizes);
        }
        let modules_at = wgsl.matches('\n').count() as u32 + 1;
        let _ = write!(
            wgsl,
            "{modules}
@fragment
fn chain(input: Fragment) -> @location(0) vec4f {{
    {}
    {prepared}
    let at = Place(input.uv, program.texel, program.tone, program.time, program.progress);
    var color: vec4f;
{calls}    return {result};
}}
",
            guard::refill("program.loop_budget"),
        );
        Ok(Assembled {
            wgsl,
            modules_at,
            space,
            slots: recalled.map(|own| own.slots),
        })
    }

    /// Память, которую читает единственная часть цепочки. `textures` — сколько картинок занято до неё: буферы памяти идут
    /// после всех картинок, способа чтения, ручек и момента.
    fn recalled(&self, textures: usize) -> Option<Remembered> {
        let [part] = self.parts.as_slice() else {
            return None;
        };
        let machine = part.recalls.as_ref()?.machine()?;
        // Негодный текст откажется собираться и сам назовёт причину.
        let source = EffectSource::parse(&part.text).ok()?;
        let first = textures + part.inputs.len() + 3;
        Some(Remembered::new(
            machine,
            source.text(),
            (&prefix(0), first),
            (MOMENT, "0u"),
            Access::Draws,
        ))
    }

    /// Сверяет ручки, которые передаёт рендер, с теми, что ждёт шейдер.
    fn places(&self, pipeline: &Pipeline, buffers: usize) -> gpu::Result<Vec<Vec<usize>>> {
        let expected = &pipeline.interface().parameters;
        let given: usize = self.parts.iter().map(|part| part.parameters.len()).sum();
        let mut places = Vec::new();
        for (index, part) in self.parts.iter().enumerate() {
            let find = |(name, shape): &ParameterShape| {
                let (field_name, numbers) = match shape {
                    Shape::Numbers(count) => (format!("step_{index}.{name}"), *count),
                    // Место начала таблицы — одно число.
                    Shape::Table(kind) => (format!("step_{index}.{name}.{}", kind.field()), 1),
                };
                expected
                    .iter()
                    .find(|field| field.name == field_name)
                    .filter(|field| field.kind == ParameterKind::Float(numbers))
                    .map(|field| field.offset as usize / size_of::<f32>())
                    .ok_or_else(|| {
                        self.error(format!(
                            "{}: в Params нет ручки {name} вида {shape}",
                            part.shader.label()
                        ))
                    })
            };
            places.push(
                part.parameters
                    .iter()
                    .map(find)
                    .collect::<gpu::Result<_>>()?,
            );
        }
        // Рисование эффекта таких буферов не даёт: без отказа здесь пропал бы весь кадр, а не один эффект.
        if pipeline.interface().buffers as usize != buffers {
            return Err(self.error("эффект объявил свой буфер, а данные в него никто не положит"));
        }
        // Все переданные ручки нашлись, поэтому расхождение в числе — это лишнее поле шейдера.
        if expected.len() != given + COMMON_FIELDS {
            return Err(self.error("в Params есть ручка, которой никто не управляет"));
        }
        Ok(places)
    }
}

/// Когда рисуется проход.
#[derive(Clone, Copy, Debug)]
pub(super) struct Clock {
    /// Секунды от начала клипа или перехода.
    pub(super) time: f32,
    /// Доля пройденного пути перехода.
    pub(super) progress: f32,
}

impl Program {
    /// Байты буфера параметров. `values` — ручки эффектов в порядке сборки, той же формы,
    /// что была при сборке.
    pub(super) fn pack<'a>(
        &self,
        texel: [f32; 2],
        tone: Tone,
        clock: Clock,
        values: impl IntoIterator<Item = &'a Parameters>,
    ) -> Vec<u8> {
        // В размер входит одна строка таблиц: список в буфере не бывает пустым.
        let size = self.pipeline.interface().parameter_bytes as usize / size_of::<f32>();
        let mut buffer = vec![0.0f32; size];
        let mut tables: Vec<[f32; ROW]> = Vec::new();
        // Эти поля объявлены первыми.
        let common = [
            texel[0],
            texel[1],
            tone.peak() as f32,
            tone.luminance_share() as f32,
            f32::from(u8::from(tone.is_film())),
            clock.time,
            f32::from(guard::LOOP_BUDGET),
            clock.progress,
        ];
        buffer[..COMMON_NUMBERS].copy_from_slice(&common);
        for (places, parameters) in self.places.iter().zip(values) {
            for (place, (_, value)) in places.iter().zip(parameters) {
                if let Value::Table(table) = value {
                    // Номера строк невелики, и дробное число хранит их точно.
                    buffer[*place] = tables.len() as f32;
                    tables.extend_from_slice(&table.rows);
                } else {
                    let numbers = value.numbers();
                    buffer[*place..*place + numbers.len()].copy_from_slice(numbers);
                }
            }
        }
        if !tables.is_empty() {
            buffer.truncate(size - ROW);
            buffer.extend_from_slice(tables.as_flattened());
        }
        bytemuck::cast_slice(&buffer).to_vec()
    }
}
