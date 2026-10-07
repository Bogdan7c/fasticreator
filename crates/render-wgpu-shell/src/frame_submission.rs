//! Двухфазный GPU-кадр: запись команд не подтверждает отправку или завершение.
//! Token заимствует renderer, поэтому resize/reconfigure невозможен до submit/abort.
use super::*;

/// Результат записи; ни один вариант ещё не подтверждает GPU submit.
pub enum RenderEncodeOutcome<'frame> {
    /// Команды готовы, но GPU ещё не получил submit этого кадра.
    Encoded(Box<EncodedFrame<'frame>>),
    /// Surface/target не готов; video lease остаётся pre-submit.
    Dropped(RenderFrameDropReason),
    /// Ошибка записи до submit; вызывающий сохраняет cause и отменяет pending lease.
    Failed(RenderFrameFailure),
}

/// Подготовленный кадр. Drop означает abort, а не submitted lease.
#[must_use = "Кадр нужно отправить через submit либо явно отбросить"]
pub struct EncodedFrame<'frame> {
    window: &'frame Window,
    /// Acquired texture принадлежит кадру по построению: `submit` забирает его
    /// деструктуризацией, поэтому состояния «texture уже отдан» не существует.
    surface_texture: wgpu::SurfaceTexture,
    /// Ресурсы, которые обязан освободить abort; сам несёт `Drop`.
    pending: PendingFrameResources<'frame>,
    stages: RenderFrameStageTimings,
    renderer_started_at: Instant,
}

/// Renderer + неотправленные команды + atlas delta. Отдельный тип с `Drop`
/// нужен, чтобы `EncodedFrame` можно было разобрать по полям в `submit`
/// (тип с собственным `Drop` разбирать нельзя).
struct PendingFrameResources<'frame> {
    renderer: &'frame mut Renderer,
    command_buffers: Vec<wgpu::CommandBuffer>,
    textures_delta: Option<egui::TexturesDelta>,
}

/// Receipt выдаётся только после реального queue.submit; это ещё не completion.
pub struct RenderSubmission {
    /// Индекс реального submit для будущего completion ledger, не готовность команд.
    pub submission_index: wgpu::SubmissionIndex,
    /// Длительности завершённого shell submit/present вызова.
    pub timing: RenderFrameTiming,
    /// Poll failure после submit не должен превращаться в pre-submit abort.
    pub poll_error: Option<String>,
}

impl EncodedFrame<'_> {
    /// Единственная точка actual submit/present. Token потребляется ровно один раз.
    pub fn submit(self) -> RenderSubmission {
        let Self {
            window,
            surface_texture,
            mut pending,
            mut stages,
            renderer_started_at,
        } = self;
        let started = Instant::now();
        let submission_index = pending
            .renderer
            .gpu
            .queue
            .submit(pending.command_buffers.drain(..));
        stages.queue_submit = started.elapsed();
        if let Some(delta) = pending.textures_delta.take() {
            pending
                .renderer
                .egui_compositor
                .free_retired_textures(delta);
        }
        let started = Instant::now();
        let poll_error = pending
            .renderer
            .gpu
            .device
            .poll(wgpu::PollType::Poll)
            .err()
            .map(|error| error.to_string());
        stages.device_poll = started.elapsed();
        let started = Instant::now();
        window.pre_present_notify();
        stages.pre_present_notify = started.elapsed();
        let started = Instant::now();
        pending.renderer.gpu.queue.present(surface_texture);
        stages.surface_present = started.elapsed();
        RenderSubmission {
            submission_index,
            timing: RenderFrameTiming::new(stages, renderer_started_at.elapsed()),
            poll_error,
        }
    }
}

impl Drop for PendingFrameResources<'_> {
    fn drop(&mut self) {
        // При abort сначала уничтожаем команды, затем освобождаем retired atlas entries.
        // После submit оба поля уже пусты, поэтому Drop там ничего не делает.
        self.command_buffers.clear();
        if let Some(delta) = self.textures_delta.take() {
            self.renderer.egui_compositor.free_retired_textures(delta);
        }
    }
}

