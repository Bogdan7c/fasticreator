//! Вычисления: конвейер из одного шейдера и запись, в которой нет рисования.
use crate::{
    buffer::Buffer,
    coherence::keep_storage_coherent,
    device::Device,
    draft::Step,
    error::{GpuError, Result, Stage},
    lane::Lane,
    memory::Purpose,
    pipeline::{invalid, kept_inside, parsed},
    queue::{Gpu, Submission},
    reflection::list_item_bytes,
    spirv::drop_workgroup_layout,
    tape::{OpenSpan, Slice, Tape},
    texture::Texture,
    transfers::{TransferDirection, TransferReason},
};
use ash::vk;
use naga::{
    AddressSpace, Module, ShaderStage, StorageAccess, TypeInner, back::spv,
    proc::BoundsCheckPolicies, valid,
};
use std::{any::Any, ffi::CString, sync::Arc, time::Duration};

/// Сколько байтов параметров обязан принять любой драйвер прямо в команде.
const MAX_PARAMETERS: u32 = 128;

/// Что шейдер делает с буфером.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferUse {
    /// `var<storage, read>`.
    Reads,
    /// `var<storage, read_write>`.
    Writes,
}

/// Всё, что вычислительный шейдер ждёт от программы; прочитано из него самого.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComputeInterface {
    /// Текстуры занимают номера `0..textures`. Читать их можно только через `textureLoad`.
    pub textures: u32,
    /// Буферы идут следом, в порядке номеров.
    pub buffers: Vec<BufferUse>,
    /// Сколько байтов занимает одно место каждого буфера, если он — список любой длины; иначе ноль.
    pub item_bytes: Vec<u32>,
    /// Размер `var<immediate>`; ноль — параметров нет.
    pub parameter_bytes: u32,
}

impl ComputeInterface {
    /// Читает описание и проверяет договор о номерах; в ошибке — что нарушено.
    fn read(module: &Module) -> Result<Self, String> {
        let mut textures = Vec::new();
        let mut buffers = Vec::new();
        let mut parameter_bytes = 0;
        for (_, variable) in module.global_variables.iter() {
            let name = variable.name.as_deref().unwrap_or("?");
            let kind = &module.types[variable.ty].inner;
            if variable.space == AddressSpace::Immediate {
                parameter_bytes = kind.size(module.to_ctx());
                continue;
            }
            let Some(binding) = &variable.binding else {
                continue;
            };
            if binding.group != 0 {
                return Err(format!("{name}: используется только группа 0"));
            }
            match (variable.space, kind) {
                (AddressSpace::Storage { access }, _) => {
                    let usage = if access.contains(StorageAccess::STORE) {
                        BufferUse::Writes
                    } else {
                        BufferUse::Reads
                    };
                    buffers.push((binding.binding, usage, list_item_bytes(module, kind)));
                }
                (AddressSpace::Handle, TypeInner::Image { .. }) => textures.push(binding.binding),
                _ => return Err(format!("{name}: такой вход не поддерживается")),
            }
        }
        textures.sort_unstable();
        buffers.sort_unstable_by_key(|(number, ..)| *number);
        let numbers = textures
            .iter()
            .copied()
            .chain(buffers.iter().map(|(number, ..)| *number));
        let total = (textures.len() + buffers.len()) as u32;
        if !numbers.eq(0..total) {
            return Err("номера должны идти подряд: сначала текстуры, потом буферы".into());
        }
        if parameter_bytes > MAX_PARAMETERS {
            return Err(format!("параметры занимают больше {MAX_PARAMETERS} байт"));
        }
        Ok(Self {
            textures: textures.len() as u32,
            item_bytes: buffers.iter().map(|(.., bytes)| *bytes).collect(),
            buffers: buffers.into_iter().map(|(_, usage, _)| usage).collect(),
            parameter_bytes,
        })
    }
}

/// Описание вычислительного конвейера.
#[derive(Clone, Copy, Debug)]
pub struct ComputeSpec<'a> {
    pub label: &'a str,
    pub wgsl: &'a str,
    pub entry: &'a str,
}

/// Чей это код.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Author {
    /// Наш: номера в нём проверены тестами, и лишних проверок в глубине циклов нет.
    Us,
    /// Из папки пользователя: за край буфера ему не попасть, что бы там ни было написано.
    Stranger,
}

