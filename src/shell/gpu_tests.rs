//! Native contract gate: настоящий window -> compose -> draw -> present.
//! Один ignored gate запускается явно на рабочем столе, а не выдаёт headless за GPU.
use super::*;
use crate::config::AppConfig;
use crate::shell::{CliRequest, gpu::FrameDropReason, parse_args};
#[path = "input_probe.rs"]
mod input_probe;

struct Probe {
    runtime: Option<WindowRuntime>,
    editors: Vec<EditorApp>,
    settings: WindowSettings,
    repaint: EventLoopProxy<RepaintAt>,
    phase: usize,
    error: Option<anyhow::Error>,
    /// Нарушения правил Vulkan; собираются при `FASTICREATOR_GPU_CHECK=1`.
    complaints: Vec<String>,
    input_probe: input_probe::InputProbe,
    input_verified: bool,
}

impl Probe {
    /// Отказ от кадра не портит вывод: следующий кадр рисуется тем же окном.
    fn verify_refused_frames(&mut self) -> Result<()> {
        let runtime = self.runtime.as_mut().context("native window must exist")?;
        let packet = |size, scale| UiFrame {
            paint_jobs: Vec::new(),
            textures_delta: egui::TexturesDelta::default(),
            size_in_pixels: size,
            pixels_per_point: scale,
            carries: None,
        };
        let window = runtime.window.clone();
        assert_eq!(
            runtime.renderer.draw(&window, packet([0, 780], 1.0))?,
            DrawOutcome::Dropped(FrameDropReason::ZeroSizedTarget)
        );
        let size = <[u32; 2]>::from(window.inner_size());
        assert!(
            runtime
                .renderer
                .draw(&window, packet(size, f32::NAN))
                .is_err()
        );
        assert_eq!(runtime.renderer.device_lost(), None);
        Ok(())
    }
}

impl ApplicationHandler<RepaintAt> for Probe {
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(mut runtime) = self.runtime.take() {
            self.input_probe.restore_clipboard(&mut runtime);
            if let Err(error) = runtime
                .renderer
                .wait_for_gpu_idle(self.settings.gpu_drain_timeout)
            {
                self.error = Some(anyhow::anyhow!("Native GPU drain: {error}"));
            }
            self.complaints = runtime.renderer.gpu().complaints();
            drop(runtime);
        }
    }
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.runtime.is_some() {
            return;
        }
        match WindowRuntime::new(event_loop, &self.settings, self.repaint.clone()) {
            Ok(runtime) => {
                self.runtime = Some(runtime);
                if let Err(error) = self.verify_refused_frames() {
                    self.error = Some(error);
                    event_loop.exit();
                }
            }
            Err(error) => {
                self.error = Some(error);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(runtime) = &mut self.runtime else {
            return;
        };
        match event {
            WindowEvent::Resized(size) => {
                if let Err(error) = runtime.renderer.resize(size.width, size.height) {
                    self.error = Some(error);
                    event_loop.exit();
                    return;
                }
                runtime.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                if !self.input_verified {
                    match self.input_probe.advance(runtime, event_loop) {
                        Ok(false) => {
                            runtime.window.request_redraw();
                            return;
                        }
                        Ok(true) => self.input_verified = true,
                        Err(error) => {
                            self.error = Some(error);
                            event_loop.exit();
                            return;
                        }
                    }
                }
                if self.phase >= self.editors.len() {
                    event_loop.exit();
                    return;
                }
                let editor = &mut self.editors[self.phase];
                match runtime.draw(editor, event_loop) {
                    Ok(NativeFrameOutcome::Submitted) => {}
                    Ok(NativeFrameOutcome::Skipped) => {
                        runtime.window.request_redraw();
                        return;
                    }
                    Err(error) => {
                        self.error = Some(error);
                        event_loop.exit();
                        return;
                    }
                }
                self.phase += 1;
                if self.phase == 1 {
                    runtime.window.request_redraw();
                } else {
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }
}

#[test]
#[ignore = "Requires Linux desktop and Vulkan/NV12 GPU; run explicitly for S19 acceptance"]
fn native_empty_demo_refuse_and_submit() {
    run_probe(NativeProbeKind::RenderOnly);
}

#[test]
#[ignore = "Requires X11/XWayland desktop and Vulkan/NV12 GPU; synthetic WindowEvent IME is not OS candidates"]
fn native_input_platform_editor_submit() {
    run_probe(NativeProbeKind::InputPlatform);
}

enum NativeProbeKind {
    RenderOnly,
    InputPlatform,
}

fn run_probe(kind: NativeProbeKind) {
    let mut editors = Vec::new();
    let mut settings = None;
    for fixture in ["empty", "demo"] {
        let CliRequest::Run(request) = parse_args(&["--fixture".into(), fixture.into()]).unwrap()
        else {
            panic!("run expected")
        };
        let config = AppConfig::default();
        settings = Some(WindowSettings::from_request(&config, &request).unwrap());
        // Тест не читает и не пишет системные workspace settings владельца.
        let fixture = crate::model::fixtures::Fixture::load(request.start.fixture.unwrap());
        editors.push(EditorApp::for_tests_with_fixture(config, fixture));
    }
    let mut builder = EventLoop::with_user_event();
    winit::platform::wayland::EventLoopBuilderExtWayland::with_any_thread(
        &mut builder,
        true, /* any_thread: test harness thread */
    );
    winit::platform::x11::EventLoopBuilderExtX11::with_any_thread(
        &mut builder,
        true, /* any_thread: test harness thread */
    );
    if matches!(kind, NativeProbeKind::InputPlatform) {
        // Wayland clipboard требует настоящий OS input serial; синтетический probe
        // проверяется в X11, а default Wayland render smoke остаётся отдельным.
        winit::platform::x11::EventLoopBuilderExtX11::with_x11(&mut builder);
    }
    let event_loop = builder.build().expect("Linux event loop");
    let mut probe = Probe {
        runtime: None,
        editors,
        settings: settings.unwrap(),
        repaint: event_loop.create_proxy(),
        phase: 0,
        error: None,
        complaints: Vec::new(),
        input_probe: input_probe::InputProbe::new(),
        input_verified: matches!(kind, NativeProbeKind::RenderOnly),
    };
    event_loop.run_app(&mut probe).expect("native event loop");
    if let Some(error) = probe.error {
        panic!("{error:#}");
    }
    assert_eq!(probe.complaints, Vec::<String>::new());
    assert_eq!(probe.phase, 2);
}
