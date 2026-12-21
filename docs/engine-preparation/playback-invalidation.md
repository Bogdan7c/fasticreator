# S17: монтажная invalidation

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

## Владельцы и переход

`EditorController` остаётся владельцем документа, истории и жестов. Revision —
сигнал проверить переход, а не команда Pause. `PlaybackPlan::has_same_playback_as`
сравнивает output-смысл двух read-only owned снимков; `app/playback_bridge/invalidation.rs`
хранит последнюю проверенную revision, semantic plan и один latest pending rebuild.
Снимок не строится на каждом UI frame и не повторяется при ожидании physical drain.

Сравнение учитывает geometry/FPS/quality/audio settings, duration, порядок и IDs
дорожек/клипов, eligibility дорожки, content/stream, intervals/trim/speed, обе оси
scale/crop/base style, keyframes, text presentation, ordered effects/transitions,
content identity и resolved metadata используемых источников. Маркеры, lock,
selection, save-state, монтажные link-группы, подписи и неиспользуемая библиотека
не меняют output. Visible управляет video/text, mute — audio; используется существующий
`PlaybackTrack::contributes_to_output`, без нового правила участия дорожек.
Полный `PlaybackPlan` сохраняет диагностические metadata; semantic comparison их
не удаляет. При добавлении нового output-поля нужно расширить semantic comparison.

При реальном изменении bridge учитывает consumption общего fake audio output,
ставит старый runtime/clock на Pause и output на Stopped, очищает runtime surface
и передаёт graph в retiring. Старый deferred transport сбрасывается. Через существующие
S12–S15 boundaries возвращаются retained/queued/late frames исходному owner и
освобождаются физические permits. Новый graph не создаётся до полного drain старого.

Latest pending plan ставится с новой PlanGeneration на прежнюю позицию, clamped
новой duration. Новый ProjectClock наблюдается UI сразу, кадр приходит через обычный
streaming seek/initial route; unsupported/build/runtime ошибки видны пользователю.
Failed build не повторяется при каждом redraw. Empty очищает app texture; обычный
gap может сохранять предыдущую текстуру. Устаревший output не устанавливается обратно.

`apply_actions` сверяет смысл после каждого действия, включая Apply внутри gesture,
Undo/Redo и CancelGesture rollback. `follow_change` охватывает прямые import/delete
source/relink routes. Проверка перед playback/transport остаётся страховкой для
контроллерных переходов. Commit уже применённого жеста не создаёт новый plan;
контроллер по-прежнему записывает один жест одной записью истории.

## Доказательства и ограничения

`src/app/playback_invalidation_tests.rs` проходит document actions → app bridge →
ProjectClock/StreamingPlayback → synthetic texture upload → tessellated preview mesh.
Проверяются split/trim/speed/crop/keyframe, video visibility/audio mute, marker/lock/
selection/save/no-op, unused import/used relink, Undo/Redo, Apply/Cancel/Commit gesture,
shrink/Empty, unsupported/runtime/build errors и read-only comparison.

Test-only simulation instrumentation ставит genuine frame старого owner в очередь
во время release, после clear/retire. Frame имеет исходную identity/sequence и обычный
lease accounting. Он не загружается в app texture, возвращается ровно один раз;
после Empty все выданные frames возвращены и retiring graph пуст. Повторный cleanup
не увеличивает число returns.

Это synthetic UI acceptance. Реальные decoding/PCM/mixing/compositing, GPU submit,
completion leases и DMA-BUF здесь не доказываются; они остаются отдельными этапами.
Goldens, renderer и imported engine crates не изменены. Unified wake остаётся S27.

Результаты команд: [S17 evidence](evidence/S17/validation.json).
