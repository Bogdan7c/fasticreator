# S03-fix-backend: generic backend-only feature contract

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

Дата: 2026-10-05. Статус **done**. Отдельная production правка согласована
владельцем после обнаружения 11 ошибок вне test-only S03-fix.
[Handoff](../../user/prep/sessions/S03-fix-backend.md).

## Границы и реализация

- `video_frame/frame_pool.rs`: NativeHandle существует только с vaapi/v4l2,
  ровно как у VideoFrame. Generic pool работает с CPU frames без native handle.
  Возврат кадров и weak-reference lifecycle при resize не изменены.
- `c2_wrapper/c2_decoder.rs`: auxiliary pool, ConvertingDecoder и связанные match
  arms существуют только с hardware feature. Direct importing decoder доступен
  generic backend. Недоступная conversion возвращает `Err(String)` с причиной
  до allocation, создания decoder и изменения клиентской очереди/state.
- `c2_wrapper/c2_encoder.rs`: generic `VideoEncoder<V>` field/encode path доступен
  также без hardware features; V4L2 сохраняет свой wrapper. Backend-only
  `C2EncoderBackend::get_encoder` по умолчанию возвращает unavailable error;
  конкретная реализация может переопределить его. VAAPI required method не менялся.
  Ошибки B::new/get_encoder распространяются существующим Result contract,
  без fake success, no-op encoder или неявного включения hardware backend.
- `examples/ccdec/main.rs`, `ccenc/main.rs`: hardware imports/helpers/main ограждены
  cfg. Backend-only main возвращает Err и exit1 до файлового/device I/O. Cargo
  required-features=[backend] сохранён для обоих аппаратных вариантов; examples
  не отключены. CPU perf_test не менялся.

Clock/frame/lease ownership, C2 runtime scheduler/error handling, hardware
conversion/encoding behavior и config paths не менялись. Успешное generic
исполнение проверено на явно fake backend; это не software codec implementation.

## Функциональная приёмка

`c2_wrapper/feature_tests.rs` и `feature_tests/{decoder,encoder}.rs`: 8 tests.

- Decoder проходит job → allocation → decoded pixels → output callback.
- Encoder проходит input pixels → fake coded bytes/timestamp → output callback;
  zero temporary allocations и min_num_frames=0 hint сохраняются.
- Ошибки initialization/get_decoder/get_encoder не меняют клиентские state,
  queue/output/errors/hints/allocation count.
- Backend-only missing encoder и unavailable conversion возвращают явный отказ.
  Preexisting queued job сохраняется при отказе encoder construction.
- Generic pool: absent allocation до resize, exhaustion, старый кадр читается
  после resize, возвращается только в свою pool generation; новый pool не загрязняется.

Backend-only suite 123 pass/0 fail/0 ignored; VAAPI suite с local cros-libva
126 pass/0 fail/38 ignored; default62 pass. Root all-features tests2727 pass/26
ignored, check/fmt pass. Оба backend-only examples реально запущены: ожидаемо
exit1, сообщение requires VAAPI/V4L2. [Evidence](evidence/S03-fix/validation.json).

Self-review не обнаружил регрессий в изменённых границах. Runtime processing
ошибок и нескольких queued jobs отдельно не расширялся: этот код не менялся.
V4L2/both-hardware configuration и hardware ignored execution не проверялись.
Pristine provenance сохранён; production adapters описаны отдельно от test-only
изменений в [adaptation manifest](evidence/S03-fix/adaptation.json).
