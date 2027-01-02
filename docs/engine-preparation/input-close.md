# S20 — Input/platform effects и save-close

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

Результат: done в границах S20; единственный runtime host — native shell.
`FASTICUT_HOST=legacy` возвращает понятную ошибку. Runtime dependency eframe
удалена; optional dev dependency через egui_kittest не является host.

## Владельцы и инварианты

Shell владеет winit/egui-winit, clipboard, cursor, viewport effects и GPU submit.
EditorApp владеет документом, semantic shortcuts, SaveFlow и close state.
PlaybackBridge владеет retirement/cleanup. Input проходит egui-winit один раз;
монтаж принимает semantic Copy/Paste и дедуплицирует raw key события.
Text/IME и clipboard не обходят focus/modal gates. Copy сохраняет owned fragment
в редакторе и непустой clipboard marker, чтобы native Paste работал даже при
изначально пустом системном clipboard; cross-app формат монтажа не введён.

CloseRequested поступает SaveFlow до нового input/playback. Cancel и failed save
сохраняют окно и playback. Повторный close при уже ожидаемом save-close не создаёт
второй вопрос. Изменения во время записи требуют сохранения последнего snapshot.
Approval потребляется сразу после pump_save, до обработки нового input.
`CloseState::{Open,Draining,Complete}` отделяет решение от физического shutdown.
`PlaybackBridge::poll_confirmed_shutdown` возвращает `ShutdownProgress`, ждёт
retiring owners и orphan payloads; late frames освобождаются исходным владельцем.
Только Complete flush workspace и отправляет единственный viewport Close.
Опроса во время save/cleanup нет: о конце записи окну говорит тот, кто пишет (`src/app/waking.rs`).

Native viewport Cut/Copy/Paste ставят semantic события в следующий кадр;
Paste нормализует CRLF, пустой clipboard — no-op. Screenshot явно сообщает
unsupported GPU readback; приложение его не запрашивает. Остальные window
commands проходят существующий egui-winit adapter. S19 encode/submit и teardown
контракты сохранены; настоящие video leases/completion здесь не подключены.

## Проверки и evidence

`src/app/platform_input_tests.rs`: text/Unicode IME, clipboard, timeline Copy/Paste,
дедупликация и focus/modal gates; проверяется отображение двух клипов в timeline.
`src/app/save_tests/close.rs`: rendered playback, Cancel/picker cancellation,
failed save/retry, latest snapshot, late frame exact release, absent owner,
ошибка cleanup и Close один раз. `tests/native_startup.rs`: native-only routing.

Package all-targets: 797 unit + 4 integration pass, 4 ignored, goldens unchanged.
Workspace all-targets check/build и fmt/diff pass. После усиления только test
assertion три platform input tests повторно прошли. Default Wayland render gate,
forced X11 input/GPU gate и reported scale 1.5 gate: по одному pass.
`tools/engine-preparation/native_input_smoke.py`: настоящий X11/XWayland input,
text clipboard, Copy/Delete/Paste и сохранённые два клипа, custom titlebar move,
maximize, edge resize, OS close Cancel/Discard/Save, настоящий системный picker,
exit 0. UI zoom 125/150 при неизменных 1360×780 и system scale 1 проверен снимками.
Логи, снимки, сохранённый проект и JSON: [evidence/S20](evidence/S20/validation.json).

## Ограничения проверки

Native IME candidate UI не проверен: ibus/fcitx не установлены. Unicode preedit/
commit проверены через winit и actual editor GPU submit. Drop проверен synthetic
WindowEvent с mock analysis до отображения нового source, не внешним drag/decode.
Genuine Wayland clipboard/IME OS automation не выполнена: synthetic Wayland
события не имеют OS input serial; Wayland render/teardown gate проходит.
Reported DPI 1.5 не доказывает physical mixed-monitor/hotplug. Screenshot GPU
readback отсутствует и не требуется текущими flows. Неизвестный owner payload
сохраняется в orphans: close безопасно ждёт, recovery policy остаётся S26.
Real decoder/PCM/YUV/leases/zero-copy не заявлены. S21 не начат.
