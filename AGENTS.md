ALWAYS CONSULT CONTEXT7 BEFORE EDITING OR WRITING CODE!!!!

Profanity and informal communication are very welcome.

Before starting a coding task:
- Call Serena `initial_instructions` if they have not yet been read in the current session.
- Activate the project.
- Read `mem:core` and the relevant memories.
- If memories are clearly outdated relative to the current code or AGENTS.md, update them before making edits.

After completing code changes:
- Assess whether architectural boundaries, public/internal APIs, workflows, validation commands, important invariants, known limitations, or the locations of key tests have changed.
- If so, explicitly update the relevant Serena memories through `write_memory`/`edit_memory`.
- If the changes are local and do not change project knowledge, do not update memories, but state in the final response that memory updates were not required.

WHEN SOLVING CODE PROBLEMS, FIND THE ROOT CAUSE, NOT JUST THE SYMPTOM!!

## Rules for writing tests

Always write tests in the code that verify working functionality, rather than only helpers or particular internal stages. For example, test that video from a source is not merely read, but actually played back (reaches the rendering stage).

The user does not have a programming background, but takes responsibility for important architectural decisions. When asking a question, explain the options in plain language so the user can understand them and choose an appropriate option.

This is "vibe coding taken to the max": we are not asking AI to do everything for us; we make decisions, understand the process, and learn AI-assisted development.

Use MCP Serena automatically for coding tasks:
- Before starting a coding task, call Serena `initial_instructions` if they have not yet been read in the current session.
- After activating the project, read the relevant Serena memories, starting with `mem:core`, if onboarding has already been completed.
- To explore code, first use Serena `get_symbols_overview`, `find_symbol`, `find_declaration`, `find_referencing_symbols`, and `find_implementations`, rather than reading entire files unnecessarily.
- Before changing a boundary/API, check references, implementations, and diagnostics through Serena.
- For safe, targeted changes to an entire symbol, prefer Serena symbolic editing when it is more precise than a regular patch.
- If Serena onboarding has not been completed, complete it before the first substantial project task and write the memories.

If an important decision needs to be made during the work, stop, ask the user, and discuss it.

## Architectural rules for new features

The project is no longer a prototype. Implement new features so the system can be extended, tested, and repaired in specific areas without rewriting neighboring modules.

These rules apply to every part of the project: player-core, render, decoder, worker, session/tick, media opening, diagnostics, config, and future modules. `PlaybackPipeline` is an example of this approach, not an exception.

1. A module owns its data and invariants. External code must not read or modify its internal fields directly when the operation can be expressed through a meaningful internal API.

2. Internal APIs must describe intent, not storage layout. Good examples: `can_send_video_decode_packets()`, `release_frame_to_video_decoder()`, `drain_completed_*()`. Bad example: inspecting a specific field in another module for convenience.

3. Do not couple modules through knowledge of a particular implementation. `session`, `tick`, scheduler, decoder, render, and pipeline must depend on contracts and boundary methods, not on whichever thread, queue, backend, or field happens to be inside.

4. Keep ownership and lifecycle responsibilities at the correct layer. Do not hide important decisions about ownership, release, generation, scheduler semantics, or accounting inside a "convenience" method if that changes a layer's responsibility.

5. If a new feature requires direct access to another module's field, treat that as an architectural smell first. Either add a small method to the state owner or explicitly explain why direct access is actually necessary here.

6. Boundary methods must preserve existing error and state semantics: absent resources, backpressure, fatal errors, no-ops, counters, and release paths must not be collapsed into a single generic `bool` when the caller needs to distinguish them.

7. For every new boundary/API, add focused tests for an absent resource, an active fake/stub, an error, edge-case accounting, and confirmation that the method does not change state it should not own.

8. Do not combine cosmetic refactoring with a feature. An architectural boundary change must be a separate, deliberate change with a clear reason and validation.

9. Before implementing a feature, briefly describe the architecture: which modules own the state, which methods form the boundaries, which invariants must not be broken, and which tests will enforce them.

## Five mistakes we do not repeat

Owner's rule (01.01.2027). Independent reviews kept finding the same few mistakes in different modules. These rules hold for every change, by a person or an agent. Words alone did not stop them, so each rule has an automatic check, and new code falls under it by itself.

