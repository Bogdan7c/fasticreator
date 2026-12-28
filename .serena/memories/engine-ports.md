# Engine ports: frames, sound, export, diagnostics for kernel clients (`crates/engine/src/ports`)

Human-readable: `docs/core/clients.md` §8, `docs/core/contracts.md` §7. The same ports serve the window and `--serve`; `src/session/engine_ports.rs` (`EnginePorts`) wires them, `EnginePorts::absent()` is for programs that compute nothing.

- `Workshop` = whose card: `LentCard` (window lends gpu + shelves every frame while the door is open, `EditorApp::lend_card`), `OwnCard` (service opens `Gpu::headless` on the first request and remembers a refusal in the answer `card.not_opened`).
- Two steps: `MediaResources::prepare` parses and names the exact bytes (no card needed), the kernel reserves room, only then `Prepared.make(&stop)` runs. `stop` goes up when the client left, lost the right, the project changed or the program closes; check it with `studio::go_on` before every expensive step.
- `Studio` = one worker thread per kind (frames, sound) with a short queue (`[clients] engine_waiting`, refusal `engine.busy`); rests after `engine_rest_seconds`; `close()` refuses all who wait at once, stops the current errand, later requests get `engine.closing`.
- `frames.rs`: resource `project.frame`. In-process client gets `SharedFrame` (video memory, no copy); another process gets bytes through `media_engine::render::Handout`, the only read-out path besides tests. Limits of size live in `ServingLimits`, never in the engine.
- `sounds.rs`: resource `project.sound`; always starts the mixer over, so samples equal a file exported from that place.
- `exports.rs`: action `export.video` = a kernel job + the shared `ExportDesk` queue; `ExportWorker` moves the queue (a minimized window does not), `Finished::{StaysListed, IsForgotten}`. The job carries its input as `kernel::Errand`. The order pins the folder (`FolderMark`) and forbids replacing (`IfTaken::Refuse`) down to the helper; the carrier watches its own `Attempt`, so a retry from the window does not change it. Helper words (paths, names) never go to a client: only `EngineRefusal::name()` in `why`; the service prints details to stderr.
- `diagnostics.rs`: `diagnostics.*` through `Witness` (weak link to the black box), `engine.{memory,cache,physics}`. `read_deep` is not in any level of rights: launch flag `--diagnostics`; export without asking: `--export`.
- `whole_montage.rs::WholeMontage` is the one way to build a montage from a project for a helper or a client; lost files and unsteady ranges are asked there, per `Side` (picture / sound / both): a frame ignores lost music unless something moves to it, sound ignores lost pictures; an instrument that answers hits adds only the clips with physics and the forms matter pours from.
- `inputs` of a frame that was not drawn whole is empty: it must never be reused.
- Lacking things (`Lacking`: source, steady_path, clean_voice, improved_copy, smooth_frame, object_mask, cover) are named, not computed; the service prepares nothing ahead.
- Closing order in the window: `engine_ports.pause()` (waiting ones refused at once) -> door -> `engine_ports.close()` -> `lent_card.take_back()` -> playback; changed their mind -> `resume()`.

Tests: `ports/tests`, `src/app/{client_frame_tests,neighbour_export_tests}.rs`, `src/serve/tests.rs`, `tests/{serve_engine,guide}.rs` (dialogs marked `dialog with a card` need a card).
