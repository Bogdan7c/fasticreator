//! Сборка шейдеров инструмента: к тексту автора дописываются буферы, ручки и главная функция, которую зовёт видеокарта.
use super::words::{Access, NOW_ROWS, Remembered, Slot, moment};
use crate::render::{
    colour::Space,
    fusion::{NOW, PARAMETERS, Parameters, Shape, SourceText, Value, guard, in_own_lines},
    passes::WORKING_FORMAT,
    tables,
};
use effect_catalog::{Machine, MemoryShape, Shader};
use gpu::{
    Blend, ComputePipeline, ComputeSpec, EmbeddedShader, Gpu, GpuError, Pipeline, PipelineSpec,
    ShaderTexts, Topology,
};
use property::Id;
use std::fmt::Write as _;

pub(in crate::render) const HELPERS: EmbeddedShader = EmbeddedShader {
    file: "machine.wgsl",
    text: include_str!("../shaders/machine.wgsl"),
};

/// Приставка к именам автора: с именами сборки они не столкнутся.
const PREFIX: &str = "m0_";
/// Мест памяти в одной группе вычисления.
pub(super) const GROUP: u32 = 64;
/// Где лежат строки шага и ручек.
const ROWS: &str = "program.tables";
/// Главные функции в файле автора.
const ADVANCE: &str = "advance";
const CORNER: &str = "corner";
const PAINT: &str = "paint";

/// Ручки, которых ждёт шейдер, по порядку полей `Params`.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::render) struct ParamsForm(Vec<(&'static str, Shape)>);

impl ParamsForm {
    fn read(source: &SourceText<'_>) -> Result<Self, String> {
        let fields = source.parameters()?.into_iter().map(|(name, kind)| {
            let wrong = || {
                format!(
                    "`Params` field `{name}` must be `f32`, a vector of them, `Curve`, `Gradient` or `Grid`"
                )
            };
            let shape = Shape::of_type(&kind).ok_or_else(wrong)?;
            let name = Id::new(name).ok_or_else(|| format!("`{name}` is not a valid field name"))?;
            Ok((name.as_str(), shape))
        });
        fields.collect::<Result<_, _>>().map(Self)
    }

    pub(in crate::render) fn fields(&self) -> &[(&'static str, Shape)] {
        &self.0
    }

    /// Строка шейдера, которая собирает `params` из чисел буфера.
    fn assembled(&self) -> String {
        let mut at = 0;
        let mut number = || {
            at += 1;
            format!("kept({}u)", at - 1)
        };
        let parts = self.0.iter().map(|(_, shape)| match shape {
            Shape::Numbers(1) => number(),
            Shape::Numbers(count) => {
                let numbers: Vec<_> = (0..*count).map(|_| number()).collect();
                format!("vec{count}f({})", numbers.join(", "))
            }
            Shape::Table(kind) => format!("{}({})", kind.type_name(), number()),
        });
        let parts: Vec<_> = parts.collect();
        if parts.is_empty() {
            return String::new();
        }
        format!("let params = {PREFIX}{PARAMETERS}({});", parts.join(", "))
    }

    /// Дописывает ручки в строки буфера и отвечает, с какой строки они начались. Значения — той же формы и в том же порядке.
    pub(super) fn pack(&self, values: &Parameters, rows: &mut Vec<[f32; 4]>) -> u32 {
        let start = rows.len();
        let count: usize = self.0.iter().map(|(_, shape)| shape.numbers()).sum();
        let mut numbers = Vec::with_capacity(count.next_multiple_of(4));
        let mut tables: Vec<[f32; 4]> = Vec::new();
        let tables_from = start + count.div_ceil(4);
        for (_, value) in values {
            match value {
                Value::Table(table) => {
                    // Номера строк невелики, и дробное число хранит их точно.
                    numbers.push((tables_from + tables.len()) as f32);
                    tables.extend_from_slice(table.rows());
                }
                _ => numbers.extend_from_slice(value.numbers()),
            }
        }
        numbers.resize(count.next_multiple_of(4), 0.0);
        rows.extend(numbers.as_chunks().0);
        rows.extend(tables);
        start as u32
    }
}

/// Готовый шаг расчёта.
pub(super) struct StepProgram {
    pub(super) pipeline: ComputePipeline,
    pub(super) slots: Vec<Slot>,
    pub(super) form: ParamsForm,
}

impl QuadsProgram {
    pub(super) fn slots(&self) -> &[Slot] {
        &self.slots
    }
}

/// Готовое рисование прямоугольников.
#[derive(Clone)]
pub(in crate::render) struct QuadsProgram {
    pub(in crate::render) pipeline: Pipeline,
    pub(super) slots: Vec<Slot>,
    pub(in crate::render) form: ParamsForm,
    /// В каком виде цвет отдаёт `paint`.
    pub(in crate::render) gives: Space,
    /// В каком виде нужны картинки.
    pub(in crate::render) pictures: Vec<Space>,
}

/// Что шаг получает прямо в команде. Поля те же, что у `Order` в тексте.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Order {
    /// С какой строки идёт момент и с какой — ручки.
    pub(super) now: u32,
    pub(super) params: u32,
    /// Который это повтор.
    pub(super) turn: u32,
    /// С какого места памяти начать и сколько пройти.
    pub(super) first: u32,
    pub(super) count: u32,
}

