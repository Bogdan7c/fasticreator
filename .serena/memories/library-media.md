# Библиотека медиа и импорт (шаг 12)

План/статус: `docs/ui-readiness.md` (разделы 2, 3, 5.16, 6, 8, 21). Код: `src/library/`, `src/ui/left_library/`, `src/app/import_flow.rs`, `src/app/picker.rs`, `src/ui/timeline/drop_media.rs`. Медиаконтракт: `mem:media-services`.

## Что это

Библиотека — это **взгляд** на материал проекта, а не отдельный каталог. Карточка адресуется `library::CardKey`: либо источник документа (`CardKey::Source(MediaId)`), либо строка незавершённого импорта (`CardKey::Import(ImportId)`). Демо-каталога больше нет: `AssetCard`, `LibraryCatalog`, `model/fixtures/catalogs.rs` и трейт `EditorBackend` удалены.

## Модули `src/library/`

- `mod.rs` — граница модуля и реэкспорты.
- `tab.rs` — `LibraryTab::{Media, Audio, Text, Stickers, Effects, Transitions, Captions, Filters, Adjustment}` с `ALL` (массив), `label()`, `shows_sources()` (только Media и Audio), `accepts(kind)` (Media — любой материал проекта, Audio — только звук); `LibrarySection::{Local, Import, Spaces, Library}` с `ALL`.
- `card.rs` — `CardKey`, `CardState::{Queued, Probing, Ready, Offline, Failed{reason}}` (`is_usable()`), `CardEntry` (факты: key, name, kind, duration, state), `collect_cards(document, imports, tab, query, unresolved, out: &mut Vec<CardKey>)` (отбирает и **сортирует адреса**), `resolve_card(key, document, imports, unresolved) -> Option<CardEntry>`, `compare_names` (без учёта регистра и без копий).
- `import.rs` — `ImportId`, `ImportStatus::{Queued, Probing{request}, Failed{reason}}`, `ImportJob` (`id`, `name`, `is_queued`, `is_probing`, `failure`, `request`), `ImportQueue`: `enqueue` (повтор и уже известный файл вторую строку не создают), `jobs`, `get`, `find_by_request`, `has_work` (**только Queued/Probing — отказ не крутит перерисовку**), `take_queued(limit, out)` (ничего не помечает), `mark_probing`, `mark_failed`, `retry` (только Failed), `requeue_after_probe` (только Probing; для отказавшей команды после удачного разбора), `remove`, `clear`.
- `query.rs` — `CardFilter::{All, Video, Audio}` (`ALL`, `label`, `accepts`), `CardSort::{Added, Name, Duration}` (`ALL`, `label`), `CardView::{Grid, List}` (`toggled`), `LibraryQuery { search, filter, sort, view }` с `is_searching`, `accepts_kind`, `matches_name` (подстрока без учёта регистра, без выделения памяти), `compare(left, right)` (при равных ключах порядок задаёт адрес карточки — список не «дышит»).
- `drag.rs` — `DraggedMedia(MediaId)`: переносится адрес источника, а не копия материала.

## Состояние интерфейса

- `state::library::LibraryState { tab, section, query: LibraryQuery, selected: Option<CardKey>, card_keys: Vec<CardKey> }`.
- Выделение адресовано `CardKey` и **не переназначается** сменой фильтра, порядка или вида; смена вкладки и замена проекта его снимают.
- `card_keys` — буфер адресов для панели: `card_keys_mut()` берётся на кадр и возвращается обратно. Хранить сами `CardEntry` в состоянии нельзя (они заимствуют документ и очередь — это был бы borrow на владельцев).
- `retain_card(pred)` — снятие выделения с исчезнувшей карточки; вызывается при Undo/Redo, удалении источника, отмене импорта и замене проекта.

## Панель `src/ui/left_library/`

- `actions.rs` — `LibraryAction::{ImportFiles, DeleteSource{media}, RetryImport{import}, CancelImport{import}}`. Панель **не** меняет документ: намерения исполняет `EditorApp::apply_library_actions`.
- `cards.rs` — карточка сетки и списка, состояния, действия на карточке (`Retry`/`Cancel`/`Remove`), `dnd_set_drag_payload` на отклике карточки. Рендер возвращает `Response`, а панель по `clicked()` выбирает карточку.
- `mod.rs` — вкладки, колонка подразделов, поиск, строка действий (ввоз, фильтр, порядок, вид), сетка и список, честные пустые состояния.
- Ряд «колонка подразделов + содержимое» получает **явный размер** через `allocate_ui_with_layout`: `Ui::horizontal` отводит дочернему ряду высоту в одну строку, и список карточек обрезался бы.