/// Копия дешёвая.
#[derive(Clone)]
pub struct ComputePipeline(Arc<Inner>);

struct Inner {
    label: String,
    raw: vk::Pipeline,
    layout: vk::PipelineLayout,
    bindings: vk::DescriptorSetLayout,
    interface: ComputeInterface,
    device: Arc<Device>,
}

impl ComputePipeline {
    fn create(device: &Arc<Device>, spec: &ComputeSpec<'_>, author: Author) -> Result<Self> {
        let (code, interface) = compile(spec, author)?;
        // Поля заполняются по одному: `Drop` уберёт и недостроенный конвейер.
        let mut inner = Inner {
            label: spec.label.to_owned(),
            raw: vk::Pipeline::null(),
            layout: vk::PipelineLayout::null(),
            bindings: vk::DescriptorSetLayout::null(),
            interface,
            device: device.clone(),
        };
        inner.bindings = create_bindings(device, &inner.interface)?;
        inner.layout = create_layout(device, inner.bindings, &inner.interface)?;
        inner.raw = create_pipeline(device, inner.layout, spec, &code)?;
        Ok(Self(Arc::new(inner)))
    }

    pub fn label(&self) -> &str {
        &self.0.label
    }

    pub fn interface(&self) -> &ComputeInterface {
        &self.0.interface
    }

    pub(crate) fn raw(&self) -> vk::Pipeline {
        self.0.raw
    }

    pub(crate) fn layout(&self) -> vk::PipelineLayout {
        self.0.layout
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

fn shader_error(spec: &ComputeSpec<'_>, reason: impl std::fmt::Display) -> GpuError {
    GpuError::Shader {
        label: spec.label.to_owned(),
        fault: reason.to_string().into(),
    }
}

/// Переводит шейдер на язык Vulkan.
fn compile(spec: &ComputeSpec<'_>, author: Author) -> Result<(Vec<u32>, ComputeInterface)> {
    let mut module = parsed(spec.label, spec.wgsl)?;
    keep_storage_coherent(&mut module, spec.entry);
    let info = valid::Validator::new(
        valid::ValidationFlags::all(),
        // Числа половинной точности внутри слова: их распаковка есть в любом Vulkan.
        valid::Capabilities::IMMEDIATES
            | valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32
            | valid::Capabilities::MEMORY_DECORATION_COHERENT,
    )
    .validate(&module)
    .map_err(|error| invalid(spec.label, spec.wgsl, &error))?;
    let interface = ComputeInterface::read(&module).map_err(|reason| shader_error(spec, reason))?;
    let options = spv::Options {
        // Счётчик-предохранитель в каждом цикле мешает драйверу разворачивать циклы. Число
        // повторов у наших вычислений задано заранее, а у чужих счётчик ставит тот, кто собирает их текст.
        force_loop_bounding: false,
        bounds_check_policies: match author {
            Author::Us => BoundsCheckPolicies::default(),
            Author::Stranger => kept_inside(),
        },
        ..Default::default()
    };
    let entry = spv::PipelineOptions {
        shader_stage: ShaderStage::Compute,
        entry_point: spec.entry.to_owned(),
    };
    let code = spv::write_vec(&module, &info, &options, Some(&entry))
        .map_err(|error| shader_error(spec, error))?;
    Ok((drop_workgroup_layout(&code), interface))
}

fn create_bindings(
    device: &Device,
    interface: &ComputeInterface,
) -> Result<vk::DescriptorSetLayout> {
    let kinds = (0..interface.textures)
        .map(|_| vk::DescriptorType::SAMPLED_IMAGE)
        .chain(
            interface
                .buffers
                .iter()
                .map(|_| vk::DescriptorType::STORAGE_BUFFER),
        );
    let bindings: Vec<_> = (0u32..)
        .zip(kinds)
        .map(|(number, kind)| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(number)
                .descriptor_type(kind)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
        })
        .collect();
    let info = vk::DescriptorSetLayoutCreateInfo::default()
        .flags(vk::DescriptorSetLayoutCreateFlags::PUSH_DESCRIPTOR_KHR)
        .bindings(&bindings);
    // SAFETY: устройство живо; освобождает `Inner::drop`.
    unsafe { device.raw.create_descriptor_set_layout(&info, None) }.stage("входы шейдера")
}

fn create_layout(
    device: &Device,
    bindings: vk::DescriptorSetLayout,
    interface: &ComputeInterface,
) -> Result<vk::PipelineLayout> {
    let layouts = [bindings];
    let ranges = [vk::PushConstantRange::default()
        .stage_flags(vk::ShaderStageFlags::COMPUTE)
        .size(interface.parameter_bytes)];
    let mut info = vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts);
    if interface.parameter_bytes > 0 {
        info = info.push_constant_ranges(&ranges);
    }
    // SAFETY: то же.
    unsafe { device.raw.create_pipeline_layout(&info, None) }.stage("входы конвейера")
}

