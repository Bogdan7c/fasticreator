# Значки интерфейса: набор Lucide

Значки — открытый набор Lucide 1.96.0 (ISC). Прежние таблицы, снятые с чужой программы, удалены вместе с инструментом подгонки.

## Границы
- `crates/fasticreator-ui/icons/lucide/*.svg` + `LICENSE` + `README.md` (как добавить значок) — исходники набора без изменений.
- `tools/icons/generate.py` (только стандартная библиотека) → `crates/fasticreator-ui/src/glyphs/lucide.rs`: ломаные на поле 24×24, погрешность ≤ 0,02 клетки. Файл руками не правится, `rustfmt` его пропускает. `--check` сверяет без записи.
- `glyphs/mod.rs` — `for_icon(IconKind)` и `for_timeline_icon(TimelineIconKind)`: какой значок у какой кнопки, исчерпывающий `match`.
- `icons.rs`, `timeline_icons.rs` — перечисления видов (макрос `icon_kinds!` даёт `ALL`) и `draw_icon`/`draw_timeline_icon`: значок занимает всю короткую сторону переданного места.
- `glyph.rs` — `Contour`, `Glyph`, `Icon { glyph, finish: Outline | Filled }`, кэш масок по размеру и плотности, привязка к физическим пикселям. `glyph_raster.rs` — покрытие 8×8 выборок, линия 2/24 поля, но не тоньше 1,25 точки. `pixel_fit.rs` — сдвиг прямых линий меньше чем на полпикселя, чтобы внешний край лёг на границу пикселя, симметрично.
- Размеры — только `src/theme/shape.rs`: `LARGE_ICON` 20, `TOOL_ICON` 16, `SMALL_ICON` 14, `TINY_ICON` 12 и `icon_in(сторона кнопки)`. Исключение — `Maximize`: `widgets/chrome.rs::icon_side` рисует его в `TINY_ICON`, иначе квадрат крупнее соседних кнопок окна.

## Инварианты
- Форма из набора, цвет из темы. Выбранная вкладка — тот же контур, выделение дают фон и цвет.
- Замок дорожки: `Lock` у запертой, `Unlock` (`lock-open`) у открытой.
- Закрашены только Play, Pause и звезда избранного.
- Имена Lucide `*-vertical`/`*-horizontal` говорят про ось, а не про движение: смысл закреплён тестом по рисунку.
- Тест, которому нужен значок в кадре, узнаёт его по `Icon::texture_name()` (`acceptance_tests/failures.rs::visible_play`).

## Проверка
- `cargo test -p fasticreator-ui`: таблица против SVG в обе стороны по всей длине отрезков (разбирает usvg), у каждого значка таблицы есть кнопка, каждый вид непуст и не обрезан во всех размерах и масштабах.
- `cargo test capture_icon_sheet -- --include-ignored` → `target/icon-sheet/sheet-{100,125,150,200}.png`: смотреть глазами после любой правки рисования.