const ORDER: &str = "struct Order { now: u32, params: u32, turn: u32, first: u32, count: u32 }
var<immediate> order: Order;
";

/// Текст, который дописывается по кускам. Ошибки автору показывают в строках его собственного файла.
struct Draft<'a> {
    label: &'a str,
    text: &'a str,
    wgsl: String,
}

impl Draft<'_> {
    fn refusal(&self, reason: String) -> GpuError {
        GpuError::Shader {
            label: self.label.to_owned(),
            fault: reason.into(),
        }
    }

    /// Дописывает текст автора и отвечает, с какой строки он начался.
    fn add_author(&mut self, source: &SourceText<'_>, given: &[String]) -> u32 {
        let start = self.wgsl.matches('\n').count() as u32 + 1;
        self.wgsl += &source.with_prefix(PREFIX, given);
        self.wgsl.push('\n');
        start
    }

    fn in_own_lines(&self, error: GpuError, start: u32) -> GpuError {
        match error {
            GpuError::Shader { label, fault } => GpuError::Shader {
                label,
                fault: in_own_lines(fault, start, self.text.lines().count() as u32),
            },
            other => other,
        }
    }
}

/// Чтение ручек и помощники, общие для всех шейдеров инструмента.
fn prelude(texts: &mut ShaderTexts) -> String {
    let [tables_text, own_text] =
        [tables::HELPERS, HELPERS].map(|shader| texts.text(shader).to_owned());
    format!(
        "{}\n{tables_text}\n{own_text}\n{}{}
var<private> params_line: u32;
fn kept(index: u32) -> f32 {{ return {ROWS}[params_line + index / 4u][index % 4u]; }}
",
        tables::constants(),
        moment(ROWS),
        guard::prologue(),
    )
}

/// Вызов функции автора: каждому аргументу по его типу. `offers` — что ему можно дать.
fn call(
    source: &SourceText<'_>,
    function: &str,
    offers: &[(&str, &str)],
) -> Result<String, String> {
    if !source.has(function) {
        return Err(format!("there is no main function `{function}`"));
    }
    let (types, _) = source.arguments(function);
    let arguments = types.into_iter().map(|kind| {
        let mut offers = offers.iter();
        let own = offers.find(|(name, _)| *name == kind);
        own.map(|(_, value)| *value)
            .ok_or_else(|| format!("`{function}` cannot take {kind}"))
    });
    let arguments: Vec<_> = arguments.collect::<Result<_, _>>()?;
    Ok(format!("{PREFIX}{function}({})", arguments.join(", ")))
}