fn create_pipeline(
    device: &Device,
    layout: vk::PipelineLayout,
    spec: &ComputeSpec<'_>,
    code: &[u32],
) -> Result<vk::Pipeline> {
    let entry = CString::new(spec.entry).map_err(|error| shader_error(spec, error))?;
    let info = vk::ShaderModuleCreateInfo::default().code(code);
    // SAFETY: код собран и проверен naga.
    let module =
        unsafe { device.raw.create_shader_module(&info, None) }.stage("загрузка шейдера")?;
    let info = vk::ComputePipelineCreateInfo::default()
        .stage(
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::COMPUTE)
                .module(module)
                .name(&entry),
        )
        .layout(layout);
    // SAFETY: описания живы до конца вызова; конвейер освобождает `Inner::drop`, а модуль
    // нужен драйверу только на время сборки.
    let created = unsafe {
        let created = device
            .raw
            .create_compute_pipelines(vk::PipelineCache::null(), &[info], None);
        device.raw.destroy_shader_module(module, None);
        created
    };
    match created {
        Ok(pipelines) => pipelines
            .first()
            .copied()
            .ok_or_else(|| shader_error(spec, "драйвер не вернул конвейер")),
        Err((_, code)) => Err(GpuError::vulkan("сборка конвейера", code)),
    }
}

/// Одно вычисление.
#[derive(Clone, Copy)]
pub struct Dispatch<'a> {
    pub pipeline: &'a ComputePipeline,
    /// Доступны только в записи кадра: чистые вычисления работают с буферами.
    pub textures: &'a [&'a Texture],
    pub buffers: &'a [&'a Buffer],
    pub parameters: &'a [u8],
    /// Сколько групп запустить по каждой оси.
    pub groups: [u32; 3],
}

/// Чистые вычисления текстур не читают: приводить их в нужное состояние умеет только запись кадра.
pub(crate) fn refuse_textures(work: &Dispatch<'_>) -> Result<()> {
    if work.textures.is_empty() {
        return Ok(());
    }
    Err(GpuError::failed(
        "вычисление",
        "текстуры читает только запись кадра",
    ))
}

/// Запись из одних вычислений: идёт фоновой полосой или полосой звука и не задерживает кадр. Порядок между
/// вычислениями расставляется сам, по тому, какие буферы каждое читает и пишет.
#[must_use = "без submit видеокарта ничего не посчитает"]
pub struct Computation(Tape);

impl Computation {
    pub fn gpu(&self) -> &Gpu {
        self.0.gpu()
    }

    /// Держит `resource` до тех пор, пока видеокарта не выполнит запись.
    pub fn keep(&mut self, resource: impl Any + Send) {
        self.0.keep(resource);
    }

    /// Начать только после этой работы, даже если она идёт другой полосой: так
    /// вычисление получает буфер, который готовит запись кадра.
    pub fn after(&mut self, submission: Submission) {
        self.0.after(submission);
    }

    pub fn begin_span(&mut self, label: &str) -> OpenSpan {
        self.0.begin_span(label)
    }

    pub fn end_span(&mut self, span: OpenSpan) {
        self.0.end_span(span);
    }

    pub fn dispatch(&mut self, work: &Dispatch<'_>) -> Result<()> {
        refuse_textures(work)?;
        self.0.dispatch(work)
    }

    pub(crate) fn run_together(&mut self, steps: &[Step]) {
        self.0.run_together(steps);
    }

