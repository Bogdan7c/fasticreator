//! Конвейер рисования: шейдер вместе с форматом цели, смешиванием и входами.
use crate::{
    device::Device,
    error::{GpuError, Result, ShaderFault, Stage},
    reflection::{Interface, ParameterSource},
    texture::Format,
};
use ash::vk;
use naga::{
    ShaderStage,
    back::spv,
    front::wgsl,
    proc::{BoundsCheckPolicies, BoundsCheckPolicy},
    valid,
};
use std::{ffi::CString, sync::Arc};

/// Сколько байтов параметров обязан принять любой драйвер прямо в команде рисования.
const MAX_CONSTANTS: u32 = 128;

/// Как новая картинка ложится на прежнюю. Цвет всегда уже умножен на прозрачность.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Replace,
    /// Обычная укладка слоёв.
    Over,
    /// Объединение: из двух значений остаётся большее. Соседние свечения и тени не
    /// складываются в пятна там, где перекрылись.
    Union,
    /// Числа складываются: так доли, посчитанные по частям, дают целое.
    Sum,
    /// Как [`Blend::Over`], но прозрачность складывается по правилу egui.
    Interface,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topology {
    Triangles,
    TriangleStrip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VertexFormat {
    Float2,
    Uint,
}

/// Поле вершины; его номер в шейдере (`@location`) — место в списке.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VertexAttribute {
    pub offset: u32,
    pub format: VertexFormat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VertexLayout<'a> {
    /// Байтов на вершину.
    pub stride: u32,
    pub attributes: &'a [VertexAttribute],
}

/// Описание конвейера. Число текстур и поля параметров читаются из самого шейдера. Договор с
/// ним: группа 0, текстуры с номерами подряд от нуля, за ними способ чтения; параметры —
/// `var<immediate>` до 128 байт или `var<storage, read>` с номером после способа чтения; буфер
/// может заканчиваться списком любой длины.
#[derive(Clone, Copy, Debug)]
pub struct PipelineSpec<'a> {
    pub label: &'a str,
    pub wgsl: &'a str,
    pub vertex_entry: &'a str,
    pub fragment_entry: &'a str,
    /// `None`: шейдер сам вычисляет вершины по номеру.
    pub vertices: Option<VertexLayout<'a>>,
    pub topology: Topology,
    pub blend: Blend,
    pub target: Format,
}

/// Копия дешёвая.
#[derive(Clone)]
pub struct Pipeline(Arc<Inner>);

struct Inner {
    raw: vk::Pipeline,
    layout: vk::PipelineLayout,
    bindings: vk::DescriptorSetLayout,
    interface: Interface,
    device: Arc<Device>,
}

/// Шейдеры нужны драйверу только на время сборки конвейера.
struct Modules<'a> {
    device: &'a ash::Device,
    vertex: vk::ShaderModule,
    fragment: vk::ShaderModule,
}

impl Drop for Modules<'_> {
    fn drop(&mut self) {
        // SAFETY: конвейер уже собран или не будет собран; пустые имена удалять можно.
        unsafe {
            self.device.destroy_shader_module(self.vertex, None);
            self.device.destroy_shader_module(self.fragment, None);
        }
    }
}

impl Pipeline {
    pub(crate) fn create(device: &Arc<Device>, spec: &PipelineSpec<'_>) -> Result<Self> {
        let compiled = CompiledShader::new(spec)?;
        let interface = compiled.interface.clone();
        let in_command = interface.source == ParameterSource::Command;
        if in_command && interface.parameter_bytes > MAX_CONSTANTS {
            return Err(shader_error(
                spec.label,
                format!("параметры занимают больше {MAX_CONSTANTS} байт").into(),
            ));
        }
        // Поля заполняются по одному: `Drop` уберёт и недостроенный конвейер.
        let mut inner = Inner {
            raw: vk::Pipeline::null(),
            layout: vk::PipelineLayout::null(),
            bindings: vk::DescriptorSetLayout::null(),
            interface,
            device: device.clone(),
        };
        inner.bindings = create_bindings(device, &inner.interface)?;
        inner.layout = create_layout(device, inner.bindings, &inner.interface)?;
        inner.raw = create_pipeline(device, inner.layout, spec, &compiled)?;
        Ok(Self(Arc::new(inner)))
    }

