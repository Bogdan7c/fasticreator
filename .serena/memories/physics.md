# Физика тел (шаги 5 и 6 этапа 4)

- **Состояние живёт только в видеопамяти** (строгое правило владельца, `docs/physics-on-card.md` — устройство и карта файлов). Процессор знает отпечатки шагов, удары и короткие ответы окну; тест `engine::solids::tape_tests` считает скачанные байты: от числа тел они не растут.
- `crates/physics` — только видеокарта: `form.rs` (контур → поле расстояний), `world.rs` (`Moment`, `Living`), `tie.rs` (связи, куски: верёвка/ткань/мягкое), `reel.rs` (лента `Reel`, `Snapshot`, `pick`), `solver.rs` (`run`/`keep`/`rewind`, `News` с ударами), `shaders/solids.wgsl` + `ties.wgsl`. 120 шагов в секунду. До 256 тел — один запуск группой в 256 потоков, больше — проходами. Отправка ~20 мс, предел amdgpu 2 с.
- Группы с `storageBarrier()` требуют `@coherent`: его сам ставит `crates/gpu/src/coherence.rs`. Без него Radeon читал старое при >128 телах, а lavapipe ошибки не видит — физику всегда гонять и на Radeon.
- Верёвка решается целиком (`chain`), рвётся в одном месте по нагрузке за весь шаг; связь изгиба отпускает вместе с порванным звеном (`Tie.over`).
- Документ: `src/model/physics/*` (роли Solid/Soft/Cloth/Obstacle/Link/Joint/Force, ручки `knobs.toml`, порядок как в `PhysicsKnob`), `src/model/project/physics.rs`, `grips.rs` (за что держатся концы), `bare.rs`. Правки — `src/editor/physics_edit.rs`.
- Мир: `src/engine/plan/world.rs` → `src/engine/solids/`: `works.rs` (поток, 8 миров, бюджет ленты `ROOM`, возврат выброшенных кусков), `track.rs` (`Course`/`Progress`), `cast.rs`/`fasten.rs`/`limp.rs`/`lattice.rs` (тела, крепления, верёвки, сетки), `rig.rs` (скелеты), `stage.rs` (`posture_at`, `carrier_posture_at`, `line_posture_at`), `answers.rs` (вопросы окна).
- Рисование: `timeline/fall.rs` (`FallLook::{Bent,Rigid,Line}`), `timeline/posture.rs`, `render/posture.rs`, `render/rope.rs`, `render/lead.rs` (копии и частицы за телом/верёвкой пишутся прямо в их числа).
- `Bodies` с терпением `Waits` (плеер, экспорт) на вопросы о местах отвечает `None`: место берут только позой через `stage_of`. Окно (`unhurried`) спрашивает и получает ответ к следующему кадру.
- Инварианты:
  - Клипы-силы и связи в снимок монтажа не попадают, `MontagePlan::forces` сравнивает `has_same_playback_as`. Новое, что влияет на мир, но не рисуется, обязано попасть в это сравнение.
  - Препятствие на съёмке не рисуется, но вырезать его надо: `Timeline::felt_tracks` читает только `cutouts_to_make`.
  - Голый клип для съёмки формы своего мира не имеет.
  - История частиц поз не хранит (держала бы всю ленту): только отпечаток, позу спрашивают заново (`History::led`).
  - Очередь миров (`next_of`): сначала тот, из-за которого стоит кадр, потом самый новый.
- Удары: искры — клип частиц с `ParticleOrigin::Hits`, звук — `src/engine/timeline/knocks.rs`.
- Кадр: `src/ui/preview/physics_canvas.rs`, `grip_canvas.rs`, `course.rs`, `met_canvas.rs`.
- Проверка: `cargo test -p physics`, `-p gpu`, `engine::solids`, `falling`, `particles`, `media-engine fall_tests leads copies dust`; всегда ещё и на Radeon.
- Не сделано: `docs/backlog.md`.
