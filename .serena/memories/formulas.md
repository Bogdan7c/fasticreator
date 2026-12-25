# Formulas (expressions), `crates/formula`

Plan and reasons: `docs/expressions-plan.md`; measurements: `docs/expressions-research.md`. Approved 26.12.2026.

- Text -> `tree` (parser) -> `meaning` (types) -> `graph` (one program of scalar ops: folding, same things once, unused dropped). Executors: `Formula::now` (one value), `Batch` (packs of 256, splits shared and own work by itself), `Formula::wgsl` + `wgsl::LIBRARY` (function for any shader). Only the text is ever stored.
- `numbers.rs` and `library.wgsl` are the same arithmetic twice: change them only together. No NaN/infinity: `x/0`, `sqrt(-1)`, `ln(0)` = 0; `finish` cleans every number from outside and every answer.
- **Answers of a released language version are frozen** (`answers_are_fixed_forever`). Other arithmetic = new `Version`; an unknown newer version is not guessed.
- `rand` is integer inside, exact on CPU and card, depends only on place and seed.
- `Width.at(time - 1)` = `Op::Read`: works on the CPU, refused by WGSL (`NotOnCard`) until knob curves live in video memory (stage 4).
- No loops; limits: text length, nesting, operations (constants: protection, not settings).
- Tests: `crates/formula/src/tests.rs`, `crates/formula/tests/on_card.rs` (CPU = video card; keeps the language possible on the card).
