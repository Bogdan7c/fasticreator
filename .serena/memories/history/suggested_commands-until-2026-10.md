> HISTORICAL: notes up to October 2026, before the FFmpeg engine. Current state: `mem:suggested_commands`.

# Commands

- Focused cros-codecs patch gates после S03-fix: cargo +1.99.0 test --manifest-path crates/cros-codecs-patch/Cargo.toml --all-targets --locked, затем --features backend. Default62pass, backend123pass. VAAPI excluded manifest не наследует root replacements: temporary sibling copies cros-codecs/cros-libva; generate-lockfile/test --features vaapi --locked с --config 'patch.crates-io.cros-libva.path="<absolute temporary local libva path>"'. Metadata --features vaapi должен подтвердить source=null/local manifest. Не менять original lock ради override. VAAPI126pass/38ignored; hardware execution not-verified. Полные команды/spec/evidence docs/engine-preparation/S03-fix.md. Backend-only ccdec/ccenc ожидаемо exit1 до I/O, generic CPU perf_test доступен.

- Build/run/test после S03: root rust-toolchain.toml выбирает Rust1.99.0; readiness gates явно cargo +1.99.0. cargo +1.99.0 check/test --workspace --all-targets --locked; build --workspace --locked; fmt --all --check. Для backend matrix также --all-features. Default2696pass/23ignored, all-features2727pass/26ignored. Independent tests требуют пустого target: reused compiled CARGO_MANIFEST_DIR старого checkout ломает isolation. Полный handoff user/prep/sessions/S03.md; S03-fix и согласованный S03-fix-backend done, handoffs user/prep/sessions/S03-fix{,-backend}.md. Исторические counts ниже не текущий workspace gate.
- `cargo test --all-targets` — после шага 21: 587 тестов; финальный маршрут `cargo test acceptance_tests`. Evidence: `docs/ui-final-acceptance.md`, `mem:final-ui-acceptance`. Headless helpers в `src/app/tests.rs`: `run_frame`, `run_frame_output`, `raw_input`, `HEADLESS_WINDOW`, `run_headless_click`, `text_center`, `clip_chip_rects`. Кадры используют `Context::run_ui` (egui 0.36), очищают `FullOutput.textures_delta`; жестовые helpers — `src/app/gesture_tests.rs`.
- Step-11 routes: `cargo test --all-targets edit_modes_tests` (snapping on/off, Alt, guide line, no drift, magnet, linkage toggle), `link_tests` (including `extending_the_first_pair_pushes_the_second_pair_and_undo_restores_everything` — live-preview accumulation guard), `marker_tests`, `snap`, `project::link`, `project::ripple`, `trim_step`, `delete`, `project::restore`.
- Step-10 routes: `cargo test --all-targets gesture_tests`, `timeline::`, `ui::timeline`.
- Step-08 routes: `cargo test --all-targets layout_tests`, `workspace`, `overflow`, `window_frame`.
- Step-07 routes: `cargo test --all-targets control::`, `number_field`, `toolbar_click`, `speed_field_keeps`.
- Step-06 routes: `cargo test --all-targets project_file`, `save_tests`, `savepoint`, `confirm::`, `file_menu`.
- Step-05 routes: `cargo test --all-targets media::`, `media_tests`, `frame_reaches`, `previous_project`.
- `cargo check --all-targets` — 0 warnings (baseline).
- `cargo clippy --all-targets` — после ревью шага 20 остаётся прежний `field_reassign_with_default` в state/ui_state.rs:93.
- `cargo fmt --check` — после ревью шага 20 clean. Для локальных правок форматировать только изменённые файлы; rustfmt src/main.rs рекурсивно затронет модули.
- `cargo run` — native window with the default `demo` dataset; `cargo run -- --fixture <name>` (`demo`, `empty`, `clips-with-gaps`, `short-clips`, `mixed-media`, `vertical`); dev keys `--window 1200x640`, `--workspace /path/workspace.toml`, `--list-fixtures`.
- Screenshots (Wayland/KDE): `/tmp/shot.sh <fixture> <WxH> <scale> <out.png>` parks the cursor through KWin, launches the binary, captures with `spectacle -b -n -a` and kills it. Two runs must not overlap (a parallel batch once captured the wrong window); after each capture check the PNG header size and the status-bar text. Pixel compare: `compare -metric AE -fuzz 3% before.png after.png null:`.
- To attribute differences to a change, build the previous revision in a separate worktree (`git worktree add /tmp/oc-base HEAD`, `CARGO_TARGET_DIR=/tmp/oc-base-target cargo build`) and capture both revisions in the same session.
- `ui-demo-1200x640-selected-clip.png` needs a selection: a temporary probe in `EditorApp::start` selecting the first clip of track index 2, capture, then revert the probe (grep for `ВРЕМЕННЫЙ ЩУП` afterwards).
- To localise a screenshot difference, threshold it and count changed pixels per row: `magick a.png b.png -compose difference -composite -colorspace gray -threshold 5% -depth 8 gray:/tmp/mask.raw`, then scan `/tmp/mask.raw` in Python (the vision model is unreliable on thin UI details).
- No Wayland input-injection tool in this environment (`wtype`, `ydotool`, `dotool` are absent): native Wayland clicks remain unautomated; Wine/XWayland clicks were automated separately with ctypes libX11/libXtst XTest and KWin activation. Requery window IDs after screen changes; clipboard paste avoids Wine keyboard-layout ambiguity.


