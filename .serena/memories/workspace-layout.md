# Workspace layout and settings (step 08)

> **Обновление 2026-10-01 (этап C плана паритета) — имеет приоритет над текстом ниже, где они расходятся:**
> - Размеры панелей в `workspace.toml` — **`Option<f32>`**: отсутствие ключа = авто-режим. Формат **v2** (`WORKSPACE_FORMAT_VERSION = 2`); v1 (фиксированные пиксели) читается и один раз сбрасывается (`migrate_from_pixel_sizes` в `store::decode` до проверки значений), масштаб/видимость/`pause_on_scrub` сохраняются. Авто-размеры в файл не пишутся.
> - `limits.rs`: `PanelRequest::{Auto, Fixed(f32)}` и `PanelRequests`; `PanelPlan::for_window(window, layout, requests, visible)`. Авто-размер считает чистая `workspace/auto_layout.rs::auto_panel_sizes` (доли из `LayoutConfig.auto_layout`: library 0.2994, preview 0.4229 от свободной ширины, inspector = остаток, top zone 0.5427 свободной высоты; min поверхностей 398/368). Затем применяется прежняя защита центра. Все размеры — **внешние** (с оправой).
> - `LayoutConfig.left_width/right_width/timeline_height` удалены; вместо них `panel_chrome: PanelChrome {window_inset 9, gutter_x 7, gutter_y 6, corner_radius 6}` и `auto_layout`. Значения измерены на CapCut 9.5.0.4050 (`docs/ui-parity-measurements.md`), не подбирались.
> - egui помнит `PanelState` и игнорирует `default_size`, поэтому `Workspace::sync_auto_panels(plan, ctx)` ДО показа панелей сбрасывает запомненный размер у авто-панелей при смене плана; иначе `observe_size` принял бы старый размер за выбор пользователя. `observe_size` для `Auto` записывает любое отличие от плана (внутри пределов) как `Fixed`. `workspace::panel_axis_size` — единственное измерение размера по оси.
> - Оправа: `app/panel_chrome.rs` (`PanelMargins` из токенов → `Frame::outer_margin`; `panel_surface_frame` в `widgets/chrome.rs`; `show_separator_line(false)` обязателен — иначе egui резервирует лишнюю полоску). Скругление — `fasticreator_ui::panel_surface::paint_corner_masks` поверх готовых панелей (маска цветом фона окна), подложка окна заливается первой. Зазор принадлежит рамке панели; ручка ресайза лежит на внешней кромке и частично перекрыта превью, поэтому в тестах кромку хватают в **середине зазора**.
> - Служебная полоса (status bar) в эталоне отсутствует — намеренное отличие: её 20px платит только таймлайн, верхняя зона совпадает с эталоном пиксель в пиксель на 1360×780.
> - Тесты: `app/panel_geometry_tests.rs` (реальные кадры), `workspace/migration_tests.rs`, `workspace/auto_layout.rs` (inline), `app/panel_chrome.rs` (inline), `fasticreator-ui/panel_surface.rs`. Тестовый помощник `app::tests::headless_panel_sizes`.

Owner: `workspace::Workspace` in `src/workspace/` — app-level layout state, NOT document content.

> **2026-12-28, takes priority over the text below:** choices of the person and memory of the window are two types now, the file is written by keys, `migration_tests.rs`/`branding_tests.rs` moved into `file_tests.rs`, frame-time debounce is gone. See `mem:settings`. `Workspace` keeps `WindowMemory` (sizes, visibility, mixer, scopes, recent projects, note grid) in `window.rs`; `reset_layout` returns only panel sizes, visibility and the UI scale. The rules of panel geometry below still hold.

