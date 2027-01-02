# Done checks

- All suites from `mem:suggested_commands` pass; clippy without warnings both with `--all-targets` and without it (tests turn on `gpu/readback` and `media-engine/test-support`, which hides dead code of the normal build); fmt clean.
- A feature has a test through its real path: key or click -> document -> what is shown. Engine features check pixels/samples of generated files, UI features use `egui_kittest` windows with `crates/engine/src/fake.rs`.
- Interface changes: look at the golden candidates before accepting; run the app once on a live project.
- Text that never fits or controls that do nothing are defects.
- Portable crates also run on Windows: a path that goes to rights or to the disk in a test is built with `document::test_support::full_path` (a bare `/a` is not absolute there), and "the whole file system" is the root of every drive the test touches. No architecture rule catches this. To run them here: `cargo test --target x86_64-pc-windows-gnu` with mingw as linker and Wine as runner (needs `rustup target add x86_64-pc-windows-gnu`); four long-file-name tests of `document` fail under Wine only.
- Shortcut changed -> `docs/editing.md`; engine behaviour changed -> `docs/media-engine.md`.
- A checked step of an approved stage is merged into `main` and pushed (AGENTS.md, Stage workflow).

Older notes: `mem:history/task_completion-until-2026-10`.
