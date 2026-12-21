# S01: проверенная карта переноса

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

Дата 2026-10-05. Fasticut baseline `ee43a7c3db93819d597dbc5ddda85a1ff7e7c9e6`.
Донор `/home/bogdan/projects/fastiplayer`, только git objects commit
`a6d0c0d2d876c7916e6346c79fd7be9684d45b67`. Production не меняется.

## Dependency closure

Подтверждено 24 уникальных first-party crates (17 для шести seeds, ещё семь с backend/tests).
Production/dev/build/target/optional и workspace inheritance проверены.
Нет локальных build/optional first-party рёбер. Полные рёбра, features и SHA256 manifests:
[evidence/S01-dependency-graph.json](evidence/S01-dependency-graph.json).
Все first-party crates MIT; root LICENSE переносится отдельно.

| Package | Исходный каталог | Причина / непосредственные потребители |
| --- | --- | --- |
| audio | crates/audio | symphonia-demux |
| audio-core | crates/audio-core | audio, player-core |
| capability-core | crates/capability-core | player-core, video-ffmpeg, video-vaapi |
| codec-core | crates/codec-core | capability-core, frame-server-core, media-core, mpeg-ts-demux, player-core, render-core, render-wgpu-video, symphonia-demux, video-backend-api, video-core, video-ffmpeg, video-present-core, video-vaapi |
| demux-api | crates/demux-api | mpeg-ts-demux, symphonia-demux, video-ffmpeg |
| fastiplayer-config | crates/config | player-core, source-core |
| frame-server-core | crates/frame-server-core | player-core |
| media-core | crates/media-core | demux-api, frame-server-core, mpeg-ts-demux, player-core, symphonia-demux, video-backend-api, video-core, video-ffmpeg, video-vaapi |
| mpeg-ts-demux | crates/mpeg-ts-demux | video-ffmpeg |
| player-core | crates/player-core | Seed |
| render-core | crates/render-core | capability-core, player-core, render-wgpu-shell, render-wgpu-video, video-ffmpeg |
| render-wgpu-shell | crates/render-wgpu-shell | Seed |
| render-wgpu-video | crates/render-wgpu-video | Seed |
| settings-core | crates/settings-core | fastiplayer-config, settings-derive |
| settings-derive | crates/settings-derive | fastiplayer-config |
| source-core | crates/source-core | demux-api, mpeg-ts-demux, symphonia-demux, video-ffmpeg |
| symphonia-demux | crates/symphonia-demux | video-vaapi |
| video-backend-api | crates/video-backend-api | Seed |
| video-core | crates/video-core | frame-server-core, player-core, render-wgpu-video, video-backend-api, video-ffmpeg, video-present-core, video-vaapi |
| video-ffmpeg | crates/video-ffmpeg | Seed |
| video-frame-contract | crates/video-frame-contract | Seed |
| video-present-core | crates/video-present-core | Seed |
| video-vaapi | crates/video-vaapi | Seed |
| vp9-parser | crates/vp9-parser | codec-core |

`fastiplayer-config` сохраняет package name и каталог `crates/config`.
Sibling layout сохраняется. app-egui/playlist/network/web-media/media-prefetch вне closure.
Test dependencies audio/demux не означают подключение реальных factories.

## Workspace и feature matrix

Resolver 2, edition 2024, rust-version/toolchain 1.99.0; workspace package MIT,
version 0.1.0-alpha.1. Graphics lock: egui/egui-wgpu/egui-winit 0.36.2,
wgpu 30.0.1, winit 0.30.13. Manifest ranges не заменяют проверку итогового lock.
Сохранить нужные workspace.dependencies/lints: unwrap_used/expect_used/panic warn.
Dev external opt-level 3, применимые overrides codec-core/video-vaapi/cros-codecs/cros-libva/
vp9-parser/symphonia-demux/audio; media-prefetch override не переносить.

