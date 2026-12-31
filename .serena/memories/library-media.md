# Библиотека медиа и импорт (шаг 12)

План/статус: `docs/ui-readiness.md` (разделы 2, 3, 5.16, 6, 8, 21). Код: `src/library/`, `src/ui/left_library/`, `src/app/import_flow.rs`, `src/app/picker.rs`, `src/ui/timeline/drop_media.rs`. Медиаконтракт: `mem:media-services`.

## Что это

Библиотека — это **взгляд** на материал проекта, а не отдельный каталог. Карточка адресуется `library::CardKey`: либо источник документа (`CardKey::Source(MediaId)`), либо строка незавершённого импорта (`CardKey::Import(ImportId)`). Демо-каталога больше нет: `AssetCard`, `LibraryCatalog`, `model/fixtures/catalogs.rs` и трейт `EditorBackend` удалены.

## Цвет источника (12.2026)
Картинки (миниатюры, ленты кадров) помнятся по `PictureKey {content, color}`: другой профиль — другая картинка. Волны — по-прежнему по `MediaContentKey`. Выбор профиля — `ui/source_color.rs`, общий для инспектора и меню карточки.

## Модули `src/library/`

- `mod.rs` — граница модуля и реэкспорты.
- `tab.rs` — `LibraryTab::{Media, Audio, Text, Subtitles, Graphics, Effects, Transitions, Filters}` с `ALL` (массив), `label()`, `shows_sources()` (только Media и Audio), `accepts(kind)` (Media — любой материал проекта, Audio — только звук); `LibrarySection::{Local, Import, Spaces, Library}` с `ALL`. `creative.rs` — отдельные typed provider-каталоги для всех восьми вкладок, capabilities и `ProviderStatus::{Loading, Empty, Ready, Error, Unavailable}`.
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

- состояние creative provider (`Loading`, `Empty`, `Ready`, `Error`, `Unavailable`) — отдельный contract каждого каталога и не маскируется под список карточек;
- пустая библиотека — `LIBRARY_EMPTY`;
- пустой результат поиска или фильтра — `LIBRARY_NO_RESULTS`.

## Импорт

1. Файлы приходят из диалога (`app/file_requests.rs::ask_for_file(FilePurpose::ImportMedia)` → свой поток `app/file_dialogs.rs`, ответ забирает `follow_picked_files`) или из внешнего drop (`EditorApp::follow_dropped_files` читает `RawInput::dropped_files`; на Wayland их туда кладёт `shell/wayland_drop.rs`, winit про них молчит).
2. Очередь отдаёт порцию (`PROBE_BATCH = 4`) на разбор по **пути** файла.
3. Успех → команда `AddMediaSource` (вид и длительность подтверждены разбором; путь записывается в источник) → строка закрывается, выделение переходит на новый источник.
4. Отказ разбора → строка `Failed` с причиной и повтором. Отказ команды добавления → `requeue_after_probe`.

## Перенос на таймлайн

- `src/ui/timeline/drop_media.rs`: `DropContext`, цель `Insert` (магнит главной дорожки, `PlaceSource`)/`Existing`/`NewTrack`/`Refused`, прилипание через `snapped_start`, предпросмотр (плашка, время, дорожка), команда `InsertClip` или `InsertClipOnNewTrack` на отпускании.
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

## Preview assets карточек (шаг 13)

