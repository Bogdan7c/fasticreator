# Timeline geometry (step 09)

Owner of every time↔pixel translation in the panel. Deliberately egui-free and window-free so the
step-09 acceptance ("ten one-second clips at 2 px/s are two points wide and match the ruler") is
provable by `cargo test` alone.

## Where the state lives

| Concern | Owner |
| --- | --- |
| Time↔pixels, zoom, scroll arithmetic | `timeline::view::TimelineView` (value type, per frame) |
| Zoom mode (fitted vs manual) + top-left visible time | `state::timeline::TimelineState` |
| Tick step / labels of the ruler | `timeline::ruler::RulerPlan` |
| Panel sections and frame areas | `timeline::layout::{PanelSections, TimelineFrame}` |
| Scroll thumb geometry | `timeline::scrollbar::ScrollBarGeometry` |
| Working range of the project (may be empty) | `model::time::TimeSpan` |

`TimeSpan` (start, exclusive end, may be empty) exists because `TimeRange` requires at least one tick
and therefore cannot describe an empty project. `TimeSpan::of_project(content_duration)` is the
working range; markers do not extend it.

## Hard rules

- **One translation.** `TimelineView::x_for_time` / `time_at_x` / `width_of` are the only conversions.
  Never write `seconds * pixels_per_second` in a panel or widget again.
- **Coordinates are relative to the left edge of the clips area.** `TimelineFrame::screen_x` /
  `time_at_screen_x` add/subtract `clips_x().min` exactly once, at the drawing site.
- **Clips are placed absolutely.** `clip_chip` receives a finished `Rect`; it must not allocate space in
  a layout chain. A decorative minimum width may only widen the *hit* area
  (`TimelineFrame::clip_hit_range`), never the geometry — otherwise the clip shoves its neighbours and
  desynchronises from the ruler.
- **Panel coordinates vs scroll-content coordinates.** Horizontal coordinates are identical in both
  (the timeline does not scroll sideways), vertical ones are not: the scroll content starts at its own
  top and moves with the scroll. Track rows therefore use `TimelineFrame::clips_at(row)`, which takes
  the horizontal from the panel and the vertical from the row. The scroll area covers exactly
  `frame.tracks()` so the first track cannot hide under the ruler.
- **Layer order in the panel:** tracks (with scroll) → ruler → scroll bar → playhead → playhead time.
  The playhead is drawn last so the ruler ticks never cut its line.
- **Zoom keeps an anchor.** `zoom_around(factor, anchor_x, …)`; the wheel uses the pointer,
  the toolbar buttons use `toolbar::anchor_for_playhead` (playhead if visible, else the middle).
- **Fitted project has nothing to scroll.** `TimelineZoom::Fit` rounds the scale *down*
  (`f32::next_down`) and `visible_span` rounds ticks *up*, so a fitted project never shows a phantom
  scroll bar. `ScrollBarGeometry::can_scroll` tests thumb travel, not duration comparison.
- Visible window is presentation: it is never written to the project file or to `workspace.toml`.

## Ruler

`RulerPlan::for_view(view, frame_rate)` picks the first step of a ladder (frame multiples of the
project fps → seconds → minutes → hours) whose on-screen spacing reaches `MIN_TICK_SPACING_PX` for
minor ticks and `MIN_LABEL_SPACING_PX` for labelled ones. `LabelPrecision::Frames` (label carries a
frame number via `format_timecode_frames`) is used when the labelled step is under a second, otherwise
`LabelPrecision::Seconds` (`format_timecode_compact`). Division times are exact ticks aligned with
`rem_euclid`, so they always land on the frame grid — including 30000/1001.

## Mouse and keyboard

- Wheel over the body (`ruler ∪ tracks`): with the zoom modifier (`Modifiers::COMMAND`) → zoom around
  the pointer; otherwise `smooth_scroll_delta.x` (horizontal wheel / Shift+wheel) → horizontal scroll.
  Vertical wheel is left to the `ScrollArea`.
- Ruler click → `TimelineFrame::time_at_screen_x` → `PlayerState::set_playhead`.
- Clip click: tool `Split` splits at the playhead, otherwise toggles selection by `ClipId`.
  Clip hit rects are drawn with `ui.interact(rect, ui.make_persistent_id(("timeline_clip", id)), …)`.
- Scroll bar drag uses `response.drag_delta().x` per frame (the thumb never jumps under the cursor);
  a click on the track centres the thumb on the pointer.

## Tests

- Window-free geometry: `src/timeline/view.rs`, `ruler.rs`, `layout.rs`, `scrollbar.rs`,
  `src/state/timeline.rs`, `crates/document/src/model/time.rs` (all `#[cfg(test)] mod tests` at the bottom).
- Real panel frame (headless): `src/ui/timeline/tests.rs` — finds chips by fill colour and ticks by
  colour+band, so it asserts what a consumer sees, not the code path.
- Toolbar keyboard/mouse: `src/ui/timeline/toolbar.rs` tests.
- End-to-end action route: `app::tests::timeline_clicks_reach_the_document_and_the_playhead`.
- Acceptance table: `docs/ui-readiness.md` §5.13.


## Раскладка keyframe-lanes (шаг 16)

- `PanelSections::split` получает `keyframes_expanded` и резервирует отдельную область между toolbar и ruler только при раскрытии. Скрытые lanes имеют высоту 0, поэтому старая геометрия дорожек не сдвигается.
- `ui::timeline::keyframes` получает готовые `TimelineFrame` и `TimelineView`: преобразование local key time → global time → screen x проходит через те же APIs, что и clips/ruler/playhead.


## Поиск видимой части при перекрытиях

- Дорожка владеет ленивым max-end индексом `model/project/clip_intervals.rs`; read boundary `Track::clip_indices_in_window(first, last)` учитывает произвольные концы интервалов. `ui/timeline/visible.rs` получает список видимых индексов и добавляет только ведущий offscreen клип жеста. Не делать двоичный поиск по end и не расширять сплошной диапазон до ведущего клипа.
- Вертикальная виртуализация использует `TrackRows` и show_viewport; widget ID клипа не зависит от row UI/TrackId, иначе live move на другую дорожку теряет ввод. Индекс, инвалидация, dirty/clone-инварианты и новые UI-тесты: `mem:viewport-caches`.
- Заголовок дорожки рисует `ui/timeline/track_header.rs`; имя клипа держится в видимой части плашки (`widgets/clip.rs::paint_title`).
