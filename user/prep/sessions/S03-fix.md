# S03-fix — обновление перенесённого test harness cros-codecs

Дата: 2026-10-05. Исходный HEAD: `045169e7b0c455bd0e441ae3e8e71c215e211da9`.
Результат: **done**, включая отдельно согласованный
[S03-fix-backend](S03-fix-backend.md). S04 не начат.

## Что работает и границы

Текущие Frame/video_frame/reset_backend/allocation contracts поддерживаются
перенесёнными dummy и codec adapters. Общий decode stream проходит до output
consumer, сохраняет обязательное число кадров и ordered CRC. Production API
не возвращает удалённые helpers. Clock/lease ownership, fixtures/CRC и hardware
ignore attributes не менялись.

После test-only адаптации backend-only compile gate выявил 11 production ошибок.
Владелец согласовал отдельный этап feature-contract исправления, он выполнен.
Generic C2 workers работают с fake; отсутствующий encoder или требующая hardware
conversion дают явный отказ. Examples без hardware завершаются exit1.

S02 pristine provenance сохранён; это последующая адаптация.
[Hashes и разделение этапов](../../../docs/engine-preparation/evidence/S03-fix/adaptation.json).

## Точные файлы/symbols

В `crates/cros-codecs-patch/src`:

- `backend/dummy/decoder.rs`: Handle::allocate/second_field, Backend::set_resolution,
  current DecodedHandle/StatelessDecoderBackend impls.
- `backend/dummy/decoder/frame.rs`: TestFrame — safe NV12 CPU mappings и native VA
  surface для ignored decoder tests; V4L2 runtime не заявляется.
- `backend/dummy/decoder/tests.rs`: allocation/reset/field ownership regression.
- `decoder/stateless/{av1,h264,h265,vp8,vp9}/dummy.rs`: allocation/stream signatures.
- `decoder/stateless.rs`: cfg(test) module declaration; harness выделен в
  `decoder/stateless/tests.rs`: decode_packets/drain_events/read_visible_nv12.
- `decoder/stateless/tests/harness.rs`: output consumer/CRC/error regressions.
- `decoder/stateless/{av1,h264,h265,vp8,vp9}.rs` и их `vaapi.rs`: test call sites;
  H265 PictureData создаётся через Default без private reference access.
- `encoder/stateless/{av1,h264,vp9}/vaapi.rs`: 5 test constructors; настоящий
  pooled-surface NV12/P010 generator сохранён.
- `image_processing.rs`: только test_nv12_to_i420, актуальные strides/geometry.
- Production feature-contract files и отдельные tests — в backend handoff.

## Инварианты и self-review

Allocation принадлежит harness, кадр удерживает handle. Второе поле H264
разделяет frame без второй allocation; reset не освобождает чужие handles.
CRC читает native decoded pixels при наличии readback, иначе VideoFrame mapping;
padding не входит в CRC. Decode/sync/mapping/flush ошибки доходят до результата.
DRC может требовать одного повторного decode без output event; повторное отсутствие
прогресса и необслуживаемая allocation нехватка завершаются ошибкой.

Encoder migration сохраняет настоящий surface generator и pool lifecycle.
Исправлены оба неверных VP9 nonblocking resolution-change tests.
Test-only и согласованные production изменения разделены в adaptation manifest;
косметические production изменения вне feature-contract scope не добавлены.
Hardware ignores и исходные locks/manifests сохранены.

## Проверки

[Машинная сводка и logs](../../../docs/engine-preparation/evidence/S03-fix/validation.json).

| Gate | Результат |
| --- | --- |
| Standalone default --all-targets --locked | 62 pass / 0 fail / 0 ignored |
| Standalone backend --all-targets --locked | 123 pass / 0 fail / 0 ignored |
| Temporary-copy VAAPI --all-targets --locked --offline, local cros-libva config | 126 pass / 0 fail / 38 ignored |
| Root all-features workspace tests | 2727 pass / 0 fail / 26 ignored |
| Root all-features check, fmt --all --check, git diff --check | pass |
| backend-only ccdec/ccenc executable | ожидаемый exit1, unavailable hardware message |

10 новых harness tests и 8 backend feature-contract tests проверяют функциональный
output/error/ownership путь. Rust1.99.0, prepared Cargo registry cache; root tests
в native graphics environment. Системных установок не было. Hardware ignored
execution, V4L2/both-hardware config и настоящий playback/encode not-verified.

## Передача следующей сессии

S03-fix полностью закрыт, blockers нет. S04 отдельно читает STATUS, исходный план
и mem:engine-preparation; runtime plan/clock/shell интеграция ещё не начата.
VAAPI focused gate всегда использует temporary local cros-libva config, поскольку
excluded manifest не наследует root replacements. Точные команды в spec.

Serena: обновлены mem:engine-preparation, mem:core и mem:suggested_commands по
harness location/workflow, feature contract, результатам и закрытию blocker.
