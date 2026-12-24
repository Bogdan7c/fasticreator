# Settings window and disk cache

- Settings window: `state/settings_window.rs` (page, usage), `ui/settings/*` (pages return `SettingsAction`), `app/settings_desk.rs` executes. File → Settings…, Ctrl+,. Values live in `workspace.toml` (`WorkspaceSettings`, `[tracking]`, `[storage]`); `reset_layout` must keep every non-layout section.
- Cache home: `engine/cache_folder.rs`. Chosen once at start (`choose_cache_home`, before `EngineServices::on_gpu`); a new folder works after a restart. Helper processes get it through `share_cache_home` (env `FASTICUT_CACHE`): use it for every new helper.
- `engine/cache_care.rs`: `CacheKind` owns folder names; a thread measures, fits the whole cache into one limit (oldest first, nothing younger than 10 min, only 16-hex names) and clears a kind. After clearing, `PlaybackBridge::forget_ready_work` makes the open project ask again. A new cache kind = new `CacheKind` variant. `effect-trials` is NOT cache: it remembers shaders that hung the GPU.
- Render cache design, format measurements and order of work: `docs/render-cache.md`.