- `src/app/library_media.rs` владеет transient `LibraryMediaPresentation`; это не часть `Project` и не каталог. Cache хранит ограниченные LRU texture thumbnail (волны — из общего `Hearing`, их слушает `sound.hear`) и ownership pending `RequestId` для `MediaContentKey` (MediaId + сессионная ревизия); request routing следует за LibraryFrame.visible текущего UI-кадра. Undo/ветвление и жизненный цикл адресов описаны в `mem:viewport-caches`.
- `SourceReport::frame_size()` проходит через `MediaSourceSpec` в optional `MediaSource::frame_size()` и JSON `SourceFile.frame_size` (`#[serde(default)]` для старых проектов). Geometry допустима только у video source; audio source с ней отклоняется `ModelError::FrameSizeWithoutVideo`.
- `EditorApp::sync_library_media` просит bounded thumbnail только для видео; thumbnail geometry берётся из `source.frame_size()`, а legacy/manual source без неё используют project `frame_size` как fallback. Верхняя сторона приходит из `LayoutConfig::library_thumbnail_long_edge`; UI сохраняет aspect actual texture.
- `ui::left_library::{LibraryVisual, LibraryVisuals}` — narrow boundary между app cache и UI. `CardRow` получает borrowed visual; `cards.rs` рисует настоящие texture mesh/waveform peaks. Import card без `MediaId` не показывает ложный loading.
- Frame/terminal event принимается только pending owner. Late event удалённого source вызывает `discard_request`, не `unavailable`; это сохраняет retry после Undo. Для живого source `Failed`/`Cancelled` остаются честным unavailable marker.
- Приёмка: `app::media_tests::{library_media_results_arrive_while_preview_is_idle, portrait_source_reaches_library_as_a_portrait_thumbnail, undo_restored_source_retries_thumbnail_after_absent_response, undo_restored_source_retries_thumbnail_after_absent_failure}`; import сохраняет report geometry в `app::library_tests::import_through_the_dialog_turns_a_file_into_a_source`; persistence — `project_file::tests::round_trip::source_frame_geometry_survives_round_trip`; fitting helper — `ui::left_library::cards::tests::portrait_thumbnail_is_letterboxed_without_stretching`.


## Creative library (шаг 17)

- `ui/left_library/creative.rs` рисует provider header/capabilities и возвращает typed `LibraryAction`; оно не меняет `Project`. Media/Audio затем используют существующие project-source cards, остальные вкладки имеют свои entries, а Graphics честно Empty.
- Manual title/subtitle создают document clips через `app/creative_actions.rs`; Auto captions — только маркированный mock. Test effects/filters можно добавить лишь на выбранный visual clip, transition — лишь на выбранную допустимую boundary пары; выбранный transition получает duration/remove controls.
- Не использовать закрытые CapCut resources и не повторно называть один набор demo cards под разными вкладками. `EffectRenderSupport` обязан быть показан: saved synthetic preview не равен renderer-applied.


## Empty Media UI (2026-09-30)
LibraryTab display/order: Media, Audio, Text, Stickers (Graphics), Effects, Transitions, Captions (Subtitles), Filters. Typed enums/providers unchanged. Only Media with no sources/import jobs/search and filter All routes to left_library/empty.rs; clears stale card_keys, shows true Import tile and simulation/unavailable copy. Pending/failed imports and search/filter no-results retain their distinct live card flows. Import tile adapter in src/widgets/import_tile.rs delegates passive painter/ImportTileMetrics to crates/fasticreator-ui; returns original LibraryAction::ImportFiles. visual_tests checks real click → source+rendered thumbnail, unavailable → unchanged document/savepoint, failure → real Retry → rendered source, each tab → own typed provider.

## Missing files (2026-12)

- Replacement of a missing source is the service `media.source.relink` (`session/services/relink.rs`, `mem:works`): the file is examined first, `check` rejects missing streams, still/video mismatch and material shorter than the clips use, only then `RelinkMediaSource` comes out. `app::relink` orders it and says how it ended; a file located by another program also clears the mark (`follow_ended_relink`).
- `ClipVisuals::is_missing` tells the timeline which clips to paint as missing; the list comes from `SaveFlow::unresolved_sources`.

## First clip sets the project format (2026-12)

- `Project::match_first_clip(media)` (`crates/document/src/model/project/first_clip.rs`) runs inside `PlaceSource`/`InsertMedia` before placement, so undo restores both. Only values still equal to `ProjectSettings::default()` are replaced; stills, <720 short side and >4096 long side keep the size; the rate goes through `FrameRate::closest_common` (0.5% tolerance).
- `MediaSource::frame_rate` is optional and saved in the project file; old files have none.

## Failed import cards (2026-12)

- A failed card has Retry and Dismiss (`LibraryAction::CancelImport` on a job without a request removes the row). The card tooltip gives the full name and the failure text; over the card buttons only the button's tooltip shows.

## Effect tiles
Click: selected clip, or a layer at the playhead when nothing is selected. Context menu: `Apply to selected clip` (only with a selection), `Add as layer at playhead` (`LibraryAction::AddEffectLayer`).
