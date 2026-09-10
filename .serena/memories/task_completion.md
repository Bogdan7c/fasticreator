# Done checks

- `RUSTUP_TOOLCHAIN=stable cargo test --all-targets` must pass (205 tests after step 06) and `cargo check --all-targets` must stay warning-free.
- Anything that touches the document must be verified through the real path, not helpers: file saving/opening goes through `project_file` + `SaveFlow` + the real `AtomicProjectWriter` on a temp directory (`src/app/save_tests.rs`, `src/project_file/tests/storage.rs`), and the UI route is driven by real clicks on the File menu and the confirm dialog (two headless frames, because egui `Area`s measure on the first frame).
- Visual changes: run the binary and screenshot with `spectacle -b -n -a -o /tmp/opencut-shot.png`; compare to CapCut desktop (tabs+icons, cyan Export, Player transport, inspector sliders/toggles, timeline toolbar + white triangle playhead). When a label or a button state changes, re-capture `docs/baseline/*.png` and record the pixel difference in `docs/ui-readiness.md` §5.6.
- Do not leave CapCut in the product name.
- Do not leave fake state in the UI: if a feature is not implemented yet, the label must say so (no "Saved"/"Auto saved" without a file, no "Applied" without a renderer).
- Headless UI tests that only exercise helpers are not enough: prove the route end to end (panel → `EditorAction` → controller → document), like `app::tests::slider_drag_previews_live_and_records_one_entry` does for gestures.
