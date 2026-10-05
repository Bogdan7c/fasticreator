# Подготовка движка — S01 (2026-10-05)

План user/prep/IMPLEMENTATION_PLAN.md и README.md; прогресс user/prep/STATUS.md, handoff user/prep/sessions/S01.md. Выполнен только S01, S02–S30 pending. Production/runtime API не менялись.

Утверждены Linux, перенос pinned Fastiplayer a6d0c0d2d876c7916e6346c79fd7be9684d45b67 без изменения донора, Rust1.99.0, shared graphics shell вместо eframe, editor-owned common clock, paused rebuild после playback-значимого монтажа; HostPlanar YUV shaders и DMA-BUF сохраняются, CPU video→RGBA запрещён. Real factories/mixer/compositor/encode вне подготовки. Исторический mem:playback-pipeline-readiness не является текущим статусом реализации.

docs/engine-preparation/import-manifest.md — подтверждённое замыкание 24 first-party +7 replacements, assets/license/native prerequisites/features/independent extraction. evidence/S01-dependency-graph.json — exact pinned manifest hashes/edges/features. Package fastiplayer-config находится crates/config; sibling tests/includes обязательны. app-egui/network/playlist не переносить; bounded app_shell/frame_prepare/wake/cache reference описан отдельно.

cros-libva LICENSE отсутствует в published archive/pinned patch; восстановлен из upstream ad2ec9f0a3b66d38310b93c5a25d4c415c022a04. docs/engine-preparation/licenses/cros-libva-LICENSE, SHA256 3abff8ddf961dfaf4b0cb5dc49a60da7f7c1f40db2c77a82c564349db91a8b04. Provenance chain в manifest. S02 recovered license отдельно от pristine donor blobs.

Baseline HEAD ee43a7c3db93819d597dbc5ddda85a1ff7e7c9e6: default Rust1.97.1;1.99 installed. cargo test --workspace --all-targets --locked native638pass/0fail/2ignored; sandbox615pass/2rasterfail/2ignored (1/7pixels), goldens не менялись. check/build/fmt pass. Non-visual --skip app::visual_tests630pass/1ignored/9filtered. docs/engine-preparation/baseline.md + logs. Donor working tree clean на S01, всё равно использовать pinned objects.

Independent build/backend feature matrix/runtime DMA-BUF/native input smoke not-verified, выполняются в будущих этапах. S02 git archive/show, per-blob provenance/hashes; S03 workspace/toolchain/independent build. Не запускать следующий этап автоматически.
