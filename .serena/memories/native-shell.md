> Sections S19/S20 and the October review describe the wgpu-era renderer types; the current ones are in "Window output" below.
> Legacy eframe host and `crates/render-wgpu-shell` are gone; the only host is `src/shell`. GPU device is shared with `mem:media-engine`.

# S19 — Linux native shell (2026-10-07)

Done. Default main -> src/shell::run; FASTICREATOR_HOST=native explicit, legacy temporary override until S20/S21. CLI fixture/window/workspace/list-fixtures retained; WindowSettings owns common geometry/config and surface retry/drain budgets. src/shell/native.rs NativeHost/WindowRuntime owns single window/input/context/Renderer; resumed creates shared device/queue once, redraw calls only EditorApp::compose through Context::run_ui. Renderer owns surface/egui compositor/video backend. Document, SaveFlow, ProjectClock unchanged.

GPU typed split in crates/render-wgpu-shell/src/frame_submission.rs (child of shell.rs): Renderer::encode_frame -> RenderEncodeOutcome::{Encoded,Dropped,Failed}; EncodedFrame borrows renderer+window, owns acquired surface/callback+main buffers/pending texture delta; consuming submit returns actual RenderSubmission(SubmissionIndex,timing,post-submit poll_error). Drop abort destroys unsubmitted buffers before texture retirement. ZeroSizedTarget distinct, invalid scale rejected without surface mutation; atlas updates applied even on drop. Compatible render_frame wrapper retained. No submitted/completed lease mark on encode; S22-S25 own ledger/completion.

Critical lifetime: run_app consumes EventLoop. ApplicationHandler::exiting takes runtime, bounded GPU drain then input/clipboard before GPU/window drop while Wayland display alive. Initial native smoke SIGSEGV stack smithay clipboard wl_proxy_destroy proved display lifetime violation; fixed, empty/demo clean close exit0. Do not defer native resources Drop until after run_app. device_lost_state public Result retains poison/device-loss semantics. Only SaveFlow permits Close; basic input/platform effects present but full S20 acceptance not claimed.

Tests src/shell/tests.rs (config/CLI/headless); tests/native_startup.rs actual binary no-display list/error/invalid host; src/shell/gpu_tests.rs explicit ignored native gate actual UI atlas/mesh encode-abort then empty/demo submit/present/drain. Run cargo test -p fasticreator native_empty_demo_encode_abort_and_submit --locked -- --ignored --nocapture in desktop environment. tools/engine-preparation/native_shell_smoke.py checks default host screenshots empty/demo same process1360x780->1280x720 + orderly close. Native graphics package788unit+3integration pass/3ignored; explicit GPU1pass; renderer19pass; workspace check/build/fmt/diff/diagnostics pass; unchanged raster goldens.

Spec docs/engine-preparation/native-shell.md; handoff user/prep/sessions/S19.md; evidence docs/engine-preparation/evidence/S19/{validation,native-smoke,adaptation}.json. Pinned bounded donor app_shell reference read-only; no donor app state/playlist/opener/controls copied. S02 provenance unchanged; 3 imported shell files adapted plus new local split module.

Limitations: strict donor NV12 requirement preserved; adapters without NV12 can fail startup, software-only not claimed. UI demo still simulation, no actual decode/PCM/video completion/DMA-BUF proof. Complete input/platform/save-close S20, placement S21, wake/idle S27; multi-viewport/accessibility/platform actions not fully integrated. Background request_repaint callbacks not unified yet. Legacy deletion S20/S21. See `mem:egui-boundary`, `mem:engine-preparation`.

