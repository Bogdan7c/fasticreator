# S19 — Linux native window и GPU loop

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

Обычный запуск использует `src/shell`; `FASTICUT_HOST=native` выбирает его явно.
S20 удалил legacy route и runtime eframe; `FASTICUT_HOST=legacy` возвращает ошибку.
CLI fixture/window/workspace/list-fixtures сохранён. `WindowSettings` — единый
источник startup geometry/config native host.

## Владельцы и APIs

`NativeHost` владеет EditorApp, settings и единственным `WindowRuntime`.
`resumed` создаёт Arc<Window> через ActiveEventLoop и один Renderer; повторный
resumed не создаёт вторую пару device/queue. WindowRuntime владеет input,
egui context, renderer и окном. Renderer владеет surface/shared device/queue,
video backend и единственным egui GPU compositor. Документ, SaveFlow,
presentation simulation и ProjectClock остаются у редактора.

Кадр: egui-winit input → Context::run_ui → единственный EditorApp::compose
→ tessellation → Renderer::encode_frame → EncodedFrame::submit → present.
Resized обновляет surface; encode согласует валидный target с текущим screen,
если событие размера ещё не доставлено. Нулевое окно не compose/acquire;
прямой encode нулевого target возвращает отдельный ZeroSizedTarget drop.

`RenderEncodeOutcome::{Encoded,Dropped,Failed}` ещё не подтверждает GPU submit.
EncodedFrame удерживает mutable borrow renderer и window reference: чужой
renderer, повторный submit и resize при acquired surface невозможны через API.
Token владеет callback/main buffers, surface и pending texture retirement.
Drop уничтожает команды и завершает retirement как pre-submit abort.

EncodedFrame::submit потребляет token, вызывает настоящий queue.submit,
освобождает retired textures, poll, pre-present notify и queue.present.
RenderSubmission содержит actual SubmissionIndex, timings и отдельную ошибку
poll после submit. Receipt **не completion**. Video lease не помечается
submitted при encode; mark/ledger/completion подключаются S22–S25.
Renderer::render_frame сохранён как совместимый wrapper двух фаз.
Длинная реализация вынесена из shell.rs в coherent frame_submission module.

## Startup и teardown

Ошибки event loop/window/GPU сохраняют anyhow cause и ненулевой exit.
Renderer::device_lost_state сохраняет device loss и отдельную poison ошибку.
Неподдержанные viewport actions сообщаются явно.

run_app потребляет EventLoop: native resources освобождаются **в exiting**,
пока Wayland display жив. Выполняется bounded GPU drain, затем Drop input/
clipboard и GPU/window. Нельзя оставлять clipboard до возврата из run_app:
smoke обнаружил SIGSEGV в smithay clipboard wl_proxy_destroy. Исправлена
lifetime зависимость; orderly close обеих fixtures теперь exit 0.
SaveFlow остаётся единственным источником разрешённого Close.

## Проверки и ограничения

Process tests `tests/native_startup.rs`: no-display list-fixtures, неизвестный
host и causal startup error. `src/shell/tests.rs`: CLI/config, undecorated
attributes и headless UI meshes. Explicit native gate `src/shell/gpu_tests.rs`:
absent video, zero target, invalid scale, actual UI atlas/mesh encode-abort,
следующий draw, submit/present, no device loss и clean teardown.
`tools/engine-preparation/native_shell_smoke.py`: default host на KDE/Wayland,
empty/demo × 1360×780 → 1280×720 в одном процессе, clean close. Снимки
просмотрены: панели, simulation preview и timeline видны после resize.

Input/platform/save-close выполнен в [S20](input-close.md); placement — S21,
complete wake/idle — S27. Сейчас подключены базовые egui-winit effects и
repaint deadlines; callbacks фоновых владельцев ещё не объединены.
Donor NV12 requirement сохранён: adapters без NV12 могут отказать при startup;
software-only Vulkan здесь не заявлен. Actual decoder/video leases/zero-copy
не подключены; demo preview остаётся simulation.
Evidence: evidence/S19/{validation,native-smoke,adaptation}.json.
