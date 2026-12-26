# Значки Lucide

Набор [Lucide](https://lucide.dev) 1.96.0, лицензия ISC (часть значков — MIT, от Feather): полный текст в
[`LICENSE`](LICENSE). Файлы SVG лежат без изменений, только те, что нужны программе.

Значок в них — линии на поле 24×24 с обводкой 2 и круглыми концами. Программа эти файлы не читает: она рисует по таблице
`crates/fasticreator-ui/src/glyphs/lucide.rs`, которую строит `tools/icons/generate.py`.

## Добавить значок

1. Положить сюда `имя.svg` той же версии набора.
2. Запустить `python3 tools/icons/generate.py`: в таблице появится константа `ИМЯ`.
3. Назвать её виду кнопки в `crates/fasticreator-ui/src/glyphs/mod.rs`.
4. Проверить: `cargo test -p fasticreator-ui`, затем посмотреть лист значков:
   `cargo test capture_icon_sheet -- --include-ignored` пишет его в `target/icon-sheet`.
