//! Bounded ApplicationHandler из pinned app_shell: startup, resize, compose, submit.
//! egui-winit переводит ввод один раз; app разрешает close лишь после save/drain.
use super::{
    WindowSettings,
    frame_policy::{DropAction, DroppedFramePolicy},
};
use crate::app::EditorApp;

/// Actual submit receipt отличается от кадра, пропущенного до отправки.
enum NativeFrameOutcome {
    // Receipt в Box: он заметно крупнее маркера Skipped (clippy::large_enum_variant).
    Submitted(Box<render_wgpu_shell::RenderSubmission>),
    Skipped,
}

#[cfg(all(test, target_os = "linux"))]
#[path = "gpu_tests.rs"]
mod gpu_tests;
use anyhow::{Context, Result};
use render_wgpu_shell::{
    RenderEncodeOutcome, RenderFrameInput, RenderScreenDescriptor, Renderer,
    SurfacePresentSettings, WindowCornerMask,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId},
};

/// Ошибка сохраняется до возврата run_app: callback не может вернуть Result наружу.
struct NativeHost {
    editor: EditorApp,
    settings: WindowSettings,
    runtime: Option<WindowRuntime>,
    failure: Option<anyhow::Error>,
}

/// Все объекты одной GPU-сессии живут вместе; повторный resumed их не создаёт.
struct WindowRuntime {
    // Clipboard использует borrowed Wayland display: уничтожается раньше окна/GPU.
    input: egui_winit::State,
    context: egui::Context,
    renderer: Renderer,
    window: Arc<Window>,
    repaint_at: Option<Instant>,
    /// Решает, ждать событие окна, повторять кадр или считать отказ фатальным.
    drop_policy: DroppedFramePolicy,
}