Только video-ffmpeg имеет features: default=[], ffmpeg=[dep:ffmpeg-sys-next,dep:libloading].
ffmpeg-sys-next 8.1.0 с avcodec и без defaults. Video-vaapi не имеет feature gate:
cros-codecs 0.0.6 с vaapi/backend, gbm 0.15 с drm-support. Symphonia 0.6 использует
all-formats/all-codecs/all-meta. Settings-derive proc-macro с syn full/extra-traits.

В S03 выполнять metadata/tree и workspace check/test/build/fmt с `+1.99.0 --locked`;
проверить default, video-ffmpeg --no-default-features, video-ffmpeg --features ffmpeg,
workspace --all-features. Для check/test использовать --all-targets.
```bash
cargo +1.99.0 metadata --format-version 1 --locked
cargo +1.99.0 tree --workspace --edges normal,build,dev --locked
cargo +1.99.0 check --workspace --all-targets --locked
cargo +1.99.0 test --workspace --all-targets --locked
cargo +1.99.0 build --workspace --locked
cargo +1.99.0 check -p video-ffmpeg --all-targets --no-default-features --locked
cargo +1.99.0 test -p video-ffmpeg --all-targets --no-default-features --locked
cargo +1.99.0 check -p video-ffmpeg --all-targets --features ffmpeg --locked
cargo +1.99.0 test -p video-ffmpeg --all-targets --features ffmpeg --locked
cargo +1.99.0 check --workspace --all-targets --all-features --locked
cargo +1.99.0 test --workspace --all-targets --all-features --locked
cargo +1.99.0 build --workspace --all-features --locked
cargo +1.99.0 fmt --all --check
```

Patch focused suites: --manifest-path каждого patch/Cargo.toml, учитывая excludes/собственный lock.
Default workspace включает VAAPI; native prerequisites нельзя скрыть feature отключением.

## Dependency replacements и лицензии

Все семь donor `[replace]` достижимы. В S03 сохранить эквивалентную local resolution;
не смешивать replace/patch без проверки. Patch crates исключены из workspace members,
не наследуют first-party metadata/license. Перенести `docs/dependency-patches.toml` как provenance;
его web-media команды вне scope Fasticut.

| Package/version | Каталог | License |
| --- | --- | --- |
| cros-codecs 0.0.6 | crates/cros-codecs-patch | BSD-3-Clause |
| cros-libva 0.0.12 | crates/cros-libva-patch | BSD-3-Clause |
| symphonia-format-caf 0.6.0 | crates/symphonia-format-caf-patch | MPL-2.0 |
| symphonia-format-isomp4 0.6.0 | crates/symphonia-format-isomp4-patch | MPL-2.0 |
| symphonia-format-mkv 0.6.0 | crates/symphonia-format-mkv-patch | MPL-2.0 |
| symphonia-codec-aac 0.6.0 | crates/symphonia-codec-aac-patch | MPL-2.0 |
| wayland-scanner 0.31.10 | crates/wayland-scanner-patch | MIT |

Root MIT LICENSE SHA256 4c59de56b4a005ac83e7bab5cf25563ffca71893d643581ca831ddbece93b187.
Cros-codecs LICENSE (и MODULE_LICENSE_BSD) сохраняются; LICENSE SHA256
3abff8ddf961dfaf4b0cb5dc49a60da7f7c1f40db2c77a82c564349db91a8b04.
Symphonia MPL LICENSE SHA256 c76f740d1521b9bed9ca7a04ad526c310493c62621b1341d623b431736533b30.
Wayland LICENSE.txt SHA256 1cb6f4dee8c649f175736380495f0af0c753c87f22d50931692968bb24bf2161.

### Восстановление cros-libva LICENSE

