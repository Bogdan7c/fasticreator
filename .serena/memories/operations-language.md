# Language of edits and readings (crate `operations`)

One vocabulary for every client: window journal, SDK, services, future MCP. Schema: `docs/core/language.json`, written by `cargo xtask language --write`, compared by `cargo xtask check`. The same command keeps `docs/core/protocol.json` and `docs/core/program.json` (actions, jobs, readings and answer fields of the program itself, printed by the app: `src/app/described.rs`, window ports = `window_ports`; answers assembled by hand name their fields in `crates/engine/src/ports/answers.rs`, checked by `ports/tests/shapes.rs`; checked only on Linux).

- `commands/*.rs`: tables of operations by area (macro: name, fields, `refuses [...]`, `example`), exhaustive over `EditorCommand`: a new document command does not compile until it has a name. `Operation::parse(op, &input)?.read(&Around)?` -> `EditorCommand`; `Operation::write(&command).print()` -> op + input.
- `wire/*`: types on the wire (units in names or schema, strict: unknown field = `field.unknown`), convert into document types. Numbers of zones, forces, bindings exist only in answers: the project gives numbers.
- `package.rs`: `run(&mut Batch, &[Command]) -> Account` executes a sent package through the document's own `Batch`; `Account::report((before, after), change, variant)` -> created/touched/consequences; `perform(stage, commands)` is the trial. No other way to execute.
- `reads/*`: readings by place and snapshot, paged; `probe`/`availability` run the real edit on a copy, there is no second set of rules.
- `reasons.rs`: every refusal has a permanent name; `refusals.rs` and `blame.rs` add object, field and limits. Refusals of types are collected from schemas; tests compare promised and really given ones by spoiling inputs.
- Text of the person in answers is marked `x-content`; `hide_content` removes it for clients without the right.
- Rule: a new clip accepts nothing that only a separate command can check (keys outside the clip, leads, outlines).
- Tests: `crates/operations/tests/*`, demo project `tests/common/demo.json` (built by the language itself).
- Название шага в истории и событии (`label_of`) — имена операций по порядку; группа (`edit.group`) называется по своим частям, чтобы шаг окна и шаг программы звались одинаково.
