# S01 baseline — 2026-10-05

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

Fasticut HEAD 9d9f3dc31b64267bfed07929589ac97594af8378, исходный git status clean.
Donor pinned a6d0c0d2d876c7916e6346c79fd7be9684d45b67 доступен; working tree сегодня clean,
в отличие от исторического плана. Инвентаризация всё равно исключительно git objects, donor не менялся.

## Environment

Linux x86_64, kernel 7.2.9-1-cachyos, Wayland, DISPLAY=:0, WAYLAND_DISPLAY=wayland-0.
Default rustc 1.97.1 (8bab26f4f), cargo 1.97.1 (c980f4866).
Установлен будущий toolchain rustc 1.99.0 (b940084d7), cargo 1.99.0 (5f94df478).
S01 toolchain не меняет: baseline проверен текущим default, 1.99 joint build — S03.
Lock graphics: eframe/egui/egui-wgpu/egui-winit 0.36.2, wgpu 30.0.1, winit 0.30.13.
Pkg-config видит libva/libva-drm 1.24.0, gbm 26.2.4-arch3.1, ALSA 1.2.16.1,
Opus 1.6.1, libavcodec/libavformat 63.1.102, libavutil 61.1.102; clang 23.1.1.
Это не доказательство совместимости будущего ffmpeg-sys build, headers/bindgen или runtime codecs.
Sandbox не видит /dev/dri и /dev/udmabuf; native GPU raster suite выполнена вне sandbox.

## Результаты

| Команда | Результат | Evidence |
| --- | --- | --- |
| cargo test --workspace --all-targets --locked (sandbox) | 615 pass, 2 raster fail, 2 ignored; exit 101 | [log](evidence/S01-sandbox-test.log) |
| та же команда с native GPU access | 617 app + 21 UI = 638 pass, 0 fail, 2 ignored; exit 0 | [log](evidence/S01-native-test.log) |
| cargo test --workspace --all-targets --locked -- --skip app::visual_tests | 609 app + 21 UI = 630 pass, 1 ignored, 9 filtered; exit 0 | [log](evidence/S01-non-raster.log) |
| cargo check --workspace --all-targets --locked | pass | [log](evidence/S01-check.log) |
| cargo build --workspace --locked | pass | [log](evidence/S01-build.log) |
| cargo fmt --all --check | pass, empty output | [log](evidence/S01-fmt.log) |
| git diff --check | pass | повторено после документов |

Sandbox differences: selected-video 7 pixels, empty-1360x780-125 1 pixel.
Native run проходит на том же коде/lock/goldens. Различие зависит от graphics environment;
конкретная причина на уровне driver/rasterizer не установлена. Эталоны и thresholds не менялись.
Ignored tests: capture_icon_sheet и capture_visual_candidates — ручные генераторы, не успешная проверка.
Logs содержат результаты тестов, не sensitive locators.

## Отдельно not-verified

Native input/clipboard/IME/drop/save-close smoke не выполнялся: S01 не меняет shell.
Реальный decode/audio/DMA-BUF/zero-copy/новый playback route не проверены и не реализованы.
Donor tests/feature builds и independent import build относятся к S02–S03.
Context7 Cargo consulted: workspace inheritance, dependency kinds и feature selection;
фактические donor manifests/lock являются источником версий.
