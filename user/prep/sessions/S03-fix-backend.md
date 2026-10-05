# S03-fix-backend — generic backend-only сборка

Дата: 2026-10-05. Исходный HEAD: `9103d209c125636e6a53adda52fb2d5b6e2e3180`.
Результат: **done**, расширение production scope явно согласовано владельцем.
Основной S03-fix закрыт, S04 не начат.

## Изменённые границы

В `crates/cros-codecs-patch`:

- `src/video_frame/frame_pool.rs`: NativeHandle follows hardware trait cfg.
- `src/c2_wrapper/c2_decoder.rs`: hardware-only converting enum/auxiliary pool
  и arms; direct generic import работает. Unavailable conversion возвращает Err.
- `src/c2_wrapper/c2_encoder.rs`: generic V encoder field/encode path без hardware;
  backend-only get_encoder default возвращает unavailable Err. VAAPI/V4L2 методы
  и реальные operations сохраняются.
- `examples/{ccdec,ccenc}/main.rs`: hardware-specific cfg, backend-only error main.
  Required features не меняются, examples сохраняются в all-targets.
- `src/c2_wrapper.rs`: только test module declaration.
- `src/c2_wrapper/feature_tests.rs`, `feature_tests/{decoder,encoder}.rs`: 8 tests
  от job/input до output callback, errors/non-interference/queue/pool accounting.

Frame ownership, pool resize/recycle, clock/leases и C2 scheduler runtime не менялись.
Никакого неявного включения VAAPI, no-op codec или подавления errors/tests.
Fake encoder output маркируется тестовым; production codec implementation не добавлена.

## Проверки и self-review

[Полный spec](../../../docs/engine-preparation/S03-fix-backend.md),
[evidence](../../../docs/engine-preparation/evidence/S03-fix/validation.json).

Default62 pass, backend123 pass, VAAPI126 pass/38 ignored с локальным cros-libva.
Root all-features tests2727 pass/26 ignored; check/fmt/diff check pass.
Backend-only executables реально запускаются и возвращают ожидаемый exit1.
Rust1.99.0 и unchanged locks. Сохраняются feature-specific upstream warnings.

Self-review: unavailable branches не выделяют кадры и не изменяют клиентские
state/queue; hardware behavior сохраняется. Tests читают output pixels/bitstream,
а не ограничиваются фактом создания worker. Старый кадр удерживается при pool
resize и не возвращается в новое поколение. Runtime processing ошибок/нескольких
jobs отдельно не расширялся, поскольку этот код не менялся.

V4L2/both-hardware config и ignored hardware execution не проверены.
S02 provenance не переписан; production adaptation hashes записаны отдельно.
Serena engine-preparation/core/suggested_commands обновлены совместно с S03-fix.
Следующий этап S04 запускается отдельной сессией.