impl Renderer {
    /// Записывает полный кадр без submit. Surface errors сохраняют точную причину.
    pub fn encode_frame<'frame>(
        &'frame mut self,
        input: RenderFrameInput<'frame>,
    ) -> RenderEncodeOutcome<'frame> {
        let renderer_started_at = Instant::now();
        let RenderFrameInput {
            window,
            video_frame,
            egui_paint_jobs,
            egui_textures_delta,
            screen,
            video_viewport,
            video_exclusion_rects,
            window_corner_mask,
        } = input;
        let video_frame: Option<&WgpuRenderableFrame<'_>> = video_frame;
        let clamped_video_viewport = clamp_video_viewport_to_screen(video_viewport, &screen);
        let clamped_video_exclusion_rects =
            clamp_video_exclusion_rects_to_screen(video_exclusion_rects, &screen);
        let screen_descriptor = egui_wgpu::ScreenDescriptor {
            size_in_pixels: screen.size_in_pixels,
            pixels_per_point: screen.pixels_per_point,
        };

        // Загружаем новые/изменённые egui текстуры.
        // Retired-текстуры остаются живы до submit-а текущих paint jobs.
        let stage_started_at = Instant::now();
        self.egui_compositor.upload_changed_textures(
            &self.gpu.device,
            &self.gpu.queue,
            &egui_textures_delta,
        );
        let egui_texture_update_elapsed = stage_started_at.elapsed();

        // Delta нужно применить даже при отказе: следующий UI pass её не повторит.
        if screen.size_in_pixels.contains(&0) {
            self.egui_compositor
                .free_retired_textures(egui_textures_delta);
            return RenderEncodeOutcome::Dropped(RenderFrameDropReason::ZeroSizedTarget);
        }
        if !screen.pixels_per_point.is_finite() || screen.pixels_per_point <= 0.0 {
            self.egui_compositor
                .free_retired_textures(egui_textures_delta);
            return RenderEncodeOutcome::Failed(RenderFrameFailure::new(
                "Invalid UI pixels_per_point",
            ));
        }

        // Invalid input не меняет surface; валидный target согласуем до acquire.
        // Window::inner_size может обновиться раньше Resized, особенно в XWayland.
        if [
            self.gpu.surface_config.width,
            self.gpu.surface_config.height,
        ] != screen.size_in_pixels
        {
            self.gpu
                .resize(screen.size_in_pixels[0], screen.size_in_pixels[1]);
        }

        // Создаём command encoder для этого кадра
        let stage_started_at = Instant::now();
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame encoder"),
            });
        let encoder_creation_elapsed = stage_started_at.elapsed();

        // Обновляем egui буферы (vertex/index) перед рендерингом
        let stage_started_at = Instant::now();
        let egui_callback_command_buffers = self.egui_compositor.update_buffers(
            &self.gpu.device,
            &self.gpu.queue,
            &mut encoder,
            &egui_paint_jobs,
            &screen_descriptor,
        );
        let egui_buffer_update_elapsed = stage_started_at.elapsed();

        // Получаем surface texture для текущего кадра
        let stage_started_at = Instant::now();
        let surface_acquire_started_at = stage_started_at;
        let surface_texture_result = match self.gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => Ok(frame),
            wgpu::CurrentSurfaceTexture::Outdated => {
                // Surface был уничтожен и воссоздан (например, при смене монитора)
                self.gpu
                    .surface
                    .configure(&self.gpu.device, &self.gpu.surface_config);
                match self.gpu.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(frame)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => Ok(frame),
                    other => {
                        tracing::error!(
                            "Не удалось получить surface texture после reconfigure: {:?}",
                            other
                        );
                        Err(dropped_frame_after_surface_acquire(
                            RenderFrameDropReason::SurfaceOutdatedRecoveryFailed,
                            renderer_started_at,
                            surface_acquire_started_at,
                        ))
                    }
                }
            }
            wgpu::CurrentSurfaceTexture::Timeout => {
                // Таймаут — пропускаем кадр, не блокируем
                Err(dropped_frame_after_surface_acquire(
                    RenderFrameDropReason::SurfaceTimeout,
                    renderer_started_at,
                    surface_acquire_started_at,
                ))
            }
            wgpu::CurrentSurfaceTexture::Occluded => {
                // Окно скрыто другим окном — пропускаем кадр
                tracing::debug!("Surface occluded — skipping frame");
                Err(dropped_frame_after_surface_acquire(
                    RenderFrameDropReason::SurfaceOccluded,
                    renderer_started_at,
                    surface_acquire_started_at,
                ))
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                // Surface потерян: сначала пробуем штатный reconfigure текущей surface.
                // Если драйвер не восстановит surface, следующий redraw снова попадёт
                // сюда, и внешний lifecycle сможет пересоздать runtime через resumed/suspend.
                tracing::warn!("Surface lost — пробуем reconfigure");
                self.gpu
                    .surface
                    .configure(&self.gpu.device, &self.gpu.surface_config);
                Err(dropped_frame_after_surface_acquire(
                    RenderFrameDropReason::SurfaceLost,
                    renderer_started_at,
                    surface_acquire_started_at,
                ))
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                // Validation error при получении surface texture — пропускаем кадр
                tracing::warn!("Surface validation error — skipping frame");
                Err(dropped_frame_after_surface_acquire(
                    RenderFrameDropReason::SurfaceValidation,
                    renderer_started_at,
                    surface_acquire_started_at,
                ))
            }
        };
        let surface_texture = match surface_texture_result {
            Ok(surface_texture) => surface_texture,
            Err(dropped_frame) => {
                drop(encoder);
                drop(egui_callback_command_buffers);
                // Текущий encoder не будет submitted, поэтому его paint jobs больше
                // не удерживают retired-текстуры. Предыдущие submit-ы уже переданы wgpu.
                self.egui_compositor
                    .free_retired_textures(egui_textures_delta);
                return RenderEncodeOutcome::Dropped(dropped_frame);
            }
        };
        let surface_acquire_elapsed = stage_started_at.elapsed();

        let stage_started_at = Instant::now();
        let surface_view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let surface_view_creation_elapsed = stage_started_at.elapsed();

        self.video_renderer.resize(
            self.gpu.surface_config.width,
            self.gpu.surface_config.height,
        );

        let stage_started_at = Instant::now();
        match self.video_renderer.render_or_clear(WgpuVideoRenderInput {
            frame: video_frame,
            video_viewport: clamped_video_viewport,
            video_exclusion_rects: &clamped_video_exclusion_rects,
            target: &surface_view,
            encoder: &mut encoder,
            device: &self.gpu.device,
            queue: &self.gpu.queue,
        }) {
            Ok(_video_rendered) => {}
            Err(error) => {
                tracing::error!(error = %error, "Video render failed");
                drop(encoder);
                drop(egui_callback_command_buffers);
                // Encoder с egui paint jobs отбрасывается вместе с failed frame.
                self.egui_compositor
                    .free_retired_textures(egui_textures_delta);
                return RenderEncodeOutcome::Failed(RenderFrameFailure::new(error.to_string()));
            }
        }
        let video_render_elapsed = stage_started_at.elapsed();

        // Рендерим egui поверх видео.
        let stage_started_at = Instant::now();
        self.egui_compositor.render_overlay(
            &mut encoder,
            &surface_view,
            &egui_paint_jobs,
            &screen_descriptor,
        );
        let egui_render_elapsed = stage_started_at.elapsed();

        // Маска идёт строго последней: она одинаково обрезает video, egui и hover surfaces.
        let stage_started_at = Instant::now();
        if let Some(mask_renderer) = &self.window_corner_mask_renderer {
            mask_renderer.render(
                &self.gpu.queue,
                &mut encoder,
                &surface_view,
                [
                    self.gpu.surface_config.width,
                    self.gpu.surface_config.height,
                ],
                screen.pixels_per_point,
                window_corner_mask,
            );
        }
        let window_corner_mask_elapsed = stage_started_at.elapsed();

        let stages = RenderFrameStageTimings {
            egui_texture_update: egui_texture_update_elapsed,
            encoder_creation: encoder_creation_elapsed,
            egui_buffer_update: egui_buffer_update_elapsed,
            surface_acquire: surface_acquire_elapsed,
            surface_view_creation: surface_view_creation_elapsed,
            video_render: video_render_elapsed,
            egui_render: egui_render_elapsed,
            window_corner_mask: window_corner_mask_elapsed,
            ..Default::default()
        };
        RenderEncodeOutcome::Encoded(Box::new(EncodedFrame {
            window,
            surface_texture,
            pending: PendingFrameResources {
                renderer: self,
                command_buffers: egui_callback_command_buffers
                    .into_iter()
                    .chain(std::iter::once(encoder.finish()))
                    .collect(),
                textures_delta: Some(egui_textures_delta),
            },
            stages,
            renderer_started_at,
        }))
    }
}