    pub(crate) fn raw(&self) -> vk::Pipeline {
        self.0.raw
    }

    pub(crate) fn layout(&self) -> vk::PipelineLayout {
        self.0.layout
    }

    /// Что шейдер ждёт от программы: текстуры и поля параметров.
    pub fn interface(&self) -> &Interface {
        &self.0.interface
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        // SAFETY: запись команд держит копию конвейера, пока видеокарта не закончит.
        unsafe {
            self.device.raw.destroy_pipeline(self.raw, None);
            self.device.raw.destroy_pipeline_layout(self.layout, None);
            self.device
                .raw
                .destroy_descriptor_set_layout(self.bindings, None);
        }
    }
}

/// Что известно о шейдере до всякой видеокарты.
#[derive(Clone, Debug)]
pub struct ShaderFacts {
    pub interface: Interface,
    /// Сколько байтов переменных держит одна точка, если сложить все функции.
    pub local_bytes: u64,
}

/// Проверяет текст целиком, ничего не создавая и не отправляя видеокарте.
pub fn check_shader(label: &str, wgsl: &str) -> Result<ShaderFacts> {
    let CheckedShader {
        module, interface, ..
    } = CheckedShader::new(label, wgsl)?;
    let functions = module.functions.iter().map(|(_, function)| function);
    let entries = module.entry_points.iter().map(|entry| &entry.function);
    let locals = functions
        .chain(entries)
        .flat_map(|function| function.local_variables.iter());
    let sizes = locals.map(|(_, variable)| {
        let kind = &module.types[variable.ty].inner;
        u64::from(kind.size(module.to_ctx()))
    });
    Ok(ShaderFacts {
        local_bytes: sizes.sum(),
        interface,
    })
}

/// Разобранный текст, в котором naga не нашла ошибок.
struct CheckedShader {
    module: naga::Module,
    info: valid::ModuleInfo,
    interface: Interface,
}

impl CheckedShader {
    fn new(label: &str, wgsl: &str) -> Result<Self> {
        let module = parsed(label, wgsl)?;
        let info = valid::Validator::new(
            valid::ValidationFlags::all(),
            valid::Capabilities::IMMEDIATES,
        )
        .validate(&module)
        .map_err(|error| invalid(label, wgsl, &error))?;
        let interface =
            Interface::read(&module).map_err(|reason| shader_error(label, reason.into()))?;
        Ok(Self {
            module,
            info,
            interface,
        })
    }
}

/// Разбирает текст. Строку ошибки знает только naga: авторам чужих шейдеров без неё не обойтись.
pub(crate) fn parsed(label: &str, wgsl: &str) -> Result<naga::Module> {
    wgsl::parse_str(wgsl).map_err(|error| {
        let fault = ShaderFault {
            summary: error.message().to_owned(),
            line: error.location(wgsl).map(|place| place.line_number),
            report: error.emit_to_string(wgsl),
        };
        shader_error(label, fault)
    })
}

/// То, что текст разобран, но нарушает правила языка.
pub(crate) fn invalid(
    label: &str,
    wgsl: &str,
    error: &naga::WithSpan<valid::ValidationError>,
) -> GpuError {
    let fault = ShaderFault {
        summary: innermost(error.as_inner()),
        line: error.location(wgsl).map(|place| place.line_number),
        report: error.emit_to_string(wgsl),
    };
    shader_error(label, fault)
}

/// Чтение и запись за краем буфера упираются в последний элемент. Номера, известные заранее, naga проверила сама, и
/// лишней работы у них нет.
pub(crate) fn kept_inside() -> BoundsCheckPolicies {
    BoundsCheckPolicies {
        index: BoundsCheckPolicy::Restrict,
        buffer: BoundsCheckPolicy::Restrict,
        ..BoundsCheckPolicies::default()
    }
}

fn shader_error(label: &str, fault: ShaderFault) -> GpuError {
    GpuError::Shader {
        label: label.to_owned(),
        fault,
    }
}

/// Самая глубокая причина: внешние говорят только, в какой функции она нашлась.
fn innermost(error: &dyn std::error::Error) -> String {
    let mut cause = error;
    while let Some(deeper) = cause.source() {
        cause = deeper;
    }
    cause.to_string()
}

