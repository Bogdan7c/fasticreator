# Физика тел (шаг 5 этапа 4)

- `crates/physics` — только видеокарта: `form.rs` (контур → поле расстояний, `Form::of_silhouette`), `world.rs` (`Moment`, `Living` — меняющийся силуэт), `solver.rs`, `shaders/solids.wgsl` (XPBD мелкими шагами). Шаг 120 в секунду, от частоты кадров не зависит. Длинный расчёт режется на отправки (~20 мс): предел amdgpu — 2 с.
- Документ: `src/model/physics/*` (ручки в `knobs.toml`, порядок как в `PhysicsKnob`), `src/model/project/physics.rs` (роли, силы, удары, ключи и обратно), `bare.rs` (клип отдельно от всего, по нему снимают форму). Правки — `src/editor/physics_edit.rs`.
- Мир монтажа: `src/engine/plan/world.rs` собирает `World`, `src/engine/solids/works.rs` считает в своём потоке и помнит 8 последних миров; правка берёт готовое начало до первого расхождения. Рамки и ручки берут последнее готовое через `BodyBoard`, плеер ждёт.
- Инварианты:
  - Клипы-силы в снимок монтажа не попадают (рисовать нечего), поэтому `MontagePlan::forces` сравнивает `has_same_playback_as`. Новое, что влияет на мир, но не рисуется, обязано попасть в это сравнение, иначе плеер покажет старое.
  - Препятствие на съёмке не рисуется, но вырезать его надо: `Timeline::felt_tracks` читает только `cutouts_to_make`.
  - Голый клип для съёмки формы своего мира не имеет.
- Удары: искры — отдельный клип частиц с `ParticleOrigin::Hits`, звук — `src/engine/timeline/knocks.rs`.
- Кадр: `src/ui/preview/physics_canvas.rs` (силы, выбор соседей щелчком), `met_canvas.rs` (обводка: `Meeting::Touches`/`PassesThrough`, края вырезанных — `rings_of`).
- Проверка: `cargo test -p physics`, `engine::solids`, `falling`, `particle_meeting`; всегда ещё и на Radeon, арифметика lavapipe точнее.
- Не сделано: `docs/backlog.md` (копии как тела, соседние графики в одном мире, титр по буквам в ключи).