## Пустые состояния (разные!)

- вкладка без содержимого (эффекты, переходы, фильтры, настройка) — `LIBRARY_TAB_EMPTY`;
- пустая библиотека — `LIBRARY_EMPTY`;
- пустой результат поиска или фильтра — `LIBRARY_NO_RESULTS`.

## Импорт

1. Файлы приходят из диалога (`FilePicker::pick_media_files` → `rfd::FileDialog::pick_files`) или из внешнего drop (`EditorApp::follow_dropped_files` читает `RawInput::dropped_files`).
2. Очередь отдаёт порцию (`PROBE_BATCH = 4`) на разбор по **пути** файла.
3. Успех → команда `AddMediaSource` (вид и длительность подтверждены разбором; путь записывается в источник) → строка закрывается, выделение переходит на новый источник.
4. Отказ разбора → строка `Failed` с причиной и повтором. Отказ команды добавления → `requeue_after_probe`.

## Перенос на таймлайн

- `src/ui/timeline/drop_media.rs`: `DropContext`, цель `Existing`/`NewTrack`/`Refused`, предпросмотр (плашка, время, дорожка), команда `InsertClip` или `InsertClipOnNewTrack` на отпускании.
- Место считается `Project::plan_spec_insert` — тем же правилом, что проверяет `insert_clip_checked`: зелёная плашка не может пообещать то, что команда отклонит.
- `clip_spec` выбирает поток `with_stream(source.kind())`: карточка показывает основной вид, его и переносит (у файла с кадрами и звуком — ролик; вытащить волну нельзя, интерфейса выбора потока нет — ограничение 50 в docs).
- Курсор во время перетаскивания берётся **из ввода** (`pointer.hover_pos`) и переводится в координаты содержимого прокрутки: у приёмника `hovered` ложно, пока тянут карточку.

## Потоки материала (шаг 12, завершение)

- `MediaSource` хранит `MediaStreams {video, audio}` от отчёта разбора (`SourceReport::streams()`); `kind()` = `streams.primary()` (видео главнее) — это подпись карточки, а не вид клипа.
- `Clip.stream: MediaKind` — выбранный поток клипа; вид материала для дорожки и место вставки считаются по нему, а не по `source.kind()`. Поток обязан быть в источнике — иначе `ClipOpError::StreamNotInSource` (проверки: `validate_clip_content`, `media_kind_of`, `media_kind_for_spec`).
- Файл проекта: `ClipFile.stream: Option<MediaKindFile>` (`#[serde(default)]`); у файла прежнего вида поток выводится из основного вида источника (старый формат знал один поток на источник), поэтому несовместимая дорожка сохраняет прежнюю причину отказа (`TrackKindMismatch`). Текстовый клип потока в файле не заявляет (поле не пишется); источник без единого потока не собирается (`ModelError::EmptyStreams`).

## Политика удаления источника

- `MediaRemovalPolicy::RefuseWhenInUse` (единственный вариант, `Default`) — типизированный шов: смена поведения = правка `MediaRemovalPlan::allows_removal` и ветки в `Project::remove_media_source`.
- `Project::plan_media_removal -> Result<MediaRemovalPlan, MediaOpError>` различает три состояния: `Err(SourceNotFound)`, `Free`, `InUse{clips}`. Сливать «источника нет» с «можно удалять» нельзя.
- Команда `RemoveMediaSource { media, policy }` несёт политику с собой.
- Почему безопасный отказ: поведение CapCut установить не удалось (вторичные источники расходятся, официальной страницы нет) — см. `docs/ui-readiness.md` §8, решение 2 шага 12 и ограничение 49.

## Тесты

- `src/library/tests.rs` — очередь и её состояния, карточки из документа, поиск, фильтр, порядок.
- `src/app/library_tests.rs` — приёмка: импорт через диалог, разные файлы, отказ и повтор, отмена разбора подтверждением исполнителя (`cancelled_analysis_closes_the_row_without_a_source`), фильтр/поиск и выделение, длинный список, перенос карточки, политика удаления, внешний drop.
- `src/app/import_flow.rs::tests` — порция разбора и повтор файла.