## Визуальные проверки после шага 21
cargo test --all-targets visual_tests — сравнивает 34 committed PNG; требует совместимый wgpu backend, не обновляет baseline. cargo test --all-targets visual_tests::capture_visual_candidates -- --ignored --nocapture — явная генерация только /tmp/fasticut-golden-candidates; просмотреть перед отдельным принятием. UPDATE_SNAPSHOTS не допускается. cargo build; python tools/capture-ui.py /tmp/fasticut-native-after — KDE/Wayland KWin/Spectacle, монитор1920×1080 scale1; 24 exact-size native screenshots. python tools/compare-ui.py docs/visual-parity — равные размеры before/after, overlay+diff, не CapCut score. Текущий полный прогон:594pass/0fail/1ignored. Отчёт docs/visual-parity/README.md.


## Настоящий CapCut через Wine (2026-09-30)
Реальные9.5 RussianWindows снимки: empty/selected video/text/keyframe diamond/catalog effects/transitions/playback/export. Native1360×780/1366×768/1920×1080 сняты; request1200×640 clamped1268×650 — blocked equal viewport. Monitor scale1/WineDPI96/CEF1, CapCut UIzoom default independently unverified; 125/150UIzoom pairs blocked. Applied effects/transitions/curve editor не сняты. Visual comparison partial, видимые widths/heights/tile/margins ещё расходятся. Не смешивать9.5 с historical9.2. Full parity/GPUzero-copy/allformats/hardwareencoder не заявлять. Authenticode chain verify неполная (unsupportedOID), embedded signer/digest confirmed.
594 Rust tests pass/1ignored в native graphics environment; sandbox gave 2/9pixels differences в двух snapshots, тот же native run passed безgolden/threshold updates. Дляbaseline нужен matched graphics environment; точная причина tiny raster diff не установлена.


## Текущий rename/workspace validation (2026-10-04)
- Корень `/home/bogdan/projects/fasticut`, binary `target/debug/fasticut`, package `fasticut-ui`. GitHub origin `git@github.com:Bogdan7c/fasticut.git`.
- Полный актуальный gate: `cargo test --workspace --all-targets` — 617 app + 21 UI crate tests pass, 2 ignored explicit capture generators; `cargo check --workspace --all-targets`, `cargo fmt --all --check`, `cargo build --workspace`.
- Raster gate выполнять в matched native graphics environment: sandbox run может дать tiny 1/7 pixel diffs, native run passed без threshold changes. Brand-only baseline review описан в `docs/visual-parity/goldens/manifest.json`; native snapshots `docs/branding/`.
- Rename compatibility: `cargo test --workspace --all-targets branding` — 10 functional tests, включая real file-menu open/save-as.
