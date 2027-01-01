# Commands

- The single check: `cargo xtask check` (fmt, architecture rules, clippy twice, all tests, clean tree); after every edit `cargo xtask check --fast`; as in CI `--profile ci-linux` (software Vulkan). After changing a rule `cargo xtask selftest`: it breaks the rules and the behaviour checks (`xtask/src/mutants.rs`, on a temporary copy) and they must turn red; required steps and CI jobs are guarded by `tests/architecture/mandatory.rs`. New place that replaces, moves or removes a file (rule `irreversible`) or reads a channel without naming its end (rule `channel`): add a line to `tests/architecture/lawful.txt` with the count and the test that guards the step. What CI cannot verify: `tests/architecture/ci-unverified.txt`; `cargo xtask check --card [--list]` runs those and the encoder tests on the real card one process at a time (`xtask/src/card`), only with the owner's consent. A test with nothing to check with prints `НЕ ПРОВЕРЕНО: <why>` past capture (`media_engine::test_support::not_checked`). See `docs/core/checks.md`.

- Fast check: `cargo check -p fasticreator --all-targets`; one area: `cargo test -p fasticreator --bins <filter>`.
- Suites (independent, can run in parallel after one build): `cargo test -p media-engine`, `cargo test -p engine`, `cargo test -p fasticreator --bins`, `cargo test -p fasticreator-ui`, native window tests in `tests/`.
- Lint/format: `cargo clippy --workspace --all-targets`, `cargo fmt --all --check`.
- NEVER `cargo test -- --ignored` for the whole workspace or `--ignored export`: encoder tests can hang the GPU. With consent: one at a time, `cargo test -p fasticreator --test export_helper -- --ignored --exact <name>`.
- Visual goldens: `cargo test -p fasticreator --bins capture_visual_candidates -- --ignored` writes `/tmp/fasticreator-golden-candidates`; every picture declares the works strip (`evidence` = no awaited work, `evidence_at_work` = shown, both wait for it); look at the images, then copy to `docs/visual-parity/goldens` with the manifest. Do not use UPDATE_SNAPSHOTS.
- Run: `cargo run -- --fixture demo`, `cargo run -- <project.fcreator> --window 1600x900 --workspace <file>`, `--list-fixtures`.
- Project with real generated media: `FASTICREATOR_LIVE_PROJECT=<path> cargo test -p fasticreator --bins write_live_project -- --ignored`.
- Shell is zsh: quote globs such as `--include='*.rs'`.

Older notes: `mem:history/suggested_commands-until-2026-10`.