1. **Check again right before the step that cannot be undone.** Replacing or deleting a file, writing into the project, granting a right, opening the microphone: everything the decision rests on is checked after the last wait, not before it. Check the thing itself, not its address: under the same path, number or name there may already be another one. Compare everything the work has read and everything it will overwrite. A late result never overwrites a newer decision of the person.
2. **"Unknown" is never "yes".** No answer, a closed channel, a missing mark, a dropped frame, a half-made input are outcomes of their own, with a name. They are never read as success, as "nothing has changed" or as plain silence. Every wait ends: by an answer, by a named refusal or by a limit.
3. **One fact has one owner.** Everyone else asks the owner. What the person reads on the screen and what the core allows or does come from the same place. Two ways to do one thing (remove a role, take a role off) run the same code. Changing one part of a combined state never resets or widens the other parts.
4. **A test proves the result, not the name.** It checks what changed, where, how many times and what the person is told, and that nothing else changed. For work that takes time it also changes the world in the middle: an edit by hand, undo, another variant or project, a replaced file, a revoked right, a cancel. A stand must not add frames, retries or waits that the real program does not have.
5. **An accepted action reaches its end without the next frame.** The window may be minimized or closed right after the click. What was ordered, stopped or confirmed is handed over in the same frame.

Before handing work over, the author answers these five points in writing: where each applies in the change and which test proves it. For work that replaces or deletes files, changes rights or opens the microphone, the independent review reads the design before the code is written.

Where the checks live: `docs/core/checks.md`, section "Five mistakes".

## The process learns from every finding

Owner's rule (02.01.2027). The goal is to need an outside model less and less, without drowning in rules. Kinds of mistakes, the reader's questions and the numbers: `docs/core/review-loop.md`.

1. **A finding is closed twice:** the code is fixed, and a general check learns to catch the whole kind. The proof is that the check is red on the old code. When no cheap check exists, the journal says so and why.
2. **Fix the kind, not the scenario.** Before the fix, list the neighbouring paths that answer the same question or do the same thing. Fixes themselves were a frequent source of new findings.
3. **The author does not review their own work.** A change that saves or deletes the person's work, changes rights, opens a device or does anything else that cannot be undone is read before the merge by a fresh agent of the strongest available Claude model that has not seen the author's reasoning, with the questions from the journal. One wide read per change; after that only the fixes are read again. A rare finding that loses no work and opens no access goes to `docs/backlog.md`. Everything else gets the ordinary self-review.
4. **Reading does not find everything.** Code from point 3 is also tested by going through its calls to the outside one by one: each call fails, hangs, returns damaged data, and the program is killed before and after it.
5. **A new rule needs a new kind.** First try to sharpen an existing rule or check. A rule or check that has caught nothing for two stages is removed or merged.
6. **Count it.** The journal keeps how many findings were caught by our own checks, by our readers and only by an outside review. If the last number does not fall, the process is wrong, not the people. An outside model still reads irreversible code until the journal shows that it finds nothing serious.

## GPU-first, CPU-orchestrated

Owner's rule (26.12.2026). Every design in Fasticreator starts from this principle. The processor decides what to do; the video card does the mass work.

1. Work that grows with the number of pixels, copies, points or particles belongs on the video card, preferably inside the shader that uses the result. The processor owns the document, the order of work and values that are single per layer or per frame.
2. Results stay in video memory and feed the next computation or drawing directly. This is strict for all physics, old and new (owner, 26.12.2026: rigid bodies and letters, ropes, cloth, soft bodies, fracture, fluids, smoke): the full state, its history and its snapshots live only in video memory, and drawing reads them there. The processor never keeps trajectories and never uploads a simulated state back; it receives compact answers made on the card (hit events, the bounds of a selected object, one picked body), and their size does not grow with the number of bodies, knots or particles. Reading them back is allowed only for a consumer that lives on the processor (selection frames, clicks, files, tests), and only for the part it needs.
3. Processor time spent on preparing a frame must stay almost flat when the number of objects grows from thousands to hundreds of thousands. A feature with many objects is measured for this, next to playing video, before it is merged.
4. Where something is computed follows from where its result is needed, not from a tuned threshold. Preview and export compute the same thing in the same place.
5. This is not a dogma: one number per frame is cheaper on the processor. Processor work that grows with the count needs a measurement and a written reason. Exceptions the owner has already approved: software decoding of what the card cannot decode, proxies written by a processor encoder when the person picks one, and physics kept beside a project: it is computed on the card, stored in a file and loaded back.
6. Project files never depend on a processor, its instruction set or a video card maker. Shaders are written in WGSL so that other backends (Metal) stay possible.

## One core, many clients

