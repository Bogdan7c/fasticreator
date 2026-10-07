//! Синтетические WindowEvent → egui-winit → editor → native effects/GPU.
//! Один submit на redraw: нельзя блокировать event loop пачкой surface acquire.
use super::*;
use winit::event::{DeviceId, ElementState, Ime, MouseButton};

pub(super) struct InputProbe {
    editor: EditorApp,
    phase: usize,
    clipboard: Option<String>,
    directory: crate::test_support::TempDir,
}
impl InputProbe {
    pub(super) fn new() -> Self {
        Self {
            editor: EditorApp::for_tests(AppConfig::default()),
            phase: 0,
            clipboard: None,
            directory: crate::test_support::TempDir::new("s20-native-drop"),
        }
    }
    pub(super) fn restore_clipboard(&mut self, runtime: &mut WindowRuntime) {
        if self.phase > 0 {
            runtime
                .input
                .set_clipboard_text(self.clipboard.take().unwrap_or_default());
            self.phase = 0;
        }
    }
    /// Pending этап обязательно возвращает управление OS loop до следующего submit.
    pub(super) fn advance(
        &mut self,
        runtime: &mut WindowRuntime,
        event_loop: &ActiveEventLoop,
    ) -> Result<bool> {
        match self.phase {
            0 => self.clipboard = runtime.input.clipboard_text(),
            1 => {
                let scale = runtime.context.pixels_per_point();
                anyhow::ensure!(
                    (scale as f64 - runtime.window.scale_factor()).abs() < 0.001,
                    "native scale was lost"
                );
                dispatch(runtime, WindowEvent::Focused(true));
                dispatch(
                    runtime,
                    WindowEvent::CursorMoved {
                        device_id: DeviceId::dummy(),
                        position: winit::dpi::PhysicalPosition::new(
                            240.0 * scale as f64,
                            113.0 * scale as f64,
                        ),
                    },
                );
                dispatch(runtime, mouse(ElementState::Pressed));
            }
            2 => dispatch(runtime, mouse(ElementState::Released)),
            3 => {
                anyhow::ensure!(
                    runtime.context.egui_wants_keyboard_input(),
                    "native pointer did not focus search"
                );
                dispatch(
                    runtime,
                    WindowEvent::Ime(Ime::Preedit("пош".into(), Some((0, 6)))),
                );
            }
            4 => dispatch(runtime, WindowEvent::Ime(Ime::Commit("пошук".into()))),
            5 | 9 => select_all(runtime),
            6 | 10 => runtime.apply_viewport_actions(vec![egui_winit::ActionRequested::Copy]),
            7 => {
                anyhow::ensure!(
                    runtime.input.clipboard_text().as_deref() == Some("пошук"),
                    "IME commit did not reach native clipboard via search TextEdit"
                );
                runtime.apply_viewport_actions(vec![egui_winit::ActionRequested::Cut]);
            }
            8 => {
                runtime.input.set_clipboard_text("日本語".into());
                runtime.apply_viewport_actions(vec![egui_winit::ActionRequested::Paste]);
            }
            11 => {
                anyhow::ensure!(
                    runtime.input.clipboard_text().as_deref() == Some("日本語"),
                    "Cut/Paste did not change actual search TextEdit"
                );
                runtime.input.set_clipboard_text(String::new());
                let events = runtime.input.egui_input().events.len();
                runtime.apply_viewport_actions(vec![
                    egui_winit::ActionRequested::Paste,
                    egui_winit::ActionRequested::Screenshot(Default::default()),
                ]);
                anyhow::ensure!(
                    runtime.input.egui_input().events.len() == events,
                    "absent paste or unsupported screenshot changed input"
                );
                dispatch(runtime, WindowEvent::Focused(false));
                anyhow::ensure!(!runtime.input.egui_input().focused, "focus loss was lost");
            }
            12 => {
                anyhow::ensure!(
                    self.editor.document().media_sources().len() == 2,
                    "text input edited document"
                );
                let path = self.directory.path().join("synthetic.mp4");
                std::fs::write(&path, b"simulation fixture, not decoded media")?;
                dispatch(runtime, WindowEvent::DroppedFile(path));
            }
            13..=28 => {}
            _ => {
                anyhow::ensure!(
                    self.editor.document().media_sources().len() == 3,
                    "dropped file did not reach editor library through mock analysis"
                );
                anyhow::ensure!(
                    runtime.input.egui_input().dropped_files.is_empty(),
                    "drop was not consumed once"
                );
                println!(
                    "S20 translated IME/clipboard/drop -> editor -> GPU submit; native scale={}",
                    runtime.window.scale_factor()
                );
                return Ok(true);
            }
        }
        match runtime.draw(&mut self.editor, event_loop)? {
            NativeFrameOutcome::Submitted(_) => self.phase += 1,
            NativeFrameOutcome::Skipped => {
                anyhow::bail!("input probe requires actual submitted UI frame")
            }
        }
        Ok(false)
    }
}
fn dispatch(runtime: &mut WindowRuntime, event: WindowEvent) {
    let response = runtime.input.on_window_event(&runtime.window, &event);
    // Проверяется также готовность translator инициировать следующий UI кадр.
    assert!(response.repaint);
}
fn mouse(state: ElementState) -> WindowEvent {
    WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state,
        button: MouseButton::Left,
    }
}
fn select_all(runtime: &mut WindowRuntime) {
    runtime
        .input
        .egui_input_mut()
        .events
        .push(egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                command: true,
                ..egui::Modifiers::CTRL
            },
        });
}