## Ревью качества (2026-10-07)
- `config.shell: ShellConfig` (start_window_size, surface_retry_delay, max_consecutive_surface_failures=300, gpu_drain_timeout) + `validate()`; `WindowSettings::from_request` теперь возвращает `Result` и читает только config.
- `src/shell/frame_policy.rs::DroppedFramePolicy` решает по `RenderFrameDropReason`: Occluded/ZeroSized -> WaitForWindowEvent (без таймера, redraw по `WindowEvent::Occluded(false)`/Resized), Timeout/Lost/Validation/OutdatedRecoveryFailed -> RetryAfter до лимита, затем Fatal; причина логируется один раз за серию.
- `RenderEncodeOutcome::Encoded(Box<EncodedFrame>)`; `EncodedFrame` без Option-texture: abort-ресурсы в `PendingFrameResources` с Drop, `submit` разбирает кадр по полям (без expect).
- The window never polls. Whoever it waits for wakes it: `engine::answering::Answering` (after every answer and when the answering thread is gone), `Told::IsFree` of the project scribe, the kernel bell through `session::Keeper`. All of it is wired in `EditorApp::is_woken_by` (`src/app/waking.rs`). `src/shell/call.rs::waker` also posts `Call::News` to the winit loop past egui: egui forwards one request per frame, and a minimized window gets no frames. Stand for it: `src/app/asleep.rs` (`Sleeper` draws only asked frames, `Calls` closes a window without frames). The rule `service` forbids `config.background.<timer>` and putting `config.background` aside under another name in `src/app`.

## S20 current update

S20 (2026-10-07) completed: native-only runtime; legacy/HostKind and eframe runtime removed. See docs/engine-preparation/input-close.md and user/prep/sessions/S20.md. Shell owns egui-winit event/platform output, viewport clipboard semantic events, cursor/window actions and GPU. Editor CloseState Open/Draining/Complete consumes SaveFlow approval before new input; bridge poll_confirmed_shutdown waits physical retirement/orphans, then workspace flush + one Close. Teardown remains in exiting before Wayland display destruction. Native Wayland render and forced X11 input/GPU+reported scale1.5 pass; actual XWayland clipboard/picker/Cancel/Discard/Save/titlebar/resize/zoom125/150 pass. IME candidate absent services, physical mixed-monitor and genuine Wayland OS input not verified. Screenshot unsupported unused. Unknown-owner orphans may retain close (recovery S26). Polling configurable16ms until S27.
- `src/shell/wayland_drop.rs::WaylandDrop` слушает `wl_data_device` на соединении winit своей очередью: winit 0.30 на Wayland о брошенных файлах не сообщает. `NativeApp::follow_file_drop` в `about_to_wait` переводит события в `RawInput::{hovered_files,dropped_files}`.
- Файловые диалоги не блокируют окно: `app/file_dialogs.rs::FileDialogs` держит один открытый диалог в своём потоке, родитель диалога — окно (`SystemFilePicker::over`).

## Window output (2026-12, raw Vulkan)

- `shell/gpu.rs::Renderer` = `gpu::WindowOutput` + `Gpu` + shared `GpuTextures` (which owns `painter::Painter`). `Renderer::draw` uploads texture deltas even when the frame is refused, prepares geometry before acquiring the window image, then paints and presents. One phase: the old encode/submit/abort split is gone, an acquired image must always be presented.
- `FrameDropReason`: ZeroSizedTarget waits for a window event; SurfaceTimeout/SurfaceLost/SurfaceOutdatedRecoveryFailed retry up to the limit. Occluded/Validation reasons no longer exist.
- Any thread may submit at any time: the queue is locked inside `gpu`. The former submission gate and `quiet()` are gone.
- Native check: `FASTICREATOR_GPU_CHECK=1 cargo test --bin fasticreator native_empty_demo -- --ignored`.
- `shell::native::run` uses `run_app_on_demand` and drops `NativeHost` before the event loop: on a connection error winit does not call `exiting`, and Wayland proxies must die before the display.

## End of a wheel scroll (2026-12)

- `shell::wheel::WheelGesture` closes a scroll that winit opened (`TouchPhase::Started`) and never ended: a fine-step wheel on Wayland has no stop event. Without it `InputState::is_scrolling` stays true, tooltips never show and the modifiers of the first step stick. Quiet time: `config.shell.wheel_quiet_time`; `next_wake` in `native.rs` joins its deadline with the repaint deadline.

## Files of the project in the window (2026-12-28)
- `src/session/project/desk/parting.rs` with `judge.rs` decides when unsaved work is asked about, for the window and for programs alike: with autosave on and a file known the project is written silently, the question stays for a failed write or a project without a file. It looks at the kernel first (`Person::look`), because another program may have edited a moment ago.
- `SaveFlow::request_open_file(path)` opens a known file (recent list, a dialog that already answered) through the same care of unsaved work.
- `workspace.toml`: `autosave_seconds` (5..=600, also used by `--serve`), `[recent] keep, files`.
