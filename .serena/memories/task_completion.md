# Done checks

- `RUSTUP_TOOLCHAIN=stable cargo test --all-targets` must pass (106 tests after step 04) and `cargo check --all-targets` must stay warning-free.
- Visual changes: run the binary and screenshot with `spectacle -b -n -a -o /tmp/opencut-shot.png`; compare to CapCut desktop (tabs+icons, cyan Export, Player transport, inspector sliders/toggles, timeline toolbar + white triangle playhead). When a label or a button state changes, re-capture `docs/baseline/*.png` and record the pixel difference in `docs/ui-readiness.md` §5.6.
- Do not leave CapCut in the product name.
- Do not leave fake state in the UI: if a feature is not implemented yet, the label must say so (no "Saved"/"Auto saved" without a file, no "Applied" without a renderer).
- Headless UI tests that only exercise helpers are not enough: prove the route end to end (panel → `EditorAction` → controller → document), like `app::tests::slider_drag_previews_live_and_records_one_entry` does for gestures.