Pinned patch и опубликованный 0.0.12 archive не содержат LICENSE. Проверен cached archive:
SHA256 902c9726e953b678595456bd38f95f31aaf1947c56dd9f4a2290f3f1eca4d228 совпадает с inventory.
`.cargo_vcs_info.json` указывает upstream ad2ec9f0a3b66d38310b93c5a25d4c415c022a04, path_in_vcs lib.
Получен [LICENSE точной upstream-ревизии](https://raw.githubusercontent.com/chromeos/cros-libva/ad2ec9f0a3b66d38310b93c5a25d4c415c022a04/LICENSE),
BSD-3-Clause, Copyright 2022 The ChromiumOS Authors, 1482 bytes,
SHA256 3abff8ddf961dfaf4b0cb5dc49a60da7f7c1f40db2c77a82c564349db91a8b04.
Текст сохранён в [licenses/cros-libva-LICENSE](licenses/cros-libva-LICENSE).
S02 добавляет его отдельным provenance record: это upstream recovery, не pristine donor blob.

## Assets и относительные filesystem contracts

- render-wgpu-video/shaders: все четыре WGSL; render-wgpu-shell/src/window_corner_mask.wgsl.
- codec-core/tests/fixtures/{vp9_golden_headers,vp9_metadata_cases}.json.
- config/tests/fixtures/current_schema_v10.toml; settings-derive/tests/ui/*.stderr.
- Patch directories целиком, включая cros codec fixtures/test_data, libva-wrapper.h,
  bindgen_gen.rs, src/test_frame.nv12 и все LICENSE/MODULE_LICENSE/PROVENANCE.
- symphonia-format-isomp4-patch/fixtures/smooth-piff целиком вместе с PROVENANCE.md:
  upstream URLs/hashes, CC BY 3.0 Tears of Steel. Не объявлять media fixtures MPL/MIT.
- symphonia-demux/src/presentation_window_ordered/tests.rs включает sibling audio-64008-0.bin.
- player-core/src/session/tests/scrub_driver.rs читает ../frame-server-core/Cargo.toml;
  render-core/src/tests/capabilities.rs читает sibling neutral manifests.

## Native prerequisites

VAAPI: libva headers va.h/va_drm.h/va_drmcommon.h/va_version.h, va/va-drm,
pkg-config, bindgen/libclang, GBM/DRM. FFmpeg feature: avcodec/avutil dev libs,
pkg-config или FFMPEG_DIR, libclang; FASTIPLAYER_FFMPEG_PREFIX сам по себе вызывает error.
Audio test closure: CPAL/ALSA/Opus. Runtime hardware требует /dev/dri;
udmabuf ignored acceptance дополнительно /dev/udmabuf и подходящий Vulkan/NV12.

## Neutral renderer и bounded shell reference

render-wgpu-shell переносится как renderer, а не весь оконный loop. app-egui не dependency.
Для S19 reference-only (из той же pinned ревизии):
app_shell/{mod,event_loop,shutdown}.rs и tests; app_wake.rs; frame_prepare.rs;
frame_prepare/{geometry,input_snapshot,sequence,shared_frame_materialization,submit,timing,ui_prepare}.rs;
state/present_frame_cache.rs. Не копировать app state/playlist/opener/controls.
settings_runtime_adapter/telemetry_mapping/web_media_runtime не включать автоматически.

## Pristine extraction и независимая сборка

S02: git archive полного commit с выбранными paths или git show commit:path.
Никаких файлов из working tree, даже если оно clean. Для каждого blob сохранить source path,
Git blob ID и SHA256; отделить pristine hashes от адаптаций. Root LICENSE/inventory/resources обязательны.
Root Cargo.toml/Cargo.lock/toolchain нужны как reference S03, не заменяют Fasticut workspace в S02.

S03: чистая копия переносимых tracked Fasticut files вне донора, local paths внутри копии,
metadata/tree/check/test/build/fmt. Проверить отсутствие donor absolute paths в dependency/include graph.
Донор не переименовывать/удалять. Registry cache разрешён; offline только после отдельного запуска.
Independent build и backend/runtime hardware S01 not-verified: перенос ещё не выполнен.
