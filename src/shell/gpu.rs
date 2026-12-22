//! GPU-часть окна: surface, устройство и вывод одного кадра egui.
//!
//! Видео сюда приходит обычной текстурой egui, поэтому отдельного видеопрохода нет.
//! Кадр двухфазный: сначала записываем команды, затем отправляем. Незавершённый кадр
//! можно отбросить, и рендер останется в рабочем состоянии.
use crate::gpu_textures::GpuTextures;
use anyhow::{Context, Result};
use media_engine::gpu::GpuContext;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use winit::window::Window;

/// Сколько кадров разрешено держать в очереди показа: меньше — отзывчивее интерфейс.
const MAX_FRAME_LATENCY: u32 = 2;

/// Почему кадр не дошёл до экрана. От причины зависит, повторять ли его.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FrameDropReason {
    /// Окно свёрнуто: рисовать некуда.
    ZeroSizedTarget,
    /// Окно полностью закрыто другим окном.
    SurfaceOccluded,
    SurfaceTimeout,
    SurfaceLost,
    SurfaceValidation,
    /// Surface устарела, и пересоздание не помогло.
    SurfaceOutdatedRecoveryFailed,
}

/// Потеря видеокарты, о которой сообщил драйвер.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct GpuDeviceLost {
    pub(super) reason: wgpu::DeviceLostReason,
    pub(super) message: String,
}

/// Готовая геометрия интерфейса на один кадр.
pub(super) struct UiFrame {
    pub(super) paint_jobs: Vec<egui::ClippedPrimitive>,
    pub(super) textures_delta: egui::TexturesDelta,
    pub(super) size_in_pixels: [u32; 2],
    pub(super) pixels_per_point: f32,
}

/// Итог записи кадра. Ни один вариант ещё не означает отправку на видеокарту.
pub(super) enum EncodeOutcome<'frame> {
    Encoded(Box<EncodedFrame<'frame>>),
    Dropped(FrameDropReason),
    Failed(String),
}

/// Записанный, но не отправленный кадр. Уничтожение означает отказ от кадра.
#[must_use = "Кадр нужно отправить через submit либо явно отбросить"]
pub(super) struct EncodedFrame<'frame> {
    window: &'frame Window,
    surface_texture: wgpu::SurfaceTexture,
    pending: PendingFrame<'frame>,
}

/// Команды и текстуры, которые надо освободить и после отправки, и при отказе.
struct PendingFrame<'frame> {
    renderer: &'frame mut Renderer,
    command_buffers: Vec<wgpu::CommandBuffer>,
    textures_delta: Option<egui::TexturesDelta>,
}

/// Единственный владелец видеокарты и рендера egui.
pub(super) struct Renderer {
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,
    /// Устройство и очередь: движок получает копию и работает на той же видеокарте.
    gpu: GpuContext,
    /// Рендер интерфейса общий с приложением: оно регистрирует в нём кадры видео.
    textures: Arc<GpuTextures>,
    /// Сюда драйвер пишет из своего потока, поэтому нужен общий замок.
    device_lost: Arc<Mutex<Option<GpuDeviceLost>>>,
}

/// egui смешивает цвета сам и ждёт обычный 8-битный формат без sRGB-преобразования.
fn choose_surface_format(formats: &[wgpu::TextureFormat]) -> Result<wgpu::TextureFormat> {
    const PREFERRED: [wgpu::TextureFormat; 4] = [
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Bgra8UnormSrgb,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ];
    PREFERRED
        .into_iter()
        .find(|format| formats.contains(format))
        .or_else(|| formats.first().copied())
        .context("Видеокарта не предложила ни одного формата окна")
}

impl Renderer {
    pub(super) fn new(window: Arc<Window>) -> Result<Self> {
        pollster::block_on(Self::create(window))
    }

