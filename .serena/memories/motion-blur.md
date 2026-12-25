# Motion blur (motion stage 1, step 6)

## Engine `crates/media-engine/src/render/sweep/`
- `VisualClip::shutter: Option<LayerShutter>` (`timeline/shutter.rs`). `None` = off OR the clip cannot move: the app decides, so still clips cost nothing. `open_shutter` is centred on the frame and never leaves the clip range; `MediaSegment::frame_inside` scales it inside compounds (`Scene::frame`).
- `travel.rs`: looks at the points of the layer 5 times; < 0.75 px -> ordinary drawing (bit-identical, goldens unchanged). A jump (Hold key) is found by bisection and the shutter is cut there: no ghosts.
- `pass.rs` + `shaders/sweep.wgsl`: mean IN LIGHT of finished frames, blend modes included. Accumulates the CHANGE of the ground (untouched points stay exact), sums over several passes in `Rgba32Float`. `Sweeping::add` takes pictures one by one - never build them all first, video memory explodes.
- Flying title letters: a new title picture per place (`letters_at` tells if letters move); effects are re-run on each.
- `Backdrop::Black` (top canvas) vs `Unknown` (compound, transition side): over an empty canvas light is counted as over black. A future transparent export must use `Unknown`.
- Masks: all fixed to the clip -> drawn on the picture and travel; any fixed to the frame -> whole list stands on the canvas.
- Cache print (`stacks/print.rs`) asks the style 9 times inside the shutter.

## Model
`model/motion_blur.rs` (`MotionBlur` of the project: enabled, `ShutterAngle`, `BlurSamples`; `ClipBlur::{ByProject, Off, Own}`), `project/smear.rs` (`moves_on_screen`, `set_clips_blur`), command `SetClipsBlur`, plan `PlaybackClip::shutter()`. File format 29. A new knob that moves the picture must be added to `smear::moves_picture`.

## UI
`inspector/motion_blur.rs` (row only when the clip moves or has its own choice), `ui/export/habits.rs` (project habits: act at once, without Apply).

## Tests
`render/sweep/tests.rs` (run on lavapipe too; `price_of_the_blur` measures), `engine/blur_tests.rs`, `app/motion_blur_tests.rs`, `project/smear_tests.rs`, `project_file/tests/motions.rs`, random edits.