/// Место памяти, по которому идёт работа, и проверка, что она вообще началась.
fn item(machine: &Machine, over: usize) -> (String, Vec<(&'static str, &'static str)>) {
    let memory = &machine.memories()[over];
    match memory.shape() {
        MemoryShape::List(_) => (String::new(), vec![("u32", "index")]),
        MemoryShape::Grid(_) => {
            let size = format!("{PREFIX}{}_size", memory.field());
            (
                format!("let cell = vec2u(index % {size}.x, index / {size}.x);"),
                vec![("u32", "index"), ("vec2u", "cell")],
            )
        }
    }
}

/// Собирает шаг расчёта, который идёт по памяти `over`.
pub(super) fn step(
    gpu: &Gpu,
    texts: &mut ShaderTexts,
    machine: &Machine,
    (shader, over): (&Shader, usize),
) -> gpu::Result<StepProgram> {
    let mut draft = Draft {
        label: shader.label(),
        text: shader.text(),
        wgsl: prelude(texts),
    };
    let source = SourceText::parse(shader.text()).map_err(|reason| draft.refusal(reason))?;
    let form = ParamsForm::read(&source).map_err(|reason| draft.refusal(reason))?;
    let own = Remembered::new(
        machine,
        &source,
        (PREFIX, 1),
        (ROWS, "order.now"),
        Access::Steps,
    );
    draft.wgsl += "struct Program { tables: array<vec4f> }
@group(0) @binding(0) var<storage, read> program: Program;
";
    draft.wgsl += ORDER;
    draft.wgsl += &own.text;
    let start = draft.add_author(&source, &own.names);
    let (place, mut offers) = item(machine, over);
    offers.extend([(NOW, "now"), (PARAMETERS, "params")]);
    let call = call(&source, ADVANCE, &offers).map_err(|reason| draft.refusal(reason))?;
    let _ = write!(
        draft.wgsl,
        "@compute @workgroup_size({GROUP})
fn run(@builtin(global_invocation_id) id: vec3u) {{
    if id.x >= order.count {{ return; }}
    let index = order.first + id.x;
    {}
    params_line = order.params;
    {}
    {place}
    let now = moment_at(order.now, order.turn);
    {}
    {call};
}}
",
        guard::refill(&format!("{ROWS}[order.now + 2u].z")),
        own.sizes,
        form.assembled(),
    );
    let pipeline = gpu.create_guarded_compute_pipeline(&ComputeSpec {
        label: draft.label,
        wgsl: &draft.wgsl,
        entry: "run",
    });
    Ok(StepProgram {
        pipeline: pipeline.map_err(|error| draft.in_own_lines(error, start))?,
        slots: own.slots,
        form,
    })
}

