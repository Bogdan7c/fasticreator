# S03-fix: устаревший backend test harness cros-codecs

Дата: 2026-10-05. Статус pending. Production workspace default/all-features
check/test/build проходят; этот отдельный focused patch gate не проходит.

## Доказанная причина

`cargo test --manifest-path crates/cros-codecs-patch/Cargo.toml --all-targets
--features vaapi` с явным локальным cros-libva даёт 35 ошибок компиляции lib tests.
[Полный лог](evidence/S03/cros-vaapi-test.log).
Это crate-owned удалённые API, не ошибка include/path и не отсутствие libva.

- `src/backend.rs`: dummy включается только при `cfg(test/fuzzing)`.
- `src/backend/dummy/decoder.rs`: старые PoolLayer/TryFormat/DynHandle/MappableHandle;
  Descriptor/dyn_picture/resource/FramePool/frame_pool уже отсутствуют в traits.
- Актуальные `DecodedHandle` и `StatelessDecoderBackend` требуют Frame/video_frame
  и reset_backend соответственно.
- `src/decoder/stateless.rs::test_decode_stream` тоже использует старый dyn_picture;
  после первых исправлений возможны следующие ошибки, текущий список не исчерпывающий.
- `src/decoder/stateless/{av1,h264,h265,vp8,vp9}.rs` и соответствующие `vaapi.rs`:
  тесты импортируют удалённые simple_playback_loop(_owned_frames).
- AV1 dummy использует старые new_sequence/begin_picture; VP8/VP9 dummy new_picture
  не принимает актуальный allocation callback.

## Ограниченная правка и критерий

Обновить test-only dummy decoder, codec adapters и общий функциональный stream harness.
Использовать актуальные frame mapping/allocation/reset API. Сохранить decode до
выходных кадров, их количество/порядок и CRC. Production API ради тестов не менять.
Аппаратные decode tests сохраняют explicit ignore; реальную аппаратную приёмку не
объявлять пройденной без выполнения.

Standalone default, `--features backend` и `--features vaapi` suites должны проходить,
затем root workspace all-features check/test/fmt. S04 ждёт этот этап.

## Локальный libva для focused gate

Исключённый patch manifest не получает root `[replace]`. Поэтому использовать
временную копию cros-codecs manifest/lock, локальные sibling patches и Cargo config:

```bash
cargo +1.99.0 generate-lockfile --manifest-path "$CODECS_COPY/Cargo.toml" \
  --config "patch.crates-io.cros-libva.path=\"$LIBVA_COPY\""
cargo +1.99.0 test --manifest-path "$CODECS_COPY/Cargo.toml" --all-targets \
  --features vaapi --locked \
  --config "patch.crates-io.cros-libva.path=\"$LIBVA_COPY\""
```

CODECS_COPY/LIBVA_COPY — абсолютные пути к временным копиям двух patches.
Не обновлять provenance или исходный standalone lock только ради этого override.
В S03 исходники не исправлялись; дефект вынесен по прямому требованию плана.