/// Обе ступени шейдера на языке Vulkan.
struct CompiledShader {
    interface: Interface,
    vertex: Vec<u32>,
    fragment: Vec<u32>,
}

impl CompiledShader {
    fn new(spec: &PipelineSpec<'_>) -> Result<Self> {
        let CheckedShader {
            module,
            info,
            interface,
        } = CheckedShader::new(spec.label, spec.wgsl)?;
        let options = spv::Options {
            // Шейдер бывает чужим.
            bounds_check_policies: kept_inside(),
            ..spv::Options::default()
        };
        let stage = |shader_stage, entry_point: &str| {
            spv::write_vec(
                &module,
                &info,
                &options,
                Some(&spv::PipelineOptions {
                    shader_stage,
                    entry_point: entry_point.to_owned(),
                }),
            )
            .map_err(|error| shader_error(spec.label, error.to_string().into()))
        };
        Ok(Self {
            interface,
            vertex: stage(ShaderStage::Vertex, spec.vertex_entry)?,
            fragment: stage(ShaderStage::Fragment, spec.fragment_entry)?,
        })
    }
}

fn create_bindings(device: &Device, interface: &Interface) -> Result<vk::DescriptorSetLayout> {
    let binding = |number, kind, stages| {
        vk::DescriptorSetLayoutBinding::default()
            .binding(number)
            .descriptor_type(kind)
            .descriptor_count(1)
            .stage_flags(stages)
    };
    let fragment = vk::ShaderStageFlags::FRAGMENT;
    let mut bindings: Vec<_> = (0..interface.textures)
        .map(|number| {
            // Готовые числа из текстуры берёт и вершинная ступень: по ним она ставит узлы сетки.
            binding(number, vk::DescriptorType::SAMPLED_IMAGE, CONSTANT_STAGES)
        })
        .collect();
    bindings.push(binding(
        interface.textures,
        vk::DescriptorType::SAMPLER,
        fragment,
    ));
    // Буфер параметров и буферы с данными: по ним вершинная ступень расставляет фигуры сама.
    let buffers = interface.textures + 1..interface.first_buffer() + interface.buffers;
    bindings.extend(
        buffers.map(|number| binding(number, vk::DescriptorType::STORAGE_BUFFER, CONSTANT_STAGES)),
    );
    let info = vk::DescriptorSetLayoutCreateInfo::default()
        // Привязки пишутся прямо в команды: заводить и чистить их списки не нужно.
        .flags(vk::DescriptorSetLayoutCreateFlags::PUSH_DESCRIPTOR_KHR)
        .bindings(&bindings);
    // SAFETY: устройство живо; освобождает `Inner::drop`.
    unsafe { device.raw.create_descriptor_set_layout(&info, None) }.stage("входы шейдера")
}

fn create_layout(
    device: &Device,
    bindings: vk::DescriptorSetLayout,
    interface: &Interface,
) -> Result<vk::PipelineLayout> {
    let layouts = [bindings];
    let ranges = [vk::PushConstantRange::default()
        .stage_flags(CONSTANT_STAGES)
        .size(interface.parameter_bytes)];
    let mut info = vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts);
    if interface.source == ParameterSource::Command && interface.parameter_bytes > 0 {
        info = info.push_constant_ranges(&ranges);
    }
    // SAFETY: то же.
    unsafe { device.raw.create_pipeline_layout(&info, None) }.stage("входы конвейера")
}

/// Параметры видят обе ступени: вершинная ставит слой на место, вторая красит.
pub(crate) const CONSTANT_STAGES: vk::ShaderStageFlags = vk::ShaderStageFlags::from_raw(
    vk::ShaderStageFlags::VERTEX.as_raw() | vk::ShaderStageFlags::FRAGMENT.as_raw(),
);

