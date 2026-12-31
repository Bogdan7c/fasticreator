# Restore detail (December 2026)

Human-readable: `docs/video-networks.md`, step 3. Three networks on own Vulkan, all free for commercial results; authors must stay credited in the program (settings page Detail) and in `crates/neural/models/detail/README.md`.

- `crates/neural/src/detail/`: `DetailNetwork::{Small,Fast,Best}`, `Detailer::open(neural, Order)`, `.enlarge(urgency, texture)`. Tiles, any target size, colour from the source.
- `media-engine/src/copies/`: common part for noise and detail: `CopyLook`, `CopyShelf`, `CopyNeed` + `Timeline::footage_to_copy`, printing in `denoise/make.rs::print_part` through the `Developer` trait (how a source frame becomes a copy frame), calm by neighbours is optional (`reach` 0).
- `media-engine/src/detail/`: `DetailLook{size,quality,calm,longest,clean}`, `make_detailed` (fresh process only: VAAPI encoder), `DetailLook::effort` = relative work, used to promise waiting time. PART = 1 s. Bump `VERSION` when pictures change.
- The network always enlarges at least 2x (`DetailLook::fed`): for Same the frame is halved first and redrawn. Feeding the full frame and shrinking the output back loses the drawn detail (measured).
- Default calm is 2 neighbours (flicker equals real footage; 5 only costs time: every neighbour is two extra network frames per part).
- `timeline/retouch.rs`: `Retouch{noise,detail}`, `RetouchMark`, `RetouchShelves`. Order: noise, detail, smooth frames. `render/retouch.rs` stacks layers "detail, clean, original" by their percent.
- A detailed copy has MORE pixels than the original but the same size on canvas: `SourcePicture::display_size` (original) vs `sharpness`/`detailed_size`; `Placement::of_sharper` lets zoomed clips be drawn larger. Forgetting it silently loses the new detail.
- App: `[detail]` = `workspace/detail.rs`; `ClipStyle.detail: DetailCare`; `app/footage_desk.rs` shows noise, detail and smooth frames of the selected clip (plan: `engine/ahead/footage.rs`, work: `cache.prepare`, see `mem:works`); `app/footage_desk/detail_wait.rs`, `session/services/ahead/{pace,stopwatch}.rs` + `engine/detail_pace.rs` = measured card pace and "Best would take…"; `CacheKind::DetailedFootage`; `CacheTask::Detail`; export `make_copies`.
- The helper's `Neural::start(gpu, || orders.wait())` pauses inside a frame while the editor plays.
- Tests: `media-engine detail::` (Radeon), `app::footage_desk::{clean_tests,detail_tests}`, `engine::detail_pace`, `ahead::stopwatch`.