/// Собирает рисование: по прямоугольнику на каждое место памяти `over`.
pub(super) fn quads(
    gpu: &Gpu,
    texts: &mut ShaderTexts,
    common: String,
    machine: &Machine,
    (shader, over): (&Shader, usize),
) -> gpu::Result<QuadsProgram> {
    let mut draft = Draft {
        label: shader.label(),
        text: shader.text(),
        wgsl: common,
    };
    draft.wgsl += &prelude(texts);
    let source = SourceText::parse(shader.text()).map_err(|reason| draft.refusal(reason))?;
    let form = ParamsForm::read(&source).map_err(|reason| draft.refusal(reason))?;
    let (types, result) = source.arguments(PAINT);
    let pictures: Vec<_> = types
        .iter()
        .filter_map(|kind| Space::of_picture(kind))
        .collect();
    let gives = match result.as_slice() {
        [")", "-", ">", name, ..] => Space::declared_by(name),
        _ => None,
    };
    let gives = gives.ok_or_else(|| {
        draft.refusal(format!(
            "`{PAINT}` must return a colour: `Light`, `Grade` or `Screen`"
        ))
    })?;
    let own = Remembered::new(
        machine,
        &source,
        (PREFIX, pictures.len() + 2),
        (ROWS, "0u"),
        Access::Draws,
    );
    for number in 0..pictures.len() {
        let _ = writeln!(
            draft.wgsl,
            "@group(0) @binding({number}) var picture_{number}: texture_2d<f32>;"
        );
    }
    let _ = write!(
        draft.wgsl,
        "@group(0) @binding({}) var linear_sampler: sampler;
struct Program {{ tables: array<vec4f> }}
@group(0) @binding({}) var<storage, read> program: Program;
struct Quad {{
    @location(0) place: vec2f,
    @location(1) uv: vec2f,
    @location(2) color: vec4f,
    @location(3) extra: vec4f,
}}
struct Placed {{ @builtin(position) position: vec4f, @location(0) place: vec2f, @location(1) uv: vec2f,
    @location(2) color: vec4f, @location(3) extra: vec4f }}
",
        pictures.len(),
        pictures.len() + 1,
    );
    draft.wgsl += &own.text;
    let start = draft.add_author(&source, &own.names);
    let refusal = |reason| draft.refusal(reason);
    let (place, mut offers) = item(machine, over);
    offers.extend([(NOW, "now"), (PARAMETERS, "params"), ("vec2f", "corner")]);
    let corner = call(&source, CORNER, &offers).map_err(refusal)?;
    let names: Vec<_> = (0..pictures.len())
        .map(|number| format!("picture_{number}"))
        .collect();
    // Картинки раздаются по порядку, поэтому вызов собирается отдельно от остальных.
    let mut next = names.iter();
    let arguments = types.iter().map(|kind| match *kind {
        "Quad" => Ok("quad"),
        NOW => Ok("now"),
        PARAMETERS => Ok("params"),
        _ if Space::of_picture(kind).is_some() => Ok(next.next().map_or("", String::as_str)),
        _ => Err(refusal(format!("`{PAINT}` cannot take {kind}"))),
    });
    let arguments = arguments.collect::<gpu::Result<Vec<_>>>()?.join(", ");
    let ready = format!(
        "{}
    params_line = {NOW_ROWS}u;
    {}
    let now = moment_at(0u, 0u);
    {}",
        guard::refill(&format!("{ROWS}[2].z")),
        own.sizes,
        form.assembled(),
    );
    let _ = write!(
        draft.wgsl,
        "@vertex
fn place_quad(@builtin(vertex_index) vertex: u32, @builtin(instance_index) index: u32) -> Placed {{
    {ready}
    {place}
    var corner = quad_corner(vertex);
    var own = {corner};
    // Огромные прямоугольники в большом числе заняли бы видеокарту надолго: каждому достаётся своя доля работы.
    let reach = {ROWS}[2].y;
    if reach > 0.0 {{
        var middle = vec2f(0.0);
        for (var side = 0u; side < 4u; side += 1u) {{
            corner = vec2f(f32(side & 1u), f32(side >> 1u));
            middle += {corner}.place * 0.25;
        }}
        own.place = middle + clamp(own.place - middle, vec2f(-reach), vec2f(reach));
    }}
    let uv = own.place / vec2f(now.aspect, 1.0);
    let position = vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return Placed(position, own.place, own.uv, own.color, own.extra);
}}
@fragment
fn paint_quad(placed: Placed) -> @location(0) vec4f {{
    {ready}
    let quad = Quad(placed.place, placed.uv, placed.color, placed.extra);
    return {PREFIX}{PAINT}({arguments});
}}
",
    );
    let pipeline = gpu.create_pipeline(&PipelineSpec {
        label: draft.label,
        wgsl: &draft.wgsl,
        vertex_entry: "place_quad",
        fragment_entry: "paint_quad",
        vertices: None,
        topology: Topology::Triangles,
        blend: Blend::Over,
        target: WORKING_FORMAT,
    });
    Ok(QuadsProgram {
        pipeline: pipeline.map_err(|error| draft.in_own_lines(error, start))?,
        slots: own.slots,
        form,
        gives,
        pictures,
    })
}
