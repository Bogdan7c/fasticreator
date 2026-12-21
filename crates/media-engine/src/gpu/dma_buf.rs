//! Общая видеопамять FFmpeg и wgpu. Пиксели не копируются: обе стороны видят
//! одну и ту же поверхность через дескриптор DMA-BUF.
use super::GpuContext;
use crate::{
    error::{EngineError, Result},
    timeline::PixelSize,
};
use ash::vk;
use ffmpeg_next::{Error, ffi::*, frame};
use std::os::fd::{BorrowedFd, OwnedFd};
use wgpu::hal::{self, vulkan::Api as Vulkan};

/// Для чего нужна поверхность.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SurfaceAccess {
    /// Кадр декодера читает шейдер.
    Sample,
    /// Шейдер рисует кадр для кодера.
    Render,
}

/// Поверхность FFmpeg, видимая как текстуры wgpu: яркость и цветность отдельно.
/// Пока значение живо, FFmpeg не отдаст поверхность под другой кадр.
pub(crate) struct SharedSurface {
    pub(crate) planes: Vec<wgpu::Texture>,
    /// Полный размер поверхности: декодер округляет его вверх, видимый кадр может быть меньше.
    pub(crate) allocated: PixelSize,
    /// Держит экспорт поверхности и сам исходный кадр.
    _mapping: frame::Video,
}

// SAFETY: после импорта кадр только хранится и освобождается; счётчики FFmpeg атомарны.
unsafe impl Send for SharedSurface {}
// SAFETY: через общую ссылку доступны только текстуры wgpu, они сами потокобезопасны.
unsafe impl Sync for SharedSurface {}

fn gpu_error(stage: &str, reason: impl std::fmt::Display) -> EngineError {
    EngineError::Gpu(format!("{stage}: {reason}"))
}

/// Код формата DRM из четырёх символов.
const fn fourcc(code: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*code)
}

fn plane_format(drm_format: u32) -> Option<wgpu::TextureFormat> {
    const R8: u32 = fourcc(b"R8  ");
    const GR88: u32 = fourcc(b"GR88");
    const R16: u32 = fourcc(b"R16 ");
    const GR1616: u32 = fourcc(b"GR32");
    match drm_format {
        R8 => Some(wgpu::TextureFormat::R8Unorm),
        GR88 => Some(wgpu::TextureFormat::Rg8Unorm),
        R16 => Some(wgpu::TextureFormat::R16Unorm),
        GR1616 => Some(wgpu::TextureFormat::Rg16Unorm),
        _ => None,
    }
}

impl SharedSurface {
    /// Открывает кадр VAAPI для wgpu. FFmpeg перед экспортом дожидается конца декодирования.
    pub(crate) fn import(
        gpu: &GpuContext,
        surface: &frame::Video,
        access: SurfaceAccess,
    ) -> Result<Self> {
        let mut mapping = frame::Video::empty();
        let flags = match access {
            SurfaceAccess::Sample => AV_HWFRAME_MAP_READ,
            SurfaceAccess::Render => AV_HWFRAME_MAP_WRITE,
        };
        // SAFETY: целевой кадр пуст, исходный жив; экспорт хранит ссылку на исходный.
        let status = unsafe {
            (*mapping.as_mut_ptr()).format = AVPixelFormat::AV_PIX_FMT_DRM_PRIME as i32;
            av_hwframe_map(mapping.as_mut_ptr(), surface.as_ptr(), flags as i32)
        };
        if status < 0 {
            return Err(gpu_error("экспорт кадра", Error::from(status)));
        }
        // SAFETY: для DRM_PRIME первый указатель данных — описание поверхности,
        // живое вместе с кадром.
        let description = unsafe { &*(*mapping.as_ptr()).data[0].cast::<AVDRMFrameDescriptor>() };
        let allocated = allocated_size(surface);
        let layer_count = description.nb_layers as usize;
        let mut planes = Vec::with_capacity(layer_count);
        for (index, layer) in description.layers[..layer_count].iter().enumerate() {
            let format = plane_format(layer.format).ok_or_else(|| {
                gpu_error(
                    "импорт кадра",
                    format!("неизвестный формат {:#x}", layer.format),
                )
            })?;
            // Цветность в 4:2:0 вдвое меньше яркости по обеим сторонам.
            let divisor = if index == 0 { 1 } else { 2 };
            let plane = layer.planes[0];
            let object = description.objects[plane.object_index as usize];
            planes.push(import_plane(
                gpu,
                PlaneImport {
                    fd: object.fd,
                    modifier: object.format_modifier,
                    offset: plane.offset as u64,
                    pitch: plane.pitch as u64,
                    format,
                    width: allocated.width.div_ceil(divisor),
                    height: allocated.height.div_ceil(divisor),
                },
                access,
            )?);
        }
        transfer_ownership(gpu, &planes, access, Direction::Acquire)?;
        Ok(Self {
            planes,
            allocated,
            _mapping: mapping,
        })
    }