    async fn create(window: Arc<Window>) -> Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface = instance
            .create_surface(window.clone())
            .context("Не удалось создать surface для окна")?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                // Нужны настоящие лимиты видеокарты, а не округлённые для браузеров.
                apply_limit_buckets: false,
            })
            .await
            .context("Не удалось получить видеокарту. Проверьте драйверы Vulkan")?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("fasticut device"),
                // Без них кадры декодера пришлось бы гонять через процессор.
                required_features: media_engine::gpu::required_features(),
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
            })
            .await
            .context("Видеокарта не подходит: нужен Vulkan с передачей кадров через DMA-BUF")?;
        let device_lost = Arc::new(Mutex::new(None));
        let lost_state = device_lost.clone();
        device.set_device_lost_callback(move |reason, message| match lost_state.lock() {
            Ok(mut state) => *state = Some(GpuDeviceLost { reason, message }),
            Err(_) => eprintln!("GPU device lost ({reason:?}): {message}"),
        });
        let capabilities = surface.get_capabilities(&adapter);
        let size = window.inner_size();
        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: choose_surface_format(&capabilities.formats)?,
            width: size.width.max(1),
            height: size.height.max(1),
            // Fifo обязан поддерживать любой драйвер; он же не даёт разрывов кадра.
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: if capabilities
                .alpha_modes
                .contains(&wgpu::CompositeAlphaMode::Opaque)
            {
                wgpu::CompositeAlphaMode::Opaque
            } else {
                wgpu::CompositeAlphaMode::Auto
            },
            view_formats: Vec::new(),
            desired_maximum_frame_latency: MAX_FRAME_LATENCY,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &surface_config);
        let egui = egui_wgpu::Renderer::new(
            &device,
            surface_config.format,
            egui_wgpu::RendererOptions {
                depth_stencil_format: None,
                msaa_samples: 1,
                ..Default::default()
            },
        );
        let textures = Arc::new(GpuTextures::new(device.clone(), egui));
        Ok(Self {
            surface,
            surface_config,
            gpu: GpuContext::new(device, queue),
            textures,
            device_lost,
        })
    }

    /// Видеокарта для движка: та же, что рисует окно, поэтому кадры не копируются.
    pub(super) fn engine_context(&self) -> GpuContext {
        self.gpu.clone()
    }

    pub(super) fn textures(&self) -> Arc<GpuTextures> {
        self.textures.clone()
    }

    /// Наибольшая сторона текстуры: egui по ней ограничивает атлас шрифтов.
    pub(super) fn max_texture_side(&self) -> usize {
        self.gpu.device.limits().max_texture_dimension_2d as usize
    }

    /// Нулевой размер означает свёрнутое окно: прежнюю настройку не трогаем.
    pub(super) fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.surface_config.width = width;
        self.surface_config.height = height;
        self.configure_surface();
    }

    /// Настраивает поверхность окна. wgpu требует пустую очередь видеокарты, поэтому потоки
    /// движка на это время ждут: кадр, отправленный посреди настройки, уронил бы программу.
    fn configure_surface(&self) {
        let _quiet = self.gpu.quiet();
        self.surface
            .configure(&self.gpu.device, &self.surface_config);
    }

    pub(super) fn device_lost_state(&self) -> Result<Option<GpuDeviceLost>> {
        self.device_lost
            .lock()
            .map(|state| state.clone())
            .map_err(|_| anyhow::anyhow!("Состояние видеокарты недоступно после паники драйвера"))
    }

    /// Ждёт уже отправленную работу, чтобы окно не разрушилось под ней.
    pub(super) fn wait_for_gpu_idle(&self, timeout: Duration) -> Result<()> {
        if let Some(lost) = self.device_lost_state()? {
            anyhow::bail!("GPU device lost: {:?}: {}", lost.reason, lost.message);
        }
        self.gpu
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(timeout),
            })
            .map(|_| ())
            .map_err(|error| anyhow::anyhow!("Видеокарта не завершила работу: {error}"))
    }

    /// Освобождает текстуры, которые egui больше не использует.
    fn free_textures(&mut self, mut delta: egui::TexturesDelta) {
        let mut egui = self.textures.renderer();
        for id in &delta.free {
            egui.free_texture(id);
        }
        drop(egui);
        // Обе части уже применены; egui в отладочной сборке требует явной очистки.
        delta.clear();
    }

    /// Шрифты и значки интерфейса; кадры видео этим путём не ходят.
    fn upload_textures(&self, delta: &egui::TexturesDelta) {
        let mut egui = self.textures.renderer();
        for (id, deltas) in &delta.set {
            for delta in deltas {
                egui.update_texture(&self.gpu.device, &self.gpu.queue, *id, delta);
            }
        }
    }

    /// Записывает команды кадра. Изменения текстур применяются даже при отказе:
    /// egui повторно их не пришлёт.
    pub(super) fn encode_frame<'frame>(
        &'frame mut self,
        window: &'frame Window,
        frame: UiFrame,
    ) -> EncodeOutcome<'frame> {
        self.upload_textures(&frame.textures_delta);
        if frame.size_in_pixels.contains(&0) {
            self.free_textures(frame.textures_delta);
            return EncodeOutcome::Dropped(FrameDropReason::ZeroSizedTarget);
        }
        if !frame.pixels_per_point.is_finite() || frame.pixels_per_point <= 0.0 {
            self.free_textures(frame.textures_delta);
            return EncodeOutcome::Failed("Недопустимый масштаб интерфейса".into());
        }
        // Размер окна может измениться раньше события Resized, особенно в XWayland.
        if [self.surface_config.width, self.surface_config.height] != frame.size_in_pixels {
            self.resize(frame.size_in_pixels[0], frame.size_in_pixels[1]);
        }
        let surface_texture = match self.acquire_surface() {
            Ok(texture) => texture,
            Err(reason) => {
                self.free_textures(frame.textures_delta);
                return EncodeOutcome::Dropped(reason);
            }
        };
        let command_buffers = self.record_commands(&surface_texture, &frame);
        EncodeOutcome::Encoded(Box::new(EncodedFrame {
            window,
            surface_texture,
            pending: PendingFrame {
                renderer: self,
                command_buffers,
                textures_delta: Some(frame.textures_delta),
            },
        }))
    }

    /// Берёт следующую картинку окна; устаревшую surface настраивает заново один раз.
    fn acquire_surface(&self) -> Result<wgpu::SurfaceTexture, FrameDropReason> {
        use wgpu::CurrentSurfaceTexture as Acquired;
        match self.surface.get_current_texture() {
            Acquired::Success(texture) | Acquired::Suboptimal(texture) => Ok(texture),
            Acquired::Outdated => {
                self.configure_surface();
                match self.surface.get_current_texture() {
                    Acquired::Success(texture) | Acquired::Suboptimal(texture) => Ok(texture),
                    _ => Err(FrameDropReason::SurfaceOutdatedRecoveryFailed),
                }
            }
            Acquired::Lost => {
                // Этот кадр потерян, но следующий попадёт уже в настроенную surface.
                self.configure_surface();
                Err(FrameDropReason::SurfaceLost)
            }
            Acquired::Timeout => Err(FrameDropReason::SurfaceTimeout),
            Acquired::Occluded => Err(FrameDropReason::SurfaceOccluded),
            Acquired::Validation => Err(FrameDropReason::SurfaceValidation),
        }
    }

    fn record_commands(
        &mut self,
        surface_texture: &wgpu::SurfaceTexture,
        frame: &UiFrame,
    ) -> Vec<wgpu::CommandBuffer> {
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: frame.size_in_pixels,
            pixels_per_point: frame.pixels_per_point,
        };
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ui frame encoder"),
            });
        let mut egui = self.textures.renderer();
        let mut command_buffers = egui.update_buffers(
            &self.gpu.device,
            &self.gpu.queue,
            &mut encoder,
            &frame.paint_jobs,
            &screen,
        );
        let view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ui pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    // Под интерфейсом ничего нет: начинаем с чистого чёрного кадра.
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        egui.render(&mut pass.forget_lifetime(), &frame.paint_jobs, &screen);
        command_buffers.push(encoder.finish());
        command_buffers
    }
}

impl EncodedFrame<'_> {
    /// Отправляет команды и показывает кадр. Ошибка опроса видеокарты не скрывается.
    pub(super) fn submit(self) -> Result<()> {
        let Self {
            window,
            surface_texture,
            mut pending,
        } = self;
        pending
            .renderer
            .gpu
            .queue
            .submit(pending.command_buffers.drain(..));
        if let Some(delta) = pending.textures_delta.take() {
            pending.renderer.free_textures(delta);
        }
        pending.renderer.textures.release_retired();
        let polled = pending.renderer.gpu.device.poll(wgpu::PollType::Poll);
        window.pre_present_notify();
        pending.renderer.gpu.queue.present(surface_texture);
        polled
            .map(|_| ())
            .map_err(|error| anyhow::anyhow!("GPU poll failed after submitted frame: {error}"))
    }
}

impl Drop for PendingFrame<'_> {
    fn drop(&mut self) {
        // Сначала команды, затем текстуры, на которые они ссылаются.
        self.command_buffers.clear();
        if let Some(delta) = self.textures_delta.take() {
            self.renderer.free_textures(delta);
        }
    }
}
