//! Склейка эффектов в один шейдер и раскладка их ручек по буферу.
use super::{
    guard,
    shader::EffectShader,
    source::{EffectSource, Input, Reads, Signature},
};
use crate::render::colour::Space;
use color::Tone;
use gpu::{Blend, Gpu, GpuError, ParameterKind, Pipeline, PipelineSpec, Topology};
use std::fmt::Write as _;

/// Значение ручки: одно число или несколько сразу (цвет, направление).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::render) enum Value {
    One(f32),
    Two([f32; 2]),
    Three([f32; 3]),
    Four([f32; 4]),
}

impl Value {
    /// Сколько в значении чисел.
    pub(in crate::render) fn length(&self) -> u32 {
        self.numbers().len() as u32
    }

    fn numbers(&self) -> &[f32] {
        match self {
            Self::One(number) => std::slice::from_ref(number),
            Self::Two(numbers) => numbers,
            Self::Three(numbers) => numbers,
            Self::Four(numbers) => numbers,
        }
    }
}

/// Ручки по именам полей структуры `Params` в файле эффекта.
pub(in crate::render) type Parameters = Vec<(&'static str, Value)>;

/// Имя ручки и сколько в ней чисел.
pub(super) type ParameterShape = (&'static str, u32);

pub(super) fn shapes(parameters: &Parameters) -> Vec<ParameterShape> {
    parameters
        .iter()
        .map(|(name, value)| (*name, value.numbers().len() as u32))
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
}

/// Чисел в начале буфера, которые нужны любой цепочке: расстояние до соседнего пикселя, показ
/// света на экране и время эффекта.
const COMMON_NUMBERS: usize = 7;
/// Сколько это полей.
const COMMON_FIELDS: usize = 6;

/// Собранный текст шейдера.
struct Assembled {
    wgsl: String,
    space: Space,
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
                (Input::Colour(_), Input::Data) => {
                    return Err("вместо цвета рендер даёт таблицу или маску".into());
                }
                (Input::Data, Input::Colour(_)) => {
                    return Err("цветную картинку эффект обязан принять с видом цвета".into());
                }
            });
        }
        arguments.push("at".to_owned());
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
        self.modules += &source.with_prefix(&format!("m{index}_"));
        self.modules.push('\n');
        self.space = signature.gives.or(self.space);
        Ok(())
    }
}

/// Чего ждёт шейдер каталога; выяснено до видеокарты.
#[derive(Clone, Debug)]
pub(in crate::render) struct Contract {
    pub(in crate::render) signature: Signature,
    /// Поля структуры `Params` и сколько в них чисел.
    pub(in crate::render) fields: Vec<(String, u32)>,
}

/// Переменные одной точки живут в памяти видеокарты сразу у многих тысяч точек.
const MAX_LOCAL_BYTES: u64 = 64 * 1024;

/// Собирает эффект один, как это сделает цепочка, и проверяет получившийся текст целиком.
pub(super) fn check(shader: EffectShader, text: String, common: String) -> gpu::Result<Contract> {
    let label = shader.label().to_owned();
    let refusal = |reason: String| GpuError::Shader {
        label: label.clone(),
        reason,
    };
    let source = EffectSource::parse(&text).map_err(refusal)?;
    let signature = source.signature().clone();
    let recipe = Recipe {
        common,
        // Вид цвета перед эффектом заранее неизвестен; перевод из любого рендер вставит сам.
        start: Some(signature.takes.unwrap_or(Space::Light)),
        parts: vec![Part {
            shader,
            inputs: signature.inputs.clone(),
            parameters: Vec::new(),
            text,
        }],
        end: None,
    };
    let facts = gpu::check_shader(&label, &recipe.assemble()?.wgsl)?;
    if facts.local_bytes > MAX_LOCAL_BYTES {
        return Err(refusal(format!(
            "переменные занимают {} байт на точку, а можно {MAX_LOCAL_BYTES}",
            facts.local_bytes
        )));
    }
    let mut fields = Vec::new();
    for field in facts.interface.parameters {
        let Some(name) = field.name.strip_prefix("step_0.") else {
            continue;
        };
        let ParameterKind::Float(length) = field.kind else {
            return Err(refusal(format!(
                "поле {name} структуры Params должно быть f32 или вектором из них"
            )));
        };
        fields.push((name.to_owned(), length));
    }
    Ok(Contract { signature, fields })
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
            reason: reason.to_string(),
        }
    }

    pub(super) fn compile(&self, gpu: &Gpu) -> gpu::Result<Program> {
        let Assembled { wgsl, space } = self.assemble()?;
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
        let places = self.places(&pipeline)?;
        Ok(Program {
            pipeline,
            space,
            places,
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
{fields}}}
@group(0) @binding({}) var<storage, read> program: Program;
{modules}
@fragment
fn chain(input: Fragment) -> @location(0) vec4f {{
    {}
    let at = Place(input.uv, program.texel, program.tone, program.time);
    var color: vec4f;
{calls}    return {result};
}}
",
            textures + 1,
            guard::refill("program.loop_budget"),
        );
        Ok(Assembled { wgsl, space })
    }

    /// Сверяет ручки, которые передаёт рендер, с теми, что ждёт шейдер.
    fn places(&self, pipeline: &Pipeline) -> gpu::Result<Vec<Vec<usize>>> {
        let expected = &pipeline.interface().parameters;
        let given: usize = self.parts.iter().map(|part| part.parameters.len()).sum();
        let mut places = Vec::new();
        for (index, part) in self.parts.iter().enumerate() {
            let find = |(name, numbers): &ParameterShape| {
                expected
                    .iter()
                    .find(|field| field.name == format!("step_{index}.{name}"))
                    .filter(|field| field.kind == ParameterKind::Float(*numbers))
                    .map(|field| field.offset as usize / size_of::<f32>())
                    .ok_or_else(|| {
                        self.error(format!(
                            "{}: в Params нет ручки {name} из {numbers} чисел",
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
        // Все переданные ручки нашлись, поэтому расхождение в числе — это лишнее поле шейдера.
        if expected.len() != given + COMMON_FIELDS {
            return Err(self.error("в Params есть ручка, которой никто не управляет"));
        }
        Ok(places)
    }
}

impl Program {
    /// Байты буфера параметров. `values` — ручки эффектов в порядке сборки, той же формы,
    /// что была при сборке.
    pub(super) fn pack<'a>(
        &self,
        texel: [f32; 2],
        tone: Tone,
        time: f32,
        values: impl IntoIterator<Item = &'a Parameters>,
    ) -> Vec<u8> {
        let size = self.pipeline.interface().parameter_bytes as usize / size_of::<f32>();
        let mut buffer = vec![0.0f32; size];
        // Эти поля объявлены первыми.
        let common = [
            texel[0],
            texel[1],
            tone.peak() as f32,
            tone.luminance_share() as f32,
            f32::from(u8::from(tone.is_film())),
            time,
            f32::from(guard::LOOP_BUDGET),
        ];
        buffer[..COMMON_NUMBERS].copy_from_slice(&common);
        for (places, parameters) in self.places.iter().zip(values) {
            for (place, (_, value)) in places.iter().zip(parameters) {
                let numbers = value.numbers();
                buffer[*place..*place + numbers.len()].copy_from_slice(numbers);
            }
        }
        bytemuck::cast_slice(&buffer).to_vec()
    }
}