    /// Отдаёт нарисованную поверхность кодеру и ждёт, пока видеокарта её допишет.
    pub(crate) fn release_to_encoder(self, gpu: &GpuContext) -> Result<()> {
        transfer_ownership(gpu, &self.planes, SurfaceAccess::Render, Direction::Release)?;
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map(|_| ())
            .map_err(|error| gpu_error("ожидание видеокарты", error))
    }
}

/// Vulkan обязан видеть поверхность в том размере, в котором её создал драйвер видео.
fn allocated_size(surface: &frame::Video) -> PixelSize {
    // SAFETY: у аппаратного кадра контекст кадров живёт вместе с самим кадром.
    unsafe {
        let context = (*surface.as_ptr()).hw_frames_ctx;
        if context.is_null() {
            return PixelSize {
                width: surface.width(),
                height: surface.height(),
            };
        }
        let frames = (*context).data.cast::<AVHWFramesContext>();
        PixelSize {
            width: (*frames).width.max(1) as u32,
            height: (*frames).height.max(1) as u32,
        }
    }
}

struct PlaneImport {
    fd: i32,
    modifier: u64,
    offset: u64,
    pitch: u64,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
}

fn import_plane(
    gpu: &GpuContext,
    plane: PlaneImport,
    access: SurfaceAccess,
) -> Result<wgpu::Texture> {
    let (usage, hal_usage, state) = match access {
        SurfaceAccess::Sample => (
            wgpu::TextureUsages::TEXTURE_BINDING,
            wgpu::TextureUses::RESOURCE,
            wgpu::TextureUses::RESOURCE,
        ),
        SurfaceAccess::Render => (
            wgpu::TextureUsages::RENDER_ATTACHMENT,
            wgpu::TextureUses::COLOR_TARGET,
            wgpu::TextureUses::COLOR_TARGET,
        ),
    };
    let size = wgpu::Extent3d {
        width: plane.width,
        height: plane.height,
        depth_or_array_layers: 1,
    };
    // SAFETY: дескриптор жив, пока жив экспорт кадра; Vulkan получает собственную копию.
    let fd: OwnedFd = unsafe { BorrowedFd::borrow_raw(plane.fd) }
        .try_clone_to_owned()
        .map_err(|error| gpu_error("копия дескриптора", error))?;
    // SAFETY: устройство wgpu живо на время вызова и не уничтожается вручную.
    let hal_device = unsafe { gpu.device.as_hal::<Vulkan>() }
        .ok_or_else(|| gpu_error("импорт кадра", "интерфейс работает не на Vulkan"))?;
    // SAFETY: шаг, смещение и модификатор взяты из описания этого же дескриптора.
    let hal_texture = unsafe {
        hal_device.texture_from_dmabuf_fd(
            fd,
            &hal::TextureDescriptor {
                label: Some("shared video plane"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: plane.format,
                usage: hal_usage,
                memory_flags: hal::MemoryFlags::empty(),
                view_formats: Vec::new(),
            },
            plane.modifier,
            plane.pitch,
            plane.offset,
        )
    }
    .map_err(|error| gpu_error("импорт кадра", error))?;
    drop(hal_device);
    // SAFETY: текстура создана этим устройством по тому же описанию; в состояние `state`
    // её переводит `transfer_ownership` до первого использования.
    Ok(unsafe {
        gpu.device.create_texture_from_hal::<Vulkan>(
            hal_texture,
            &wgpu::TextureDescriptor {
                label: Some("shared video plane"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: plane.format,
                usage,
                view_formats: &[],
            },
            state,
        )
    })
}

#[derive(Clone, Copy)]
enum Direction {
    /// Забираем поверхность у декодера или кодера.
    Acquire,
    /// Возвращаем кодеру.
    Release,
}

/// Официальная передача владения поверхностью между FFmpeg и нашим устройством.
/// Без неё драйвер вправе считать содержимое неопределённым.
fn transfer_ownership(
    gpu: &GpuContext,
    planes: &[wgpu::Texture],
    access: SurfaceAccess,
    direction: Direction,
) -> Result<()> {
    let (own_layout, own_access, own_stage) = match access {
        SurfaceAccess::Sample => (
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            vk::AccessFlags::SHADER_READ,
            vk::PipelineStageFlags::FRAGMENT_SHADER,
        ),
        SurfaceAccess::Render => (
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
        ),
    };
    // SAFETY: читаем только номер семейства очередей живого устройства.
    let own_family = unsafe { gpu.device.as_hal::<Vulkan>() }
        .ok_or_else(|| gpu_error("передача кадра", "интерфейс работает не на Vulkan"))?
        .queue_family_index();
    let mut barriers = Vec::with_capacity(planes.len());
    for plane in planes {
        // SAFETY: берём только номер изображения; текстура жива до конца функции.
        let image = unsafe { plane.as_hal::<Vulkan>().map(|texture| texture.raw_handle()) }
            .ok_or_else(|| gpu_error("передача кадра", "текстура не Vulkan"))?;
        let barrier = vk::ImageMemoryBarrier::default()
            .image(image)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        barriers.push(match direction {
            Direction::Acquire => barrier
                .src_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                .dst_queue_family_index(own_family)
                .old_layout(vk::ImageLayout::GENERAL)
                .new_layout(own_layout)
                .dst_access_mask(own_access),
            Direction::Release => barrier
                .src_queue_family_index(own_family)
                .dst_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                .old_layout(own_layout)
                .new_layout(vk::ImageLayout::GENERAL)
                .src_access_mask(own_access),
        });
    }
    let (source_stage, target_stage) = match direction {
        Direction::Acquire => (vk::PipelineStageFlags::TOP_OF_PIPE, own_stage),
        Direction::Release => (own_stage, vk::PipelineStageFlags::BOTTOM_OF_PIPE),
    };
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("video ownership transfer"),
        });
    // SAFETY: в буфер команд добавляется один барьер над живыми изображениями;
    // сам буфер завершает wgpu.
    let recorded = unsafe {
        encoder.as_hal_mut::<Vulkan, _, _>(|hal_encoder| {
            let (Some(hal_encoder), Some(hal_device)) =
                (hal_encoder, gpu.device.as_hal::<Vulkan>())
            else {
                return false;
            };
            hal_device.raw_device().cmd_pipeline_barrier(
                hal_encoder.raw_handle(),
                source_stage,
                target_stage,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &barriers,
            );
            true
        })
    };
    if !recorded {
        return Err(gpu_error(
            "передача кадра",
            "интерфейс работает не на Vulkan",
        ));
    }
    gpu.queue.submit([encoder.finish()]);
    Ok(())
}
