# Значки как таблицы штрихов (2026-10-01)

Значки интерфейса, у которых есть эталон CapCut 9.5.0.4050, больше не рисуются ручным кодом egui: их форма —
таблицы штрихов в `crates/fasticut-ui/src/glyphs/*.rs`, один код рисования на все.

## Границы
- `crates/fasticut-ui/src/glyph.rs` — `Part`/`Glyph`/`Pt`, привязка рамки к физическому пикселю (`origin_for`), `paint` (маска из кэша текстур egui, ключ — `Glyph.name` + `pixels_per_point`), `is_within_frame`, `mask_size_points`.
- `glyph_raster.rs` — растеризатор в маску покрытия (выборка 5×5/пиксель, `FRAME_PAD_POINTS`=2, поддержаны Line/Path/Outline/Arc/Ring/Disc/Frame/Block/Fill(вогнутый, правило чётности)/Faded/Thick/Cut). Тот же алгоритм у подгонщика `tools/icon-fit/fit.py` — иначе подогнанное не совпадёт с экраном.
- Таблицы: `timeline_toolbar`, `track_header`, `library_tabs` (у вкладок `IconState::{Rest,Active}`), `library_bar`, `window_chrome`, `controls`. Модули с `for_kind`/`ALL`; `glyphs::for_icon(kind, state)` и `for_timeline_icon(kind)` — единые входы.
- `icons.rs`/`timeline_icons.rs`: `draw_icon` = `draw_icon_state(.., IconState::Rest, ..)`; для видов с таблицей сначала ищется glyph, старые ветки удалены, остался `unreachable!` для таблицных видов — их покрывает тест `glyphs::tests::every_*_resolves_to_a_glyph` (при добавлении вида в таблицу обновлять списки `ICON_TABLE_KINDS`/`TABLE_KINDS` и catch-all-ветку).
- Приложение: `widgets/icons.rs` реэкспортирует `IconState`/`draw_icon_state`; выбранная вкладка библиотеки передаёт `IconState::Active` (`ui/left_library/mod.rs::tab_button`). Дорожка текста — отдельный `TimelineIconKind::TextTrack`.

## Инварианты
- Координаты таблиц — в точках внутри рамки; рамка = bbox значка в эталоне; размер фиксирован эталоном, не масштабируется размером кнопки.
- Таблицы генерируются (`tools/icon-fit/gen_*.py`, координаты .2f), не правятся руками: править `g*.py` и перегенерировать. Точность 0.1 не годится — у «жёстких» значков эталона штрихи лежат на пиксельной сетке.
- Цвет значка — из темы; таблица даёт только форму и приглушение (`Faded`).
- Тесты, которые ищут значок в кадре, не должны зависеть от способа рисования: Play ищется как Mesh размера `PLAY.mask_size_points(ppp)` (`acceptance_tests/failures.rs::visible_play`).

## Проверка
- `cargo test capture_icon_sheet -- --include-ignored` пишет лист в `/tmp/fasticut-icon-sheet`; `python3 tools/icon-fit/final_cmp.py` считает RMSE против эталона; итог — `docs/icon-parity.md` (49 значков, среднее 0.043).
- Не покрыто эталоном: Grid/List, Plus-кнопка, Share/Export, Align, ромбик ключевого кадра (рисуется текстом `◇/◆`, тесты ищут по символу), активные Audio/Stickers (не снято), инструменты выбранного клипа.