Owner's rule (26.12.2026, block 4.Core). Plan, coverage and evidence: `docs/core/plan.md`. The rules hold from the first step of the block; names of modules and commands are filled in as they appear.

1. Every operation that edits or controls computation has one common programmatic entry. Every meaningful state and result can be read through a structured output, subject to rights. UI, CLI, JS, SDK, services, control panels and the future MCP use the same core.
2. Adapters never mutate the document directly and never duplicate rules, history or invalidation. Visual layout does not define what an action means. Client-local state is separate from the confirmed project.
3. When UI or UX changes, programmatic control, reading, errors, events and verified user scenarios survive. A new function brings, in the same work, its description, rights, observability, a line in the coverage matrix and an independent test of its result.
4. Until the owner decides otherwise, intentional API changes are allowed. Reflect a contract change in every client, test and document. Never hide a regression by refreshing a golden.
5. Long operations are versioned, observable and have defined cancellation. Reading and diagnostics run alongside editing. A late result never overwrites a newer edit.
6. Do not put a mandatory network, window, operating system, driver, MCP or heavy serialization into the local path. Isolate platform details. Keep the fast GPU path and the budget of light diagnostics.
7. Rights are checked in the core. The journal, subscriptions and intermediate resources never go around them. Storage settings and disconnecting a client are obeyed by every adapter.
8. Before a merge, run the mandatory checks, including live scenarios. A difference between UI and API, a silently skipped check, a new bypass, lost data or an unexplained regression is not accepted. This holds for the future 3D too.
9. Audio time is counted in samples and does not depend on frames per second. The device callback never waits for the GPU, UI, network or journal. Generators and DSP go through one graph. There are no intermediate copies between compatible GPU passes; for every outer boundary the real path is measured and stated.

Where the rules live (contracts: `docs/core/contracts.md`; how clients connect: `docs/core/clients.md`):

| Rules | Code and documents |
| --- | --- |
| 1 | `crates/kernel` (the session every client talks to), `crates/operations` (command and query registry), `crates/protocol` (messages), `crates/channel` (local and web doors), `crates/client` (SDK), `src/serve` (headless service); `docs/core/language.json`, `docs/core/protocol.json` |
| 2 | `crates/document` (the document and `EditorController`); only the kernel session holds it, architecture rule `bypass` |
| 3 | coverage matrix `docs/core/coverage/*.jsonl` and `docs/core/coverage.md`, checked by `tools/coverage_check.py` |
| 4 | `cargo xtask language` (`--write` after an intentional contract change) |
| 5 | `crates/kernel/src/jobs`, `docs/core/events.md`, `docs/core/variants.md` |
| 6 | typed local path `crates/kernel/src/session/typed.rs` (`crates/kernel/tests/local_path.rs`), sleeping doors (`crates/channel/tests/idle.rs`), diagnostics `crates/recorder` and `crates/trace` |
| 7 | `crates/kernel/src/rights`, connectors `src/session/door` |
| 8 | `cargo xtask check` before a merge, `cargo xtask check --fast` after each edit, `cargo xtask selftest` after changing a rule; what CI cannot verify: `docs/core/checks.md`; speed before and after, price of diagnostics: `tools/budgets`, `docs/core/budgets.md` |
| 9 | `crates/sound`, `crates/media-engine/src/audio` |

## "Build it yourself": nothing the user could want to choose is hardcoded

Owner's rule (24.12.2026). The editor is a set of parts the user assembles: every behavior a person may reasonably want different is a setting, with a sensible default, so nobody has to open Settings to get a good result.

1. Before writing a literal, ask whether a user could want another value: thresholds, delays, limits, lengths, sizes, counts, formats, codecs, bitrates, quality steps, model choice, "smart" criteria, what happens automatically, what is remembered. If yes, it is a setting. Offer an open choice instead of a closed list when the engine can do more (for example, any FFmpeg encoder plus its options, not just our eight formats).
2. Where it goes:
   - a choice people will make: the Settings window or the panel it belongs to, stored in `workspace.toml` (`src/workspace/*`);
   - a rare or expert knob: the same file without a control, documented next to the field;
   - look and geometry: `src/config.rs`, theme palettes and `LayoutConfig`;
   - a property of the edit itself (frame size, effect values): the project document.
3. Every setting has a good default, limits (a silly number from the file is clamped, not trusted), a plain-language label, and a test that the setting really changes behavior. "Reset" returns the default.
4. No dummy controls: a setting appears together with the behavior behind it.
5. A constant may stay in code only if changing it would break correctness or make no sense to a person: format versions, protocol names, math and color standards, memory safety limits, test data. Such a constant has a comment that says why it is not a setting.
6. A module receives its settings as a parameter from its owner. Engine crates never read settings files and never keep a second copy of a default.