fn blend_state(blend: Blend) -> vk::PipelineColorBlendAttachmentState {
    let state = vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::RGBA);
    if blend == Blend::Replace {
        return state;
    }
    let together = match blend {
        // Множители при выборе большего не действуют.
        Blend::Union => Some(vk::BlendOp::MAX),
        Blend::Sum => Some(vk::BlendOp::ADD),
        Blend::Replace | Blend::Over | Blend::Interface => None,
    };
    if let Some(operation) = together {
        return state
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ONE)
            .dst_color_blend_factor(vk::BlendFactor::ONE)
            .color_blend_op(operation)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE)
            .alpha_blend_op(operation);
    }
    let (alpha_source, alpha_target) = match blend {
        Blend::Interface => (vk::BlendFactor::ONE_MINUS_DST_ALPHA, vk::BlendFactor::ONE),
        Blend::Over | Blend::Replace | Blend::Union | Blend::Sum => {
            (vk::BlendFactor::ONE, vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        }
    };
    state
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::ONE)
        .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(alpha_source)
        .dst_alpha_blend_factor(alpha_target)
        .alpha_blend_op(vk::BlendOp::ADD)
}

fn create_pipeline(
    device: &Device,
    layout: vk::PipelineLayout,
    spec: &PipelineSpec<'_>,
    shader: &CompiledShader,
) -> Result<vk::Pipeline> {
    let entry = |name: &str| {
        CString::new(name).map_err(|error| shader_error(spec.label, error.to_string().into()))
    };
    let (vertex_entry, fragment_entry) = (entry(spec.vertex_entry)?, entry(spec.fragment_entry)?);
    let module = |code: &[u32]| {
        let info = vk::ShaderModuleCreateInfo::default().code(code);
        // SAFETY: код собран и проверен naga.
        unsafe { device.raw.create_shader_module(&info, None) }.stage("загрузка шейдера")
    };
    let mut modules = Modules {
        device: &device.raw,
        vertex: module(&shader.vertex)?,
        fragment: vk::ShaderModule::null(),
    };
    modules.fragment = module(&shader.fragment)?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(modules.vertex)
            .name(&vertex_entry),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(modules.fragment)
            .name(&fragment_entry),
    ];

    let buffers: Vec<_> = spec
        .vertices
        .iter()
        .map(|layout| vk::VertexInputBindingDescription::default().stride(layout.stride))
        .collect();
    let attributes: Vec<_> = (0u32..)
        .zip(spec.vertices.iter().flat_map(|layout| layout.attributes))
        .map(|(location, attribute)| {
            vk::VertexInputAttributeDescription::default()
                .location(location)
                .offset(attribute.offset)
                .format(match attribute.format {
                    VertexFormat::Float2 => vk::Format::R32G32_SFLOAT,
                    VertexFormat::Uint => vk::Format::R32_UINT,
                })
        })
        .collect();
    let vertices = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&buffers)
        .vertex_attribute_descriptions(&attributes);
    let assembly =
        vk::PipelineInputAssemblyStateCreateInfo::default().topology(match spec.topology {
            Topology::Triangles => vk::PrimitiveTopology::TRIANGLE_LIST,
            Topology::TriangleStrip => vk::PrimitiveTopology::TRIANGLE_STRIP,
        });
    let viewport = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .line_width(1.0);
    let samples = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let attachments = [blend_state(spec.blend)];
    let blending = vk::PipelineColorBlendStateCreateInfo::default().attachments(&attachments);
    // Размер цели задаётся при рисовании: один конвейер годится для любого кадра.
    let dynamic = vk::PipelineDynamicStateCreateInfo::default()
        .dynamic_states(&[vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR]);
    let formats = [spec.target.vulkan()];
    let mut rendering =
        vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats);
    let info = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertices)
        .input_assembly_state(&assembly)
        .viewport_state(&viewport)
        .rasterization_state(&raster)
        .multisample_state(&samples)
        .color_blend_state(&blending)
        .dynamic_state(&dynamic)
        .layout(layout)
        .push_next(&mut rendering);
    // SAFETY: все описания живы до конца вызова; освобождает `Inner::drop`.
    let created = unsafe {
        device
            .raw
            .create_graphics_pipelines(vk::PipelineCache::null(), &[info], None)
    };
    match created {
        Ok(pipelines) => pipelines.first().copied().ok_or_else(|| {
            shader_error(spec.label, "драйвер не вернул конвейер".to_owned().into())
        }),
        Err((_, code)) => Err(GpuError::vulkan("сборка конвейера", code)),
    }
}
