//! Native contract gate: настоящий window -> compose -> encode -> submit -> present.
//! Один ignored gate запускается явно на рабочем столе, а не выдаёт headless за GPU.
use super::*;
use crate::{
    config::AppConfig,
    model::fixtures::{CliRequest, parse_args},
};
use render_wgpu_shell::RenderFrameDropReason;
#[path = "input_probe.rs"]
mod input_probe;

struct Probe {
    runtime: Option<WindowRuntime>,
    editors: Vec<EditorApp>,
    settings: WindowSettings,
    phase: usize,
    error: Option<anyhow::Error>,
    input_probe: input_probe::InputProbe,
    input_verified: bool,
}

impl Probe {
    fn verify_encode_boundary(&mut self) -> Result<()> {
        let runtime = self.runtime.as_mut().context("native window must exist")?;
        let packet = |size, scale| RenderFrameInput {
            window: runtime.window.as_ref(),
            video_frame: None,
            egui_paint_jobs: Vec::new(),
            egui_textures_delta: egui::TexturesDelta::default(),
            screen: RenderScreenDescriptor {
                size_in_pixels: size,
                pixels_per_point: scale,
            },
            video_viewport: render_core::RenderViewport::full_surface(size[0], size[1]),
            video_exclusion_rects: Vec::new(),
            window_corner_mask: WindowCornerMask::square(),
        };
        assert!(matches!(
            runtime.renderer.encode_frame(packet([0, 780], 1.0)),
            RenderEncodeOutcome::Dropped(RenderFrameDropReason::ZeroSizedTarget)
        ));
        assert!(matches!(
            runtime.renderer.encode_frame(packet([1360, 780], f32::NAN)),
            RenderEncodeOutcome::Failed(_)
        ));
        // Реальный atlas/mesh проходит encode+abort; следующий draw использует тот же atlas.
        let output = runtime.context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1360.0, 780.0),
                )),
                ..Default::default()
            },
            |ui| self.editors[0].compose(ui),
        );
        let paint_jobs = runtime
            .context
            .tessellate(output.shapes, output.pixels_per_point);
        assert!(!paint_jobs.is_empty());
        assert!(!output.textures_delta.set.is_empty());
        let abort_packet = RenderFrameInput {
            egui_paint_jobs: paint_jobs,
            egui_textures_delta: output.textures_delta,
            ..packet([1360, 780], output.pixels_per_point)
        };
        // Abort не выдаёт receipt; renderer снова доступен после drop.
        match runtime.renderer.encode_frame(abort_packet) {
            RenderEncodeOutcome::Encoded(frame) => drop(frame),
            _ => anyhow::bail!("Expected encoded abort probe"),
        }
        assert!(runtime.renderer.device_lost_state()?.is_none());
        Ok(())
    }
}

impl ApplicationHandler for Probe {
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(mut runtime) = self.runtime.take() {
            self.input_probe.restore_clipboard(&mut runtime);
            if let Err(error) = runtime
                .renderer
                .wait_for_gpu_idle(self.settings.gpu_drain_timeout)
            {
                self.error = Some(anyhow::anyhow!("Native GPU drain: {error}"));
            }
            drop(runtime);
        }
    }
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.runtime.is_some() {
            return;
        }
        match WindowRuntime::new(event_loop, &self.settings) {
            Ok(runtime) => {
                self.runtime = Some(runtime);
                if let Err(error) = self.verify_encode_boundary() {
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
                runtime.renderer.resize(size.width, size.height);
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
                    Ok(NativeFrameOutcome::Submitted(receipt)) => {
                        assert!(receipt.poll_error.is_none());
                        assert!(receipt.timing.renderer_elapsed > Duration::ZERO);
                    }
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
fn native_empty_demo_encode_abort_and_submit() {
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
        let fixture = crate::model::fixtures::Fixture::load(request.fixture.unwrap());
        editors.push(EditorApp::for_tests_with_fixture(config, fixture));
    }
    let mut builder = EventLoop::builder();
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
        phase: 0,
        error: None,
        input_probe: input_probe::InputProbe::new(),
        input_verified: matches!(kind, NativeProbeKind::RenderOnly),
    };
    event_loop.run_app(&mut probe).expect("native event loop");
    if let Some(error) = probe.error {
        panic!("{error:#}");
    }
    assert_eq!(probe.phase, 2);
}