Reviews (own self-review and any review tool) must list every new literal that breaks this section and propose where it should move. See `REVIEW.md`.

## Low entry, professional depth

Owner's rule (24.12.2026). The editor must not scare a beginner and must satisfy a professional.

1. Complexity grows only when the person asks for it: ready result first, a few knobs next, everything else behind an explicit step (open the graphic, open curves, right click). A feature that adds something to the first level must justify it or remove something else from there.
2. Before each feature or stage step, research what people hate about it in the leading tools and how those tools solve it. The goal is to be better than all of them, not to copy one.
3. After each stage and each visible step, check it by hand in the live window (kwin-mcp), not only with tests.
4. The architecture must not block later growth: anything After Effects or Blender can do may be needed one day. When a decision would close such a door, stop and discuss it with the owner.

## Stage workflow

Owner's rule (25.12.2026). A stage (`docs/motion.md` and later plans) is split into steps, each on its own branch.

1. **Before a stage:** research the pains of the leading tools, show mock-ups and the list of steps, get the owner's yes.
2. **Each step:** implement, run the tests, check by hand in the live window (kwin-mcp), fix every bug and oddity found, check
   again. When all is well, merge into `main`, push to GitHub and go straight to the next step without asking.
   If the step touches anything that cannot be undone ("The process learns from every finding", point 3), its design is read
   before the code is written and its code before the merge.
3. **Stop and ask only at a product fork:** what the product does, its UI, UX or abilities, when the approved plan and
   mock-ups do not answer it. Technical choices are made without the owner and explained in the report.
4. **End of a stage:** build a demo project by hand in the live window that shows every new ability, fix the bugs and
   oddities found on the way, check again, and leave the window open: the owner tries it. The next stage waits for them.
   Look through the journal in `docs/core/review-loop.md`: what the checks caught, what only outsiders caught, which rule or check
   to sharpen and which to remove. Tell the owner the numbers in plain words.
5. Never merge a step with failing tests, an unchecked live window or irreversible code nobody but its author has read: say what
   is wrong instead.
6. **Bugs in older parts, unrelated to the step:** fix small ones at once in a separate commit with a test; put large ones in
   `docs/backlog.md`. A critical one, which blocks the work or can damage a project, is fixed at once whatever its size.
7. The live check starts without asking, even if the owner is at the computer. On their "stop", hands off at once.

## Neural model licenses

Owner's rule (24.12.2026): the code is free and people may earn money with what they make in the editor. A model used by default must allow commercial use. A non-commercial model may only be an opt-in choice with a plain warning next to it. Do not remove or block such models: a person decides for themselves and may pick any model from the list. Check the license of the weights themselves, not only of the code, and write it in `catalogue.toml`.

## Module size and Rust API design rules

1. Do not bloat central modules or crates. For Fastiplayer, this is especially important for `app-egui`, `player-core`, `render-wgpu-video`, `video-frame-contract`, and `video-backend-api`: new logic must go into the module that owns the relevant state and invariants, not the largest or most convenient file.

2. If a file is already approaching 700–800 lines, put a new feature in a separate module by default. An exception is acceptable only for a small, local change; in that case, explicitly explain why a new module would reduce readability or fragment one coherent invariant.

3. New Rust boundary/internal APIs must be self-documenting at the call site. Do not add positional `bool` arguments, ambiguous `Option` values, or numbers or strings with unclear meaning when an `enum`, newtype, named method, or separate intent method can express that meaning. If an existing API forces an unclear literal, add a short comment naming the parameter at the call site.

Write clean, maintainable, production-ready code.
Propose the architecture first, then implement it.
After implementation, perform a self-review and improve the code if you find problems.
Do not sacrifice readability for brevity.
Document production code thoroughly in Russian so the owner can understand it.

Comment key production-code logic, non-obvious decisions, and important invariants in Russian so the owner can understand them. Do not comment every line or merely restate the syntax.

The following are prohibited:
- Putting everything in one function.
- Using unclear names such as `data`, `temp`, `obj`, or `arr` without context.
- Silently ignoring errors.
- Hardcoding configuration or anything the user could want to choose (see "Build it yourself").
- Mixing input/output, business logic, and formatting.
- Writing "magic" code without an explanation.
