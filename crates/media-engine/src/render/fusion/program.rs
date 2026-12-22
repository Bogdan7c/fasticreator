//! Склейка эффектов в один шейдер и раскладка их ручек по буферу.
use super::source::{EffectSource, Reads};
use gpu::{Blend, EmbeddedShader, Gpu, GpuError, ParameterKind, Pipeline, PipelineSpec, Topology};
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
    pub(super) shader: EmbeddedShader,
    pub(super) text: String,
    /// Сколько картинок принимает главная функция.
    pub(super) textures: usize,
    pub(super) parameters: Vec<ParameterShape>,
}

/// Всё, что нужно для сборки. Собирать можно в любом потоке.
#[derive(Clone, Debug)]
pub(super) struct Recipe {
    pub(super) common: String,
    pub(super) parts: Vec<Part>,
}

/// Готовый шейдер цепочки.
#[derive(Clone)]
pub(in crate::render) struct Program {
    pub(super) pipeline: Pipeline,
    /// Номер первого числа каждой ручки в буфере, по эффектам.
    places: Vec<Vec<usize>>,
}

/// Поле буфера с расстоянием до соседнего пикселя.
const TEXEL: &str = "texel";

impl Recipe {
    pub(super) fn label(&self) -> String {
        let files: Vec<_> = self.parts.iter().map(|part| part.shader.file).collect();
        files.join(" + ")
    }

    fn error(&self, reason: impl std::fmt::Display) -> GpuError {
        GpuError::Shader {
            label: self.label(),
            reason: reason.to_string(),
        }
    }

    pub(super) fn compile(&self, gpu: &Gpu) -> gpu::Result<Program> {
        let wgsl = self.assemble()?;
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
        Ok(Program { pipeline, places })
    }

    /// Порядок текстур: картинка, если её читает сам шейдер, затем картинки каждого эффекта.
    fn assemble(&self) -> gpu::Result<String> {
        let mut modules = String::new();
        let mut fields = String::new();
        let mut calls = String::new();
        let mut textures = 0;
        for (index, part) in self.parts.iter().enumerate() {
            let explain = |reason| self.error(format!("{}: {reason}", part.shader.file));
            let source = EffectSource::parse(&part.text).map_err(explain)?;
            let mut arguments = Vec::new();
            match (source.reads(), index) {
                (Reads::Area, 0) => {}
                (Reads::Area, _) => {
                    return Err(explain(
                        "эффект по соседям может стоять только первым".into(),
                    ));
                }
                (Reads::Pixel, 0) => {
                    calls += "    color = look(picture_0, at.uv);\n";
                    textures = 1;
                    arguments.push("color".to_owned());
                }
                (Reads::Pixel, _) => arguments.push("color".to_owned()),
            }
            for _ in 0..part.textures {
                arguments.push(format!("picture_{textures}"));
                textures += 1;
            }
            arguments.push("at".to_owned());
            if source.has_parameters() {
                // Запись в строку не бывает неудачной.
                let _ = writeln!(fields, "    step_{index}: m{index}_Params,");
                arguments.push(format!("program.step_{index}"));
            }
            let function = match source.reads() {
                Reads::Pixel => "pixel",
                Reads::Area => "area",
            };
            let _ = writeln!(
                calls,
                "    color = m{index}_{function}({});",
                arguments.join(", ")
            );
            modules += &source.with_prefix(&format!("m{index}_"));
            modules.push('\n');
        }
        let mut wgsl = self.common.clone();
        for index in 0..textures {
            let _ = writeln!(
                wgsl,
                "@group(0) @binding({index}) var picture_{index}: texture_2d<f32>;"
            );
        }
        let _ = write!(
            wgsl,
            "@group(0) @binding({textures}) var linear_sampler: sampler;
struct Program {{
    {TEXEL}: vec2f,
{fields}}}
@group(0) @binding({}) var<storage, read> program: Program;
{modules}
@fragment
fn chain(input: Fragment) -> @location(0) vec4f {{
    let at = Place(input.uv, program.{TEXEL});
    var color: vec4f;
{calls}    return color;
}}
",
            textures + 1
        );
        Ok(wgsl)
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
                            part.shader.file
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
        if expected.len() != given + 1 {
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
        values: impl IntoIterator<Item = &'a Parameters>,
    ) -> Vec<u8> {
        let size = self.pipeline.interface().parameter_bytes as usize / size_of::<f32>();
        let mut buffer = vec![0.0f32; size];
        // `texel` объявлен первым полем.
        buffer[..2].copy_from_slice(&texel);
        for (places, parameters) in self.places.iter().zip(values) {
            for (place, (_, value)) in places.iter().zip(parameters) {
                let numbers = value.numbers();
                buffer[*place..*place + numbers.len()].copy_from_slice(numbers);
            }
        }
        bytemuck::cast_slice(&buffer).to_vec()
    }
}
