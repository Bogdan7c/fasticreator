# Статус подготовки движка

Обновлено 2026-10-07. Выполнены S01–S20 в границах подготовки. UI следует observed ProjectClock/StreamingPlayback через отдельный simulation bridge; реальный media runtime ещё не подключён.
S03-fix и согласованный S03-fix-backend выполнены; все focused gates проходят. S04–S07 выполнены: owned plan, active instances/capabilities, typed time mapping/seek acceptance и отдельные общие часы без аудио; S08 выполнен: общий fake audio output, input ports, consumed sample clock и buffering. S09 выполнен: neutral external clock boundary в core, source bridge и worker wake без seek. S10 выполнен: continuous protocol/identities, nonblocking executor/receipts, controllable fake и recording delivery. S11 выполнен: staged-install host, injected preparation/resource assembly, production receipts и confirmed install до recording consumer. S12 выполнен: lifecycle без pending requests, Empty Stop, retained retirement и production exact release/physical join.

| Этап | Статус | Зависимости | Handoff |
| --- | --- | --- | --- |
| S01 | done | — | [S01](sessions/S01.md) |
| S02 | done | S01 | [S02](sessions/S02.md) |
| S03 | done | S02 | [S03](sessions/S03.md) |
| S03-fix | done | S03 | [S03-fix](sessions/S03-fix.md) |
| S03-fix-backend | done (approved production fix) | S03-fix test adaptation | [S03-fix-backend](sessions/S03-fix-backend.md) |
| S04 | done | S03 + S03-fix | [S04](sessions/S04.md) |
| S05 | done | S04 | [S05](sessions/S05.md) |
| S06 | done | S05 | [S06](sessions/S06.md) |
| S07 | done | S06 | [S07](sessions/S07.md) |
| S08 | done | S07 | [S08](sessions/S08.md) |
| S09 | done | S08 | [S09](sessions/S09.md) |
| S10 | done | S09 | [S10](sessions/S10.md) |
| S11 | done | S10 | [S11](sessions/S11.md) |
| S12 | done | S11 | [S12](sessions/S12.md) |
| S13 | done | S12 | [S13](sessions/S13.md) |
| S14 | done | S13 | [S14](sessions/S14.md) |
| S15 | done | S14 | [S15](sessions/S15.md) |
| S16 | done | S15 | [S16](sessions/S16.md) |
| S17 | done | S16 | [S17](sessions/S17.md) |
| S18 | done | S17 | [S18](sessions/S18.md) |
| S19 | done | S18 | [S19](sessions/S19.md) |
| S20 | done | S19 | [S20](sessions/S20.md) |
| S21 | pending | S20 | — |
| S22 | pending | S21 | — |
| S23 | pending | S22 | — |
| S24 | pending | S23 | — |
| S25 | pending | S24 | — |
| S26 | pending | S25 | — |
| S27 | pending | S26 | — |
| S28 | pending | S27 | — |
| S29 | pending | S28 | — |
| S30 | pending | S29 | — |

## Evidence и ограничения

- [Карта переноса](../../docs/engine-preparation/import-manifest.md): 24 first-party crates + 7 patches; pinned commit подтверждён.
- [Baseline](../../docs/engine-preparation/baseline.md): native 638 pass / 0 fail / 2 ignored; check/build/fmt проходят.
- cros-libva upstream LICENSE восстановлен с точной revision/hash; blocker отсутствует.
- [Pristine provenance](../../docs/engine-preparation/evidence/S02-pristine-provenance.json): 1002 donor blobs + отдельная recovered LICENSE; bytes/modes/file set проверены.
- [S03 evidence](../../docs/engine-preparation/evidence/S03/validation.json): workspace default 2696 pass / all-features 2727 pass, check/build/fmt pass. Independent fresh-target offline default/all-features check/test/build pass; original checkout и donor скрыты.
- Standalone seven patch suites S03: 178 pass. После S03-fix/S03-fix-backend: cros-codecs default62 pass, backend123 pass, VAAPI с local cros-libva126 pass / 38 ignored. Production backend-only blocker закрыт отдельным согласованным feature-contract fix.
- [S03-fix evidence](../../docs/engine-preparation/evidence/S03-fix/validation.json): root all-features test 2727 pass / 26 ignored; check/fmt pass; pristine provenance сохранён, adaptations отдельно.
- Real backend runtime, actual DMA-BUF acceptance и native input smoke на момент S03: not-verified; текущий результат S20 ниже. Native GPU устройства доступны, не путать с ограниченным sandbox.
- Утверждённые scope/toolchain/clock/shell решения сохраняются. Следующий этап автоматически не начат.
- Handoff для новых этапов: [шаблон](sessions/TEMPLATE.md).