pub(crate) fn run(editor: EditorApp, settings: WindowSettings) -> Result<()> {
    let event_loop = EventLoop::new().context("Не удалось создать Linux event loop")?;
    let mut host = NativeHost {
        editor,
        settings,
        runtime: None,
        failure: None,
    };
    event_loop
        .run_app(&mut host)
        .context("Linux event loop завершился с ошибкой")?;
    match host.failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

impl WindowRuntime {
    fn new(event_loop: &ActiveEventLoop, settings: &WindowSettings) -> Result<Self> {
        let window = Arc::new(
            event_loop
                .create_window(settings.attributes())
                .context("Не удалось создать native окно Fasticut")?,
        );
        // Единственное создание device/queue; UI и будущий video используют эту пару.
        let renderer = Renderer::new(window.clone(), SurfacePresentSettings::default())
            .context("Не удалось запустить shared GPU renderer")?;
        let context = egui::Context::default();
        let input = egui_winit::State::new(
            context.clone(),
            egui::ViewportId::ROOT,
            window.as_ref(),
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(renderer.device().limits().max_texture_dimension_2d as usize),
        );
        window.request_redraw();
        Ok(Self {
            window,
            renderer,
            context,
            input,
            repaint_at: None,
            drop_policy: DroppedFramePolicy::new(
                settings.surface_retry_delay,
                settings.max_consecutive_surface_failures,
            ),
        })
    }

    fn draw(
        &mut self,
        editor: &mut EditorApp,
        event_loop: &ActiveEventLoop,
    ) -> Result<NativeFrameOutcome> {
        let size = self.window.inner_size();
        // Minimized surface не acquire/submit; не потребляем atlas deltas без кадра.
        if size.width == 0 || size.height == 0 {
            return Ok(NativeFrameOutcome::Skipped);
        }
        if let Some(lost) = self.renderer.device_lost_state()? {
            anyhow::bail!("GPU device lost: {:?}: {}", lost.reason, lost.message);
        }
        let mut input = self.input.take_egui_input(&self.window);
        let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        egui_winit::update_viewport_info(
            viewport,
            &self.context,
            &self.window,
            false, /* is_init: окно уже создано */
        );
        let output = self.context.run_ui(input, |ui| editor.compose(ui));
        self.input.handle_platform_output_with_event_loop(
            &self.window,
            event_loop,
            output.platform_output,
        );
        let mut repaint_delay = Duration::MAX;
        if let Some(viewport) = output.viewport_output.get(&egui::ViewportId::ROOT) {
            repaint_delay = viewport.repaint_delay;
            // Только SaveFlow выдаёт Close; CancelClose не является разрешением.
            if viewport
                .commands
                .iter()
                .any(|cmd| matches!(cmd, egui::ViewportCommand::Close))
            {
                event_loop.exit();
            }
            let commands = viewport
                .commands
                .iter()
                .filter(|cmd| {
                    !matches!(
                        cmd,
                        egui::ViewportCommand::Close | egui::ViewportCommand::CancelClose
                    )
                })
                .cloned();
            let info = self
                .input
                .egui_input_mut()
                .viewports
                .entry(egui::ViewportId::ROOT)
                .or_default();
            let mut actions = Vec::new();
            egui_winit::process_viewport_commands(
                &self.context,
                info,
                commands,
                &self.window,
                &mut actions,
            );
            self.apply_viewport_actions(actions);
        }
        let screen = RenderScreenDescriptor {
            size_in_pixels: [size.width, size.height],
            pixels_per_point: output.pixels_per_point,
        };
        let paint_jobs = self
            .context
            .tessellate(output.shapes, output.pixels_per_point);
        let outcome = self.renderer.encode_frame(RenderFrameInput {
            window: &self.window,
            video_frame: None,
            egui_paint_jobs: paint_jobs,
            egui_textures_delta: output.textures_delta,
            screen,
            video_viewport: render_core::RenderViewport::full_surface(size.width, size.height),
            video_exclusion_rects: Vec::new(),
            window_corner_mask: WindowCornerMask::square(),
        });
        let frame_outcome = match outcome {
            RenderEncodeOutcome::Encoded(frame) => {
                // Готовые команды ещё не submitted: receipt появляется только здесь.
                let receipt = frame.submit();
                if let Some(error) = &receipt.poll_error {
                    anyhow::bail!("GPU poll failed after submitted frame: {error}");
                }
                self.drop_policy.on_submitted();
                NativeFrameOutcome::Submitted(Box::new(receipt))
            }
            RenderEncodeOutcome::Dropped(reason) => {
                let decision = self.drop_policy.on_dropped(reason);
                // Причину сообщаем один раз за серию: повтор каждые 16 мс засорял бы stderr.
                if decision.should_report {
                    eprintln!("Native frame skipped before submit: {reason:?}");
                }
                match decision.action {
                    // Окно скрыто/свёрнуто: таймер не нужен, redraw придёт от события окна.
                    DropAction::WaitForWindowEvent => {}
                    // Basic recovery; полная idle/wake policy принадлежит S27.
                    DropAction::RetryAfter(delay) => repaint_delay = repaint_delay.min(delay),
                    DropAction::Fatal {
                        reason,
                        consecutive_failures,
                    } => anyhow::bail!(
                        "GPU surface не восстановилась: {consecutive_failures} кадров подряд пропущено, последняя причина {reason:?}"
                    ),
                }
                NativeFrameOutcome::Skipped
            }
            RenderEncodeOutcome::Failed(error) => {
                anyhow::bail!("GPU encode failed: {}", error.message)
            }
        };
        self.repaint_at = Instant::now().checked_add(repaint_delay);
        Ok(frame_outcome)
    }

    /// Clipboard viewport actions возвращаются во ввод следующего кадра:
    /// TextEdit и editor сами решают, кто имеет фокус и кому принадлежит событие.
    /// Shell не вызывает монтажные команды и не дублирует keyboard translator.
    fn apply_viewport_actions(&mut self, actions: Vec<egui_winit::ActionRequested>) {
        let previous = self.input.egui_input().events.len();
        for action in actions {
            match action {
                egui_winit::ActionRequested::Cut => {
                    self.input.egui_input_mut().events.push(egui::Event::Cut);
                }
                egui_winit::ActionRequested::Copy => {
                    self.input.egui_input_mut().events.push(egui::Event::Copy);
                }
                egui_winit::ActionRequested::Paste => {
                    if let Some(contents) = self.input.clipboard_text() {
                        let contents = contents.replace("\r\n", "\n");
                        if !contents.is_empty() {
                            self.input
                                .egui_input_mut()
                                .events
                                .push(egui::Event::Paste(contents));
                        }
                    }
                }
                egui_winit::ActionRequested::Screenshot(_) => {
                    // Editor не запрашивает screenshots. Не выдаём отсутствие readback
                    // контракта за исполненный native action или пустой снимок.
                    eprintln!(
                        "Native viewport screenshot unsupported: GPU readback is not configured"
                    );
                }
            }
        }
        if self.input.egui_input().events.len() > previous {
            self.window.request_redraw();
        }
    }
}

impl NativeHost {
    fn fail(&mut self, event_loop: &ActiveEventLoop, error: anyhow::Error) {
        self.failure = Some(error);
        event_loop.exit();
    }
}

impl ApplicationHandler for NativeHost {
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // run_app потребляет EventLoop. Его Wayland display ещё жив только в callback.
        // Нельзя оставлять egui-winit clipboard до возврата из run_app.
        if let Some(runtime) = self.runtime.take() {
            if let Err(error) = runtime
                .renderer
                .wait_for_gpu_idle(self.settings.gpu_drain_timeout)
            {
                let cleanup_error = anyhow::anyhow!("Native GPU shutdown: {error}");
                self.failure = Some(match self.failure.take() {
                    Some(original) => original.context(cleanup_error),
                    None => cleanup_error,
                });
            }
            drop(runtime);
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.runtime.is_some() || self.failure.is_some() {
            return;
        }
        match WindowRuntime::new(event_loop, &self.settings) {
            Ok(runtime) => self.runtime = Some(runtime),
            Err(error) => self.fail(event_loop, error),
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(runtime) = &mut self.runtime else {
            return;
        };
        if runtime.window.id() != window_id {
            return;
        }
        let response = runtime.input.on_window_event(&runtime.window, &event);
        match event {
            WindowEvent::CloseRequested => {
                // System close проходит через compose/SaveFlow, никогда напрямую exit.
                runtime
                    .input
                    .egui_input_mut()
                    .viewports
                    .entry(egui::ViewportId::ROOT)
                    .or_default()
                    .events
                    .push(egui::ViewportEvent::Close);
                runtime.window.request_redraw();
            }
            // Окно снова видно: кадры, пропущенные из-за Occluded, ждали именно этого.
            WindowEvent::Occluded(false) => runtime.window.request_redraw(),
            WindowEvent::Resized(size) => {
                runtime.renderer.resize(size.width, size.height);
                runtime.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                match runtime.draw(&mut self.editor, event_loop) {
                    Ok(NativeFrameOutcome::Submitted(receipt)) => {
                        // S19 не владеет video leases; ledger подключается отдельно в S25.
                        drop(receipt);
                    }
                    Ok(NativeFrameOutcome::Skipped) => {}
                    Err(error) => self.fail(event_loop, error),
                }
            }
            _ if response.repaint => runtime.window.request_redraw(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(runtime) = &mut self.runtime else {
            return;
        };
        match runtime.repaint_at {
            Some(deadline) if deadline <= Instant::now() => {
                runtime.repaint_at = None;
                runtime.window.request_redraw();
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            Some(deadline) => event_loop.set_control_flow(ControlFlow::WaitUntil(deadline)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}
