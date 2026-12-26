# Fasticut

Настольный видеоредактор на Rust и egui. Репозиторий: [Bogdan7c/fasticut](https://github.com/Bogdan7c/fasticut).

Видео и звук открывает, проигрывает и собирает собственный движок на FFmpeg 9.1
(`crates/media-engine`). Кадры не покидают видеопамять: видеокарта их декодирует, накладывает
эффекты и показывает. Экспорт в MP4, MOV и MKV (H.264, HEVC, AV1) кодирует отдельный процесс,
поэтому сбой видеокарты не уносит открытый монтаж.

Нужны Linux, видеокарта с Vulkan и VAAPI, установленные библиотеки FFmpeg 9.1.

```sh
cargo run -- --fixture demo
cargo run -- --fixture empty --window 1360x780
cargo run -- --list-fixtures
```

Пакет приложения и исполняемый файл — `fasticut`; независимые painter-примитивы находятся
в `crates/fasticut-ui`, медиадвижок — в `crates/media-engine`, работа с видеокартой — в `crates/gpu`. Общие проверки:

```sh
cargo test --workspace --all-targets
cargo check --workspace --all-targets
cargo fmt --all --check
cargo build --workspace
```

Новые проекты сохраняются как `.fcut` с подписью `fasticut-project`, версия формата — 1.
Прежние `.ocut` с подписью `opencut-project` читаются с теми же проверками содержимого;
при повторном сохранении используется новая подпись. Старый файл не меняется при Save As.

Настройки интерфейса: `$XDG_CONFIG_HOME/fasticut/workspace.toml` или
`~/.config/fasticut/workspace.toml`. Если нового файла ещё нет, приложение читает прежний
`opencut/workspace.toml`; запись идёт только в новый каталог. Явный `--workspace <file>`
использует только указанный файл. Ошибки чтения и повреждённые настройки не скрываются
резервным чтением.

Как устроен движок: [docs/media-engine.md](docs/media-engine.md).
Видеокарта, граф кадра и правка шейдеров на ходу: [docs/gpu.md](docs/gpu.md). Как написать эффект: [docs/effects.md](docs/effects.md).
Монтажные функции и клавиши: [docs/editing.md](docs/editing.md).
Визуальные проверки: [docs/visual-parity/README.md](docs/visual-parity/README.md).
Документы `ui-readiness`, `playback-pipeline-readiness`, `fastiplayer-ui-integration` и каталог
`engine-preparation` описывают прежние этапы, до перехода на FFmpeg.

Исторические снимки в документации показывают состояние на дату съёмки и могут содержать
прежнее название. Текущие raster goldens используют Fasticut.

## Лицензия

Код — MIT ([LICENSE](LICENSE)): редактор бесплатный целиком, платных функций в нём нет. Всё, что вы в нём
сделали, ваше: ролики можно продавать, показывать с рекламой и делать на заказ.

Поэтому модели нейросетей, включённые сразу, обязаны разрешать коммерческое использование. Модель с запретом
может быть только на выбор, с предупреждением рядом с ней. Лицензия каждой записана в
`crates/model-store/src/catalogue.toml`.

Значки — набор [Lucide](https://lucide.dev), лицензия ISC, часть значков из Feather под MIT: [текст](crates/fasticut-ui/icons/lucide/LICENSE).
