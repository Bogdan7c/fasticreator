# Formulas (expressions), `crates/formula`

Plan and reasons: `docs/expressions-plan.md`; measurements: `docs/expressions-research.md`. Approved 26.12.2026.

- Text -> `tree` (parser) -> `meaning` (types) -> `graph` (one program of scalar ops: folding, same things once, unused dropped). Executors: `Formula::now` (one value), `Batch` (packs of 256, splits shared and own work by itself), `Formula::wgsl` + `wgsl::LIBRARY` (function for any shader). Only the text is ever stored.
- `numbers.rs` and `library.wgsl` are the same arithmetic twice: change them only together. No NaN/infinity: `x/0`, `sqrt(-1)`, `ln(0)` = 0; `finish` cleans every number from outside and every answer.
- **Answers of a released language version are frozen** (`answers_are_fixed_forever`). Other arithmetic = new `Version`; an unknown newer version is not guessed.
- `rand` is integer inside, exact on CPU and card, depends only on place and seed.
- `Width.at(time - 1)` = `Op::Read`: works on the CPU, refused by WGSL (`NotOnCard`) until knob curves live in video memory (stage 4).
- No loops; limits: text length, nesting, operations (constants: protection, not settings).
- Tests: `crates/formula/src/tests.rs`, `crates/formula/tests/on_card.rs` (CPU = video card; keeps the language possible on the card).

## In the app (step 7 of stage 3)
- A formula is one more kind of link: `LeadSource::Formula(Box<LeadFormula>)` in `crates/document/src/model/lead/formula.rs`; decided only in `keyframe/settled.rs` through `Lead::shown`. `LeadFormula` keeps text, language version, seed, links (name in the text + `pieces` by permanent ids) and compiles once; the compiled part is not in equality or the file.
- `Lead::groups()` = every leading knob with its pieces (one for a plain link, any number for a formula). Circles, cuts, copies and lost sources in `crates/document/src/model/project/leads.rs` work with groups; use it, not `pieces()`, for anything about dependencies.
- `crates/document/src/model/project/formulas.rs`: `check_formula`, `unusable_link`, names (`plain_name`, `links_by_name`), baking with return (`KeptMotion`, `awake`). Baked or orphaned formula stays asleep (`is_on == false`) and remembers what was under it; a sleeping one may have dead links, but never a circle.
- A wrong text or an unknown newer version never stops the project: the knob keeps its own value and the text is saved back untouched.
- File: `crates/document/src/project_file/formulas.rs`, `FORMAT_VERSION` 41.
- Window: `src/ui/inspector/formula/` (`draft` = text being typed, `pick` = choosing a knob by a click, `words` = examples and functions). Only an understood formula goes to the document; the typed one lives in egui memory.
- A label menu must not cover rows that have buttons in the label place (curves, ranges): see `explain_knob`.
- Tests: `src/app/formula_tests.rs`, `formulas_tests.rs`, `project_file/tests/leads.rs`, `parcel_tests.rs`, random edits.
