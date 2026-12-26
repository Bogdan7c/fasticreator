> HISTORICAL (before the December 2026 FFmpeg engine). The code described here was removed; current state: `mem:media-engine`, `mem:core`.

# Архитектурный чекап PlaybackPipeline — 2026-10-04

Подробный отчёт: `docs/playback-pipeline-readiness.md`. Проверены Fasticreator HEAD 4207c4a и Fastiplayer HEAD 3345d3b, исходники Fastiplayer read-only. Реальная интеграция не реализована; Fastiplayer/общая сборка, native playback/audio/GPU tests в аудите не запускались.

## Готовность и границы
- Fasticreator имеет хорошую основу document/controller/read-only provider snapshots и stale response gates, но замена MockMediaProvider не даёт полноценный playback. `PreviewPipeline` (app) — latest one-shot frame requests; engine `PlaybackPipeline` private pub(crate). Публичный фасад engine — `PlayerWorker` (worker-owned session), snapshots/events/frame leases.
- Production engine install: stage_prepared_media_install → ReadyToCommit → authorize_install_commit → Installed либо Failed/Cancelled; `load_prepared_media` — temporary focused-test facade. Concrete production video resource assembly частично private в app-egui/video_pipeline_candidate.rs; независимое host assembly надо выделить/реализовать через neutral contracts. Audio factories в PlayerWorkerConfig по умолчанию missing.

## Основные ограничения текущего кода
- `PlayerState::tick` двигает playhead по UI clocks; PreviewPipeline каждый новый time coalesces предыдущую работу, FrameReady terminal. При задержке декодирования больше cadence существует риск starvation. Real playback требует continuous session contract и одного источника наблюдаемого времени, отдельно от requested seek. Это вывод из кода, не измерение реального адаптера.
- `PreviewPipeline::take_frame` требует exact requested at. Actual decoder PTS может отличаться; service уже retire terminal, но preview оставит pending. Нужен split requested/actual timeline/source PTS contract, не подмена shown time.
- `MediaService::begin_session` отменяет только in-flight requests; уже acked TransportReady не уведомляется о project replacement. Empty project не создаёт preview request, так что живой backend может остаться со старым audio. EOF UI tick также не посылает backend Pause. Request cancellation не заменяет stop/session replacement/shutdown.
- Queue32 считает логические requests; superseded удаляются до cancel ack, поэтому actual backend work должна иметь собственный bounded accounting. Provider::submit returns (); QueueFull terminal target не retry автоматически на paused seek.
- Pending polling16ms есть; cancelled requests после Empty replacement не поддерживают repaint отдельно. Engine имеет PlayerWorkerTimelineWake, подключение и terminal/resource wake guarantees надо проверить.
- Visual snapshot не передаёт crop/ScaleY/effects/transitions/text presentation; audio plan отсутствует (Transport only at/state/monitor_audio). Full timeline needs orchestration/composer/mixer; single-source engine не является project compositor.
- Fasticreator FrameImage owned RGBA8; engine CPU HostPlanar — YUV planes/stride/layout, либо DMA-BUF. CPU conversion или shared-wgpu host-YUV renderer требуют отдельного presentation owner. VideoFrameLease mark submitted при actual submit, release через исходный owner после queue completion; TextureHandle drop не заменяет этот протокол.

## Версии и проверки
- Graphics версионный блокер в старых docs устарел: оба lock egui/egui-wgpu0.36.2, wgpu30.0.1. Pinned eframe0.36.2 defaults wgpu, main CreationContext ignored; shared device/lease adapter отсутствуют.
- Engine MSRV1.99, default rustc1.97.1. Installed toolchain1.99.0 verified available; future joint build choose explicitly. Не понижать MSRV для обхода.
- Executed Fasticreator `cargo test --workspace --all-targets -- --skip visual_tests --skip capture_`:608 app+21 UI=629pass/0fail,11app filtered. cargo check --workspace --all-targets, cargo fmt --all --check clean. No production source changes.
- Existing tests upload+mesh: app/media_tests mock_frame_reaches_the_presentation_adapter, split_second_clip_and_latest_seek_reach_preview_without_selection; acceptance_tests/failures rapid_ruler_seeks_reject_late_frames_and_paint_only_latest_texture. Need actual video decode→render, slow playback, actual PTS fractional seek, EOF/backend pause, completed transport→Empty replacement, delayed cancellation capacity/wakeup, GPU exactly-once release and audio samples assertions.

Предложение, не утверждённая архитектура: отдельные PlaybackAdapter, timeline planner/orchestrator, media opener/backend assembly и graphics presentation. Сначала lifecycle/time/frame contract и one-source trimmed video+audio pilot, затем full composition/audio mixing. Не раздувать app/mod.rs (1626 строк).