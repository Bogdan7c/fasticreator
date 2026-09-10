# Stack

- Rust edition 2024, package `opencut` 0.1.0.
- Only runtime dep: `eframe = 0.36` (egui 0.36.2).
- Native Linux window via winit/eframe. `with_decorations(false)` — custom title bar.
- egui 0.36 notes: `Ui::style_mut()` returns `&mut Style` (not closure). `TextEdit::frame` takes `Frame`, use `Frame::NONE`. `Margin::same(i8)` / `symmetric(i8,i8)`. `Panel::top/left/right/bottom` + `exact_size`.
- No extra crates (no chrono, no images). Icons are Painter geometry.
- Toolchain: rustup has `stable`; default may be unset — use `RUSTUP_TOOLCHAIN=stable`.