## Files and types
- `settings.rs` — flat TOML fields: `version`, `scale` (`"system"|"100"|"125"|"150"` via `UiScale`), `library_width`, `library_visible`, `inspector_width`, `inspector_visible`, `timeline_height`, `timeline_visible`. Defaults come from `LayoutConfig` (`WorkspaceSettings::from_layout`), `#[serde(deny_unknown_fields)]`, `invalid_key()` rejects non-finite/non-positive sizes. `PanelId::{Library, Inspector, Timeline}` also owns `panel_id()` — the single source of the egui panel id (`"library"`, `"inspector"`, `"timeline"`).
- `limits.rs` — pure geometry. `PanelPlan::for_window(window, layout, requested: PanelSizes, visible: PanelVisibility)` returns `sizes`, `library`/`inspector`/`timeline` as `Rangef` (fed to `Panel::size_range`) and `center`. Rules: center gets `clamp(0.3*window, min_center, TARGET_CENTER_WIDTH)`, panel floors may shrink to a share of the window so the center never hits zero, the inspector ceiling uses the already-clamped library size (both panels cannot starve the center at once), a hidden panel counts as zero size with an empty range.
- `store.rs` — `WorkspaceStore::{from_system, at, without_location}`, `load(&LayoutConfig) -> LoadOutcome::{Missing, Loaded, Rejected}`, `save`, `encode`/`decode` (TOML + header comment, line/column resolved from `toml::de::Error::span`), errors `WorkspaceError::{NoLocation, Read, Malformed, UnsupportedVersion, Value, NotSerializable, Write}`. Path: `$XDG_CONFIG_HOME|$HOME/.config` + `fasticreator/workspace.toml`. Writing goes through `crate::atomic_file::replace` (shared with the project file). No path = `Missing` on load (not an error) and `NoLocation` only when a save is actually attempted.
- `mod.rs` — `Workspace`: `plan()`, `slot()`, `settings()`, `apply(LayoutAction, ctx, layout)`, `observe_size(panel, size, plan, ctx)`, `apply_scale(ctx, layout)`, `tick(now)`, `flush()`, `take_new_complaint()`. Changes are debounced by `WRITE_DELAY_SECONDS = 1.0` measured in egui frame time; `take_new_complaint` reports each failure once (the app shows it through `UiState::notify`).

## Rules that must hold
- Layout changes have a single route: `LayoutAction::{TogglePanel, SetScale, ResetLayout}` (returned by `ui::layout_menu`, executed by the app).
- `observe_size` remembers a panel size ONLY when it differs from the planned size, lies inside the planned range, and differs from the stored value: limits must not overwrite the user's choice when the window shrinks.
- `reset_layout` re-applies `WorkspaceSettings::from_layout` and removes `egui::PanelState` from `ctx.data` per panel, otherwise egui keeps the dragged size.
- UI scale goes through `ctx.set_zoom_factor(scale.factor())` and `ViewportCommand::MinInnerSize(min_window_size / factor)`; applied once per change (`applied_scale`), never every frame. At 150 % the logical window is 800×427 for a physical 1200×640 — that case must keep working.
- Panels are shown/hidden with a plain `if slot.visible { Panel::…show(…) }`; `Panel::show_collapsible` was rejected: its slide is driven by frame time and jumped backwards in tests, hiding the panel.
- Every resizable panel's content must call `ui.take_available_space()` at the END of the panel closure (never inside a `ScrollArea`, where the available space is infinite): the panel size is measured from its content, so without it the panel shrinks to the content and the rest goes to the center.
- A panel's content must NEVER be wider than the plan; long rows scroll (inspector tabs/subtabs/align buttons, library tabs) or reduce their item count (library grid columns via `fitting_columns`).
- `widgets::overflow::{overflow_bar, bar_with_pinned_right}`: a bar MUST `allocate_exact_size` its row in the parent layout — a bar drawn only into `Ui::new_child` overlays the following content and steals hover/clicks from it (this broke the timeline toolbar clicks). The pinned block's width is measured and cached in `ctx.data` between frames; the first frame uses a generous guess.
- Horizontal strips inside bars use `ScrollStyle::floating()` with `dormant_handle_opacity = 0.4`; the app theme sets `spacing.scroll.dormant_handle_opacity = 0.35` globally (`DORMANT_SCROLL_OPACITY` in `theme/egui_style.rs`) so vertical scroll bars are visible in rest state too, without changing reserved space.
- `ui::window_frame::resize_edges(ui)` is called LAST in `compose` so the edge strips win input; it sends `ViewportCommand::BeginResize(dir)` on a press (egui starts drags on press for drag-only widgets) and returns early when the window is maximized.
- The window moves only when the pointer is NOT over a top-bar control: the top bar collects the responses of its pinned buttons and checks `hovered() || is_pointer_button_down_on()` before sending `StartDrag`. `TopBarAction` carries `MoveWindow`/`ToggleMaximize`/`Minimize`/`RequestClose`/`File`/`Layout`; the app turns them into viewport commands (`apply_top_bar_actions(actions, ctx)`).
- The theme and spacing are applied ONCE per context (`EditorApp::ensure_theme` → `theme::egui_style::install`) and again only when the theme changes, never per frame.
- `WorkspaceSettings.theme: ThemeChoice::{Dark, Light, System}` is saved with the layout; menu Layout → Theme. System follows the desktop through `shell/desktop_theme.rs` (XDG Settings portal, own thread); no portal → dark. Reset layout keeps the theme.
- Library lists use `min_scrolled_height(0.0)`: egui’s default 64 pushes the panel over the timeline in the smallest window (test `panels_do_not_overlap_in_the_smallest_window`).

