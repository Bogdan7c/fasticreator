//! Проходы видеокарты. У всех один набор входов, поэтому проход — это шейдер,
//! цель и параметры; отдельного описания привязок на каждый эффект нет.
use crate::{gpu::GpuContext, timeline::PixelSize};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

/// Рабочий формат холста: запас точности для цветокоррекции и полупрозрачности.
pub(super) const WORKING_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

const SLOT_COUNT: usize = 8;
/// Параметры прохода; назначение ячеек описано в начале каждого шейдера.
pub(super) type Slots = [[f32; 4]; SLOT_COUNT];
pub(super) const EMPTY_SLOTS: Slots = [[0.0; 4]; SLOT_COUNT];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Shader {
    Develop,
    Effect,
    Composite,
    Transition,
    Screen,
    LumaPlane,
    ChromaPlane,
}

/// Что делать с прежним содержимым цели.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    /// Начать с прозрачного холста.
    Clear,
    /// Рисовать поверх.
    Keep,
}

impl Shader {
    fn source(self) -> &'static str {
        match self {
            Self::Develop => include_str!("shaders/develop.wgsl"),
            Self::Effect => include_str!("shaders/effect.wgsl"),
            Self::Composite => include_str!("shaders/composite.wgsl"),
            Self::Transition => include_str!("shaders/transition.wgsl"),
            Self::Screen | Self::LumaPlane | Self::ChromaPlane => {
                include_str!("shaders/output.wgsl")
            }
        }
    }

    fn entry_points(self) -> (&'static str, &'static str) {
        match self {
            Self::Develop => ("fullscreen", "develop"),
            Self::Effect => ("fullscreen", "effect"),
            Self::Composite => ("place", "composite"),
            Self::Transition => ("fullscreen", "transition"),
            Self::Screen => ("fullscreen", "screen"),
            Self::LumaPlane => ("fullscreen", "luma_plane"),
            Self::ChromaPlane => ("fullscreen", "chroma_plane"),
        }
    }
}

/// Конвейеры создаются при первом использовании и живут вместе с рендером.
pub(super) struct Passes {
    gpu: GpuContext,
    bindings: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
    pipelines: HashMap<(Shader, wgpu::TextureFormat), wgpu::RenderPipeline>,
    /// Занимает второй вход, когда он проходу не нужен.
    placeholder: wgpu::TextureView,
}

impl Passes {
    pub(super) fn new(gpu: GpuContext) -> Self {
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let bindings = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("video pass"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    texture_entry(1),
                    texture_entry(2),
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
        let layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("video pass"),
                bind_group_layouts: &[Some(&bindings)],
                immediate_size: 0,
            });
        let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("video linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let placeholder = create_target(
            &gpu,
            PixelSize {
                width: 1,
                height: 1,
            },
            WORKING_FORMAT,
        )
        .create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            gpu,
            bindings,
            layout,
            sampler,
            pipelines: HashMap::new(),
            placeholder,
        }
    }

    pub(super) fn gpu(&self) -> &GpuContext {
        &self.gpu
    }

    /// Записывает один проход: `inputs` — первая и, если нужна, вторая картинка.
    pub(super) fn run(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        shader: Shader,
        output: &wgpu::Texture,
        target: Target,
        inputs: (&wgpu::Texture, Option<&wgpu::Texture>),
        slots: &Slots,
    ) {
        let uniform = self
            .gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("video pass parameters"),
                contents: bytemuck::cast_slice(slots),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let view =
            |texture: &wgpu::Texture| texture.create_view(&wgpu::TextureViewDescriptor::default());
        let first = view(inputs.0);
        let second = inputs.1.map(view);
        let group = self
            .gpu
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("video pass"),
                layout: &self.bindings,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&first),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(
                            second.as_ref().unwrap_or(&self.placeholder),
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
        let output_view = view(output);
        let pipeline = self.pipeline(shader, output.format());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("video pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &output_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: match target {
                        Target::Clear => wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        Target::Keep => wgpu::LoadOp::Load,
                    },
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        // Наложение рисует четырёхугольник полосой, остальные — один большой треугольник.
        let vertices = if shader == Shader::Composite { 4 } else { 3 };
        pass.draw(0..vertices, 0..1);
    }

    fn pipeline(&mut self, shader: Shader, format: wgpu::TextureFormat) -> &wgpu::RenderPipeline {
        self.pipelines.entry((shader, format)).or_insert_with(|| {
            let source = format!(
                "{}\n{}",
                include_str!("shaders/common.wgsl"),
                shader.source()
            );
            let module = self
                .gpu
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("video pass"),
                    source: wgpu::ShaderSource::Wgsl(source.into()),
                });
            let (vertex, fragment) = shader.entry_points();
            self.gpu
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(fragment),
                    layout: Some(&self.layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some(vertex),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleStrip,
                        ..Default::default()
                    },
                    depth_stencil: None,
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some(fragment),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            // Смешивание нужно только при укладке слоёв.
                            blend: (shader == Shader::Composite)
                                .then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview_mask: None,
                    cache: None,
                })
        })
    }
}

/// Текстура, в которую можно рисовать и из которой можно читать.
pub(super) fn create_target(
    gpu: &GpuContext,
    size: PixelSize,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("video target"),
        size: wgpu::Extent3d {
            width: size.width.max(1),
            height: size.height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}