    /// Кладёт данные процессора в буфер видеокарты через новый промежуточный. Данные, которые идут потоком,
    /// процессор пишет сразу на место: [`crate::HostInput`].
    pub fn write(&mut self, to: Slice<'_>, bytes: &[u8]) -> Result<()> {
        let reason = TransferReason::Resource(to.buffer.purpose());
        let source = Buffer::filled(self.0.gpu().device(), reason, &[bytes])?;
        let from = Slice {
            buffer: &source,
            offset: 0,
        };
        self.0.copy(from, to, bytes.len() as u64)
    }

    pub fn copy(&mut self, from: Slice<'_>, to: Slice<'_>, bytes: u64) -> Result<()> {
        self.0.copy(from, to, bytes)
    }

    /// Заполняет буфер нулями.
    pub fn clear(&mut self, buffer: &Buffer) {
        self.0.clear(buffer);
    }

    /// Заказывает копию для процессора: редкие числа. Кадры так не читаем, а то, что нужно постоянно, шейдер пишет
    /// сам: [`crate::HostOutput`].
    pub fn download(&mut self, from: Slice<'_>, bytes: u64) -> Result<Download> {
        Download::order(&mut self.0, from, bytes)
    }

    pub fn submit(self) -> Result<Submission> {
        self.0.submit(None)
    }
}

/// Заказанная копия буфера для процессора.
pub struct Download {
    buffer: Buffer,
    bytes: usize,
}

impl Download {
    pub(crate) fn order(tape: &mut Tape, from: Slice<'_>, bytes: u64) -> Result<Self> {
        let target = Buffer::for_reading(tape.gpu().device(), bytes as usize)?;
        let to = Slice {
            buffer: &target,
            offset: 0,
        };
        tape.copy(from, to, bytes)?;
        tape.show_to_processor();
        tape.note_copy(
            TransferDirection::FromCard,
            TransferReason::Resource(from.buffer.purpose()),
            bytes,
        );
        Ok(Self {
            buffer: target,
            bytes: bytes as usize,
        })
    }

    /// Байты, если видеокарта уже закончила запись. Не ждёт: годится потоку окна.
    pub fn read_if_ready(&self, gpu: &Gpu, ordered_in: Submission) -> Result<Option<&[u8]>> {
        if !gpu.is_finished(ordered_in)? {
            return Ok(None);
        }
        Ok(Some(&self.buffer.bytes()?[..self.bytes]))
    }

    /// Ждёт запись, в которой копия заказана, и отдаёт байты.
    pub fn read(&self, gpu: &Gpu, ordered_in: Submission, timeout: Duration) -> Result<&[u8]> {
        gpu.wait(ordered_in, timeout)?;
        Ok(&self.buffer.bytes()?[..self.bytes])
    }
}

impl Gpu {
    pub fn create_compute_pipeline(&self, spec: &ComputeSpec<'_>) -> Result<ComputePipeline> {
        self.while_building(spec.label, || {
            ComputePipeline::create(self.device(), spec, Author::Us)
        })
    }

    /// То же для кода из папки пользователя: выйти за край буфера он не может. Бесконечные циклы ограничивает тот, кто
    /// собирает текст.
    pub fn create_guarded_compute_pipeline(
        &self,
        spec: &ComputeSpec<'_>,
    ) -> Result<ComputePipeline> {
        self.while_building(spec.label, || {
            ComputePipeline::create(self.device(), spec, Author::Stranger)
        })
    }

    /// Буфер в видеопамяти. Содержимого в нём нет: сначала его надо записать или очистить.
    /// Им пользуются все полосы.
    pub fn create_storage(&self, purpose: Purpose, bytes: u64) -> Result<Buffer> {
        Buffer::storage(self.device(), purpose, bytes)
    }

    /// Начинает запись вычислений для фоновой полосы.
    pub fn computation(&self) -> Result<Computation> {
        self.tape(Lane::Background).map(Computation)
    }

    /// Начинает запись вычислений для полосы звука. Какая очередь ей досталась — в [`Gpu::lane_seat`].
    pub fn sound_computation(&self) -> Result<Computation> {
        self.tape(Lane::Sound).map(Computation)
    }
}
