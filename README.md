# Fasticut

Настольный видеоредактор на Rust и egui. Репозиторий: [Bogdan7c/fasticut](https://github.com/Bogdan7c/fasticut).

Работают модель документа, команды и история правок, монтажные операции, сохранение проектов
и интерфейс. Медиасервисы пока синтетические: настоящий декодер, GPU-композитинг и кодирование
видео ещё не подключены. Экспорт в интерфейсе явно обозначен как симуляция.

```sh
cargo run -- --fixture demo
cargo run -- --fixture empty --window 1360x780
cargo run -- --list-fixtures
```

Пакет приложения и исполняемый файл — `fasticut`; независимые painter-примитивы находятся
в `crates/fasticut-ui`. Общие проверки:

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

План и ограничения: [docs/ui-readiness.md](docs/ui-readiness.md).
Визуальные проверки: [docs/visual-parity/README.md](docs/visual-parity/README.md).
Будущий медиадвижок Fastiplayer — отдельный проект:
[контракт интеграции](docs/fastiplayer-ui-integration.md).

Исторические снимки в документации показывают состояние на дату съёмки и могут содержать
прежнее название. Текущие raster goldens используют Fasticut.
