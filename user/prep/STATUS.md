# Статус подготовки движка

Обновлено 2026-10-05. Выполнены S01–S03 в границах переноса/самостоятельной сборки; runtime ещё не подключён.
Дополнительный VAAPI patch test gate требует S03-fix; S04 ждёт его завершения.

| Этап | Статус | Зависимости | Handoff |
| --- | --- | --- | --- |
| S01 | done | — | [S01](sessions/S01.md) |
| S02 | done | S01 | [S02](sessions/S02.md) |
| S03 | done (workspace/build); fix pending | S02 | [S03](sessions/S03.md) |
| S03-fix | pending | S03 | [Причина и критерии](../../docs/engine-preparation/S03-fix.md) |
| S04 | pending | S03 + S03-fix | — |
| S05 | pending | S04 | — |
| S06 | pending | S05 | — |
| S07 | pending | S06 | — |
| S08 | pending | S07 | — |
| S09 | pending | S08 | — |
| S10 | pending | S09 | — |
| S11 | pending | S10 | — |
| S12 | pending | S11 | — |
| S13 | pending | S12 | — |
| S14 | pending | S13 | — |
| S15 | pending | S14 | — |
| S16 | pending | S15 | — |
| S17 | pending | S16 | — |
| S18 | pending | S17 | — |
| S19 | pending | S18 | — |
| S20 | pending | S19 | — |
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
- Standalone seven patch suites: 178 pass; дополнительный cros-codecs VAAPI test harness не компилируется (35 errors), вынесен в S03-fix.
- Real backend runtime, actual DMA-BUF acceptance и native input smoke: not-verified; будущие соответствующие этапы. Native GPU устройства доступны, не путать с ограниченным sandbox.
- Утверждённые scope/toolchain/clock/shell решения сохраняются. Следующий этап автоматически не начат.
- Handoff для новых этапов: [шаблон](sessions/TEMPLATE.md).
