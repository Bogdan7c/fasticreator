//! Проходы видеокарты. У всех один набор входов, поэтому проход — это шейдер, цель и
//! параметры. Сами проходы складываются в граф кадра и выполняются все вместе.
use super::fusion::{Program, Programs, Reads, RenderPace, Step};
use crate::{error::Result, timeline::PixelSize};
use gpu::{
    Blend, Draw, EmbeddedShader, Format, Gpu, Graph, Image, Load, Pipeline, PipelineSpec, Sampler,
    ShaderOrigin, ShaderTexts, Topology,
};
use std::{collections::HashMap, time::Instant};

/// Рабочий формат холста: запас точности для цветокоррекции и полупрозрачности.
pub(super) const WORKING_FORMAT: Format = Format::Rgba16Float;

const SLOT_COUNT: usize = 8;
/// Параметры прохода; назначение ячеек описано в начале каждого шейдера.
pub(super) type Slots = [[f32; 4]; SLOT_COUNT];
pub(super) const EMPTY_SLOTS: Slots = [[0.0; 4]; SLOT_COUNT];

pub(super) const TRANSPARENT: [f32; 4] = [0.0; 4];

/// Вершинная часть и помощники, общие для всех шейдеров.
pub(super) const COMMON: EmbeddedShader = EmbeddedShader {
    file: "common.wgsl",
    text: include_str!("shaders/common.wgsl"),
};

/// Входы проходов из этого файла. Эффекты описывают свои сами.
pub(super) const INPUTS: EmbeddedShader = EmbeddedShader {
    file: "inputs.wgsl",
    text: include_str!("shaders/inputs.wgsl"),
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Shader {
    Composite,
    Transition,
    Screen,
    LumaPlane,
    ChromaPlane,
}

impl Shader {
    fn text(self) -> EmbeddedShader {
        let (file, text) = match self {
            Self::Composite => ("composite.wgsl", include_str!("shaders/composite.wgsl")),
            Self::Transition => ("transition.wgsl", include_str!("shaders/transition.wgsl")),
            Self::Screen | Self::LumaPlane | Self::ChromaPlane => {
                ("output.wgsl", include_str!("shaders/output.wgsl"))
            }
        };
        EmbeddedShader { file, text }
    }

    fn entry_points(self) -> (&'static str, &'static str) {
        match self {
            Self::Composite => ("place", "composite"),
            Self::Transition => ("fullscreen", "transition"),
            Self::Screen => ("fullscreen", "screen"),
            Self::LumaPlane => ("fullscreen", "luma_plane"),
            Self::ChromaPlane => ("fullscreen", "chroma_plane"),
        }
    }
}

/// Один проход словами рендера.
pub(super) struct PassRequest<'a> {
    /// Подпись для профайлера.
    pub(super) label: &'a str,
    pub(super) shader: Shader,
    pub(super) target: Image,
    pub(super) load: Load,
    pub(super) first: Image,
    pub(super) second: Option<Image>,
    pub(super) slots: &'a Slots,
}

/// Конвейеры собираются при первом использовании и живут вместе с рендером.
pub(super) struct Passes {
    gpu: Gpu,
    texts: ShaderTexts,
    pipelines: HashMap<(Shader, Format), Pipeline>,
    /// Шейдеры цепочек эффектов.
    programs: Programs,
}

impl Passes {
    pub(super) fn new(gpu: Gpu, shaders: ShaderOrigin, pace: RenderPace) -> Self {
        Self {
            programs: Programs::new(gpu.clone(), pace),
            gpu,
            texts: ShaderTexts::new(shaders),
            pipelines: HashMap::new(),
        }
    }

    pub(super) fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    pub(super) fn may_reload(&self) -> bool {
        self.texts.may_change()
    }

    /// Нужны ли эффекту соседние точки готовой картинки.
    pub(super) fn reads(&mut self, step: &Step) -> gpu::Result<Reads> {
        self.programs.reads(&mut self.texts, step)
    }

    /// Шейдер одного эффекта.
    pub(super) fn single(&mut self, step: &Step) -> gpu::Result<Program> {
        self.programs.single(&mut self.texts, step)
    }

    /// Общий шейдер цепочки. `None` — пока рисуем эффекты по одному.
    pub(super) fn fused(&mut self, steps: &[Step]) -> Option<Program> {
        self.programs.fused(&mut self.texts, steps)
    }

    /// Подхватывает шейдеры, изменённые на диске. Ошибка в шейдере оставляет прежний конвейер:
    /// картинка не пропадает посреди правки. Отвечает, изменилось ли что-нибудь.
    pub(super) fn reload_changed(&mut self) -> bool {
        let changes = self.texts.take_changes(Instant::now());
        if changes.is_empty() {
            return false;
        }
        let affected: Vec<_> = self
            .pipelines
            .keys()
            .filter(|(shader, _)| {
                [COMMON.file, INPUTS.file, shader.text().file]
                    .iter()
                    .any(|file| changes.contains(file))
            })
            .copied()
            .collect();
        let mut replaced = self.programs.reload(&mut self.texts, &changes);
        for (shader, format) in affected {
            match self.build(shader, format) {
                Ok(pipeline) => {
                    self.pipelines.insert((shader, format), pipeline);
                    replaced = true;
                }
                Err(error) => eprintln!("{error}"),
            }
        }
        replaced
    }

    /// Добавляет проход в граф.
    pub(super) fn add(&mut self, graph: &mut Graph, request: PassRequest<'_>) -> Result<()> {
        let key = (request.shader, graph.format(request.target));
        let pipeline = match self.pipelines.get(&key) {
            Some(pipeline) => pipeline.clone(),
            None => {
                let pipeline = self.build(key.0, key.1)?;
                self.pipelines.insert(key, pipeline.clone());
                pipeline
            }
        };
        graph.draw(Draw {
            label: request.label.to_owned(),
            pipeline,
            target: request.target,
            load: request.load,
            // Ненужный проходу второй вход занимает первая же картинка.
            inputs: vec![request.first, request.second.unwrap_or(request.first)],
            sampler: Sampler::LINEAR,
            parameters: bytemuck::cast_slice(request.slots).to_vec(),
            // Наложение рисует четырёхугольник полосой, остальные — один большой треугольник.
            vertices: if request.shader == Shader::Composite {
                4
            } else {
                3
            },
        });
        Ok(())
    }

    fn build(&mut self, shader: Shader, target: Format) -> Result<Pipeline> {
        let common = self.texts.text(COMMON).to_owned();
        let inputs = self.texts.text(INPUTS).to_owned();
        let wgsl = format!("{common}\n{inputs}\n{}", self.texts.text(shader.text()));
        let (vertex_entry, fragment_entry) = shader.entry_points();
        let pipeline = self.gpu.create_pipeline(&PipelineSpec {
            label: shader.text().file,
            wgsl: &wgsl,
            vertex_entry,
            fragment_entry,
            vertices: None,
            topology: Topology::TriangleStrip,
            // Смешивание нужно только при укладке слоёв.
            blend: if shader == Shader::Composite {
                Blend::Over
            } else {
                Blend::Replace
            },
            target,
        })?;
        Ok(pipeline)
    }
}

/// Рабочий холст кадра.
pub(super) fn canvas(graph: &mut Graph, size: PixelSize) -> Image {
    graph.canvas(size.into(), WORKING_FORMAT)
}