## Panel ownership
`app::layout::show_panels` builds the panels in the fixed order: top bar, status bar, timeline, library, inspector, central preview, then the window edge strips. Bars: the top bar pins Layout menu + window buttons + Export/Share/Shortcuts and scrolls logo/File/save label; the timeline pins zoom/modes and scrolls the tools; inspector and library tab rows scroll; the library grid reduces columns instead of overflowing.

## Dev launch keys
`--window WxH` and `--workspace <file>` (plus `--fixture`), parsed into `model::fixtures::RunRequest`; `EditorApp::start(config, run)` builds the app from them. Tests use `EditorApp::for_tests*`, which keep workspace settings in memory (`WorkspaceStore::without_location()`), so no test touches the user's config.

## Verification (step 08)
`docs/ui-readiness.md` §5.12 lists the acceptance tests; §17 lists files; §5.6 holds the size/scale screenshots (incl. `ui-demo-1200x640-selected-clip.png`, taken with a temporary startup patch that selects a clip, removed afterwards). Real window checks: `--window 1200x640 --workspace <toml with scale>` + `spectacle -b -n -a`. Headless: `cargo test --all-targets layout_tests`, `workspace`, `overflow`, `window_frame`, `left_library`, `preview`.


## UI painters / визуальные регрессии (2026-09-30)
crates/fasticreator-ui — отдельный workspace crate, depends only egui =0.36.2. Modules icons, timeline_icons, import_tile, empty_hint: passive painters, no domain/controller/media/input ownership. src/widgets icons/timeline_icons reexport shared shapes, LibraryTab mapping stays app-side. ImportTileMetrics owns reusable tile geometry; AppConfig::widget_layout owns common widget tokens, theme owns palette. src/widgets/import_tile.rs owns Availability/focus/AccessKit/input; src/ui/left_library/empty.rs returns ImportFiles. tools/capture-ui.py native KDE capture; tools/compare-ui.py equal-size before/after overlays. docs/visual-parity contains references matrix/report/native evidence/goldens; src/app/visual_tests.rs owns reproducible raster harness.


## Переименование каталога настроек (2026-10-04)
- `WorkspaceStore` владеет primary/legacy paths; `from_system()` использует `in_config_directory(base)`. Новый путь `$XDG_CONFIG_HOME|$HOME/.config` + `fasticreator/workspace.toml`; резервный `opencut/workspace.toml` используется ТОЛЬКО при NotFound нового файла. `at(explicit_path)` и `without_location()` fallback не имеют.
- `load` ничего не пишет/не создаёт; текущий файл всегда приоритетен, malformed/access failures не заменяются старыми настройками. Read error на резервном пути сообщает именно резервный путь. `save` пишет только primary, старый файл не изменяет; debounce/ошибки/владелец layout прежние.
- Реальные дисковые проверки: `src/workspace/branding_tests.rs` (legacy load→new save, current priority, broken current, old read failure path, absence/no directories, explicit path isolation).


## S20 current update

S20 native-only shell preserves independent system DPI and UI zoom. Native UI zoom125/150 captures at unchanged1360x780/system scale1 passed; reported WINIT_X11_SCALE_FACTOR=1.5 input/GPU gate passed. Physical mixed-monitor/hotplug not verified. Native smoke actual move/maximize/custom-edge resize verified; workspace flush occurs after approved close physical drain. See evidence/S20/native-input.json and input-close.md.
- Autosave is on by default (missing key = on) and works once the project has a file; an unsaved new project is still only in memory.

- Panel order: top bar, status bar, inspector place (full height), timeline, library or scopes, inspector contents, player. `PanelMargins::timeline_beside` drops the right inset while the inspector is shown.
