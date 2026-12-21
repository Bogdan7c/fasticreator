# S03-fix: адаптация test harness cros-codecs

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

Дата: 2026-10-05. Статус **done**, включая согласованный с владельцем отдельный
[S03-fix-backend](S03-fix-backend.md). S04 не начат.
[Handoff](../../user/prep/sessions/S03-fix.md).

## Причина и результат

Pinned тесты использовали удалённые PoolLayer/TryFormat/DynHandle,
frame_pool/playback helpers и старые codec allocation/sequence signatures.
Адаптация не возвращает эти API в production:

- Dummy backend удерживает `Arc<TestFrame>` и timestamp в picture/handle;
  allocation callback возвращает кадр либо OutOfOutputBuffers. Второе поле H.264
  разделяет первый кадр; reset не освобождает handles и не стирает StreamInfo.
- Codec adapters обновляют coded/display geometry; AV1 использует codec StreamInfo,
  H264/H265/VP8/VP9 — текущие allocation signatures.
- `decoder/stateless/tests.rs::decode_packets` учитывает partial input,
  FormatChanged, output events, backpressure и EOF flush. DRC допускает один
  промежуточный CheckEvents без события: следующий decode сбрасывает backend и
  начинает format change. Повторное отсутствие прогресса — ошибка, не вечный цикл.
- CRC consumer читает native `nv12_image()` либо `video_frame().map()`, копирует
  видимые NV12 rows без coded padding. Ошибки sync/readback/mapping не скрываются.
  Число кадров обязательно даже при выключенном CRC; последовательный CRC
  обнаруживает перестановку кадров.
- Test-only VAAPI encoder adapters используют существующие `VaapiBackend::new`
  и `new_av1/new_h264/new_vp9`, сохраняя pooled surfaces и настоящий генератор
  NV12/P010. Тест конверсии NV12→I420 передаёт текущие strides/geometry.
- Исправлены два VP9 resolution-change «nonblock» теста, создававшие Blocking decoder.
  Hardware ignore attributes и fixtures/CRC остались без изменений.

Clock/frame/lease ownership не менялся. Production feature contract исправлен
отдельно в S03-fix-backend после явного согласования; manifests/locks не менялись.
Это **адаптация после pristine import**, не новая pristine копия.
[S02 provenance](evidence/S02-pristine-provenance.json) не перезаписан;
[адаптации с hashes и разделением этапов](evidence/S03-fix/adaptation.json) отдельно.

## Проверки

[Команды, counts, hashes и local libva selection](evidence/S03-fix/validation.json).
Все команды используют Rust 1.99.0 и --locked.

| Gate | Результат |
| --- | --- |
| Standalone default --all-targets | 62 passed / 0 failed / 0 ignored |
| Standalone backend --all-targets | 123 passed / 0 failed / 0 ignored (122 lib + 1 example) |
| Standalone vaapi --all-targets с local cros-libva | 126 passed / 0 failed / 38 ignored (125 lib + 1 example) |
| Root test --workspace --all-targets --all-features | 2727 passed / 0 failed / 26 ignored |
| Root check --workspace --all-targets --all-features | exit 0 |
| Root fmt --all --check; git diff --check | exit 0 |
| backend-only ccdec/ccenc executable | каждый ожидаемо exit 1 с причиной unavailable backend |

10 новых функциональных harness regressions: output order/partial input/flush,
visible CRC без padding, native decoded readback, decode/sync/flush/allocation
failure, swapped/missing/extra output rejection, allocation/reset/field ownership,
успешный и ошибочный CheckEvents без событий. Ещё 8 tests в S03-fix-backend.
Реальные hardware ignored tests не выполнялись; green compile не доказывает GPU
playback/encode. V4L2 и одновременные vaapi+v4l2 не входят в эту feature matrix.
Предупреждения upstream feature-specific dead code/unused imports/lifetime syntax
и AtomicU64::fetch_update в редакторе не скрывались и не исправлялись косметически.

## Воспроизводимый VAAPI gate

Excluded manifest не наследует root replacements. Создать временные sibling
копии обоих patches, без target; затем:

```bash
cargo +1.99.0 generate-lockfile --offline --manifest-path "$CODECS_COPY/Cargo.toml" \
  --config "patch.crates-io.cros-libva.path=\"$LIBVA_COPY\""
cargo +1.99.0 test --offline --manifest-path "$CODECS_COPY/Cargo.toml" \
  --all-targets --features vaapi --locked \
  --config "patch.crates-io.cros-libva.path=\"$LIBVA_COPY\""
```

В этой проверке CODECS_COPY=/tmp/fasticut-s03-fix/crates/cros-codecs-patch,
LIBVA_COPY=/tmp/fasticut-s03-fix/crates/cros-libva-patch. Metadata подтверждает
`cros-libva 0.0.12`, source=null и manifest внутри временной local копии.
Offline использует подготовленный registry cache. Исходный standalone lock
не изменяется ради override.

## Исторический отказ и его закрытие

После test-only адаптации backend-only gate обнаружил 11 production ошибок:
NativeHandle в pooled impl не соответствовал cfg trait; AuxiliaryVideoFrame и
conversion branch отсутствовали без hardware features; C2 encoder обращался к
отсутствующим field/get_encoder/encode_result. [Первоначальный лог](evidence/S03-fix/backend-before.log).

Владелец согласовал отдельный production этап; он описан и выполнен как
[S03-fix-backend](S03-fix-backend.md). Ошибки устранены на уровне feature contract,
без отключения tests/examples и без подмены backend-only проверки VAAPI.
S03-fix полностью закрыт; следующий S04 запускается отдельной сессией.