- [S04 evidence](../../docs/engine-preparation/evidence/S04/validation.json): editor native tests623 pass/2 ignored, check/fmt/diff pass. Полный owned plan до recording consumer; runtime execution не заявлено.

- [S05 evidence](../../docs/engine-preparation/evidence/S05/validation.json): native editor630 pass/2 ignored, focused playback13 pass, check/fmt/diff pass. [Capability matrix](../../docs/engine-preparation/capability-matrix.md): active queries/evaluation supported; runtime execution unavailable, simulation и output origin разделены. Audio visibility не выключает звук (правило подтверждено владельцем).

- [S06 evidence](../../docs/engine-preparation/evidence/S06/validation.json): playback21 pass, native editor638 pass/2 ignored (включая raster), check/build/fmt/diff pass. [Time/seek contract](../../docs/engine-preparation/time-and-seek.md): fractional FPS+trim+speed до recording consumer, truthful actual PTS, checked overflow и terminal refusal. Доставка не означает GPU render; S07 выполнен отдельно.

- [S07 evidence](../../docs/engine-preparation/evidence/S07/validation.json): playback31 pass, native editor648 pass/2 ignored, check/build/fmt/diff pass. [Project clock](../../docs/engine-preparation/project-clock.md): monotonic transport/buffering/deadlines, cadence-independent EOF и два source mappings. Legacy UI остаётся на PlayerState до S16; audio/worker integration не заявлена.

- S08: [audio contract](../../docs/engine-preparation/audio-output.md), [handoff](sessions/S08.md), [evidence](../../docs/engine-preparation/evidence/S08/validation.json). Общий consumption/epochs/ports/buffering проверен fake; device/mixer/PCM и UI integration не заявлены.

- S09: [external clock contract](../../docs/engine-preparation/external-clock.md), [handoff](sessions/S09.md), [evidence](../../docs/engine-preparation/evidence/S09/validation.json), [local engine divergence](../../docs/engine-preparation/evidence/S09/adaptation.json). Native workspace default2748 pass/23 ignored; all-features2779 pass/26 ignored; check/build/fmt и FFmpeg feature gates pass. Два управляемых worker цикла доставляют несколько кадров в render lease observer без seek/flush; настоящий worker будится clock notification. GPU rendering/PCM routing/UI migration не заявлены. S10 выполнен отдельным этапом ниже.

- S10: [continuous protocol](../../docs/engine-preparation/continuous-protocol.md), [handoff](sessions/S10.md), [evidence](../../docs/engine-preparation/evidence/S10/validation.json). Playback60 pass (15 новых S10); native editor677 pass/2 ignored; workspace check, package build, fmt/diff pass. Ack Play не закрывает stream; stale/duplicate/unknown PTS и EOF→late ack проверены. Real donor receipts переиспользованы; MediaService/UI/clock/engine не менялись. Recording delivery не означает GPU render. S11 выполнен отдельно ниже.

- S11: [staged install](../../docs/engine-preparation/staged-install.md), [handoff](sessions/S11.md), [evidence](../../docs/engine-preparation/evidence/S11/validation.json). Playback83 pass (23 новых S11), native editor700 pass/2 ignored; workspace check/package build/fmt/diff pass. Explicit authorization и matching Installed, failure/cancellation/replacement/receipt races проверены. Prepared candidates освобождаются; replaced/retired installed owners передаются для lifecycle S12. Real factories/GPU render/actual-work capacity не заявлены. S12 выполнен отдельно ниже.

- S12: [lifecycle contract](../../docs/engine-preparation/lifecycle.md), [handoff](sessions/S12.md), [evidence](../../docs/engine-preparation/evidence/S12/validation.json). Playback97 pass (14 новых S12), native editor714 pass/2 ignored; workspace check/package build/fmt/diff pass. Empty replacement после Play ack останавливает output/clock/session; retained owners, delayed shutdown/leases/late frames и source/project EOF проверены. Настоящий worker exact release и physical join доказаны; GPU ledger/rendering и UI integration не заявлены. S13 выполнен отдельно ниже.

- S13: [physical capacity/retry](../../docs/engine-preparation/physical-capacity.md), [handoff](sessions/S13.md), [evidence](../../docs/engine-preparation/evidence/S13/validation.json). Playback109 pass (12 новых); native editor726 pass/2ignored, workspace check/package build/fmt/diff pass. Source-work permits удерживают cancelling/installed/retiring/external owners до physical cleanup; latest source/transport/paused seek retry без input достигает recording consumer. Runtime budget минимум2; actual empty-demux worker join+permit проверен. GPU rendering/real factories/unified shell wake не заявлены. S14 выполнен отдельно ниже.

- S14: [multi-source scheduler](../../docs/engine-preparation/multi-source-scheduler.md), [handoff](sessions/S14.md), [evidence](../../docs/engine-preparation/evidence/S14/validation.json).18 новых functional tests: independent per-clip lifecycle/common clock, ordered creative contributions/audio ports, shared physical budget и unique worker sessions, boundaries/gaps/EOF/retirement/one-shot Ready+Full retry. Playback127pass; native editor744pass/2ignored; workspace check/package build/fmt/diff pass. Goldens unchanged. Real factories/mix/composite/GPU/UI integration не заявлены. S15 выполнен отдельным этапом ниже.

- S15: [streaming/deadlines](../../docs/engine-preparation/streaming-deadlines.md), [handoff](sessions/S15.md), [evidence](../../docs/engine-preparation/evidence/S15/validation.json).24 новых functional recording-consumer + 1 focused gate; playback152pass/native editor769pass2ignored; workspace check/package build/fmt/diff pass. Continuous Play stream, bounded future/last selection, late coverage skip, fractional paused seek, latest Full retry, audio freeze/reset recovery, exact audio-only seek control outcomes и original-owner release/clock-fault cleanup проверены. Actual GPU/PCM/real factories/UI integration не заявлены; goldens unchanged. S16 выполнен отдельно ниже.

- S16: [observed UI](../../docs/engine-preparation/observed-ui.md), [handoff](sessions/S16.md), [evidence](../../docs/engine-preparation/evidence/S16/validation.json). Native package772pass/2ignored, workspace check/package build/fmt/diff pass. Real UI Play/Pause/timecode/ruler, continuous textures/mesh, split/auto-follow, fractional requested/shown/trim, buffering/monitor/offline/unsupported, latest Full seek и New Empty cleanup проверены. Legacy app preview/transport и PlayerState clocks удалены; finite tasks сохранены. Goldens unchanged. Real factories/PCM/mixer/compositor/engine GPU/zero-copy не заявлены. S17 выполнен отдельно ниже.

- S17: [invalidation contract](../../docs/engine-preparation/playback-invalidation.md), [handoff](sessions/S17.md), [evidence](../../docs/engine-preparation/evidence/S17/validation.json). 11 новых functional tests; native workspace2869pass/23ignored, editor783pass/2ignored; check/build/fmt/diff и boundary diagnostics pass. Монтаж/Undo/Redo/gesture rollback/relink: Pause/new plan/new texture/mesh на clamped позиции; marker/lock/selection/save/no-op/unused import не прерывают Play. Late old-owner frame returned exactly once, New/Open Empty drained. Failed rebuild кешируется; goldens unchanged. Sandbox raster7/1 mismatch, native pass. Actual decode/GPU/PCM/zero-copy не заявлены; S18 pending.

- S18: прямой pinned egui, общий viewport root и shell-independent raster harness; legacy eframe сохранён отдельно. Native editor785 pass/0 fail/2 ignored, raster эталоны неизменны; root matrix empty/demo/mixed-media × 2 размера × 3 zoom совпала с прежней геометрией. Workspace check, package build, fmt/diff pass. [Handoff](sessions/S18.md), [evidence](../../docs/engine-preparation/evidence/S18/validation.json). S19 не начат.

- S19: [native shell](../../docs/engine-preparation/native-shell.md), [handoff](sessions/S19.md), [evidence](../../docs/engine-preparation/evidence/S19/validation.json). Новый default Linux host рисует empty/demo, same-process resize и clean close подтверждены. Editor788+3process tests, explicit native GPU1, renderer19 pass; check/build/fmt/diff pass, raster unchanged. Typed encode/actual submit receipt; shared GPU один. Runtime Drop в exiting до разрушения Wayland display. S20 pending; полный input/save-close/wake/lease completion и video decode не заявлены.

- S20: [input/close contract](../../docs/engine-preparation/input-close.md), [handoff](sessions/S20.md), [evidence](../../docs/engine-preparation/evidence/S20/validation.json). Native-only host; semantic clipboard и confirmed physical close. Editor797+4integration pass, workspace check/build/fmt pass; Wayland render/X11 input/DPI1.5 pass. Actual clipboard/picker/Cancel/Discard/Save/window actions/zoom125/150 smoke pass. IME candidate, physical mixed-DPI и genuine Wayland OS input not-verified; ограничения описаны в контракте. S21 pending.
