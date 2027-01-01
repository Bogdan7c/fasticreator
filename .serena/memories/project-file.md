# Файл проекта и сохранение (шаг 06)

## Что это
Версионированный файл проекта (`crates/document/src/project_file/`) и поток сохранения/открытия на уровне приложения (`src/session/project`, `src/app/{save_flow,picker}.rs`). Формат — отдельный слой: модель не знает про serde, формат не знает про egui.

## Слои и владельцы
- `project_file/schema.rs` — схема файла (`FileHeader`, `FileEnvelope`, `ProjectFile` и части: настройки, источники, дорожки, клипы, стиль, маркеры). Время и длительности — тики `i64`, частота кадров и скорость — числитель/знаменатель. Шаг 12 добавил потоки: `SourceFile.streams: Option<MediaStreamsFile{video,audio}>` и `ClipFile.stream: Option<MediaKindFile>` (оба `#[serde(default)]` — файл прежнего вида читается). Ключи файла: `format`, `version`, `project{settings,sources,tracks,markers}`; контракт ключей проверяется тестом `file_contract_uses_expected_keys`.
- `project_file/write.rs` — `encode(&Project) -> Result<Vec<u8>, WriteError>` (читаемый JSON; ошибка возможна только от нечисловых `f32` в стиле). Диск не трогает.
- `project_file/read.rs` — `decode(&[u8]) -> Result<Project, LoadError>` (два прохода: шапка, затем тело), `load_document(&Path) -> LoadedProject{document, written_at, lost_files: Vec<LostFile{media, path}>}`, `unresolved_sources(&Project) -> Vec<MediaId>`. Неразрешённым считается источник без пути или с путём к отсутствующему файлу; в документ это состояние не пишется.
- `project_file/atomic.rs` — `ProjectWriter::write(path, bytes, over: Over)` (единственная точка записи байтов; `Over::Known(отпечаток)` сверяет файл перед самой заменой), `AtomicProjectWriter`, `save_document(&Project, &Path, &dyn ProjectWriter) -> SavedFile{path,written_at,bytes}`. Замена: временный файл рядом с целевым → `sync_all` → `fs::rename`; при отказе временный файл удаляется, прежний файл не тронут.
- `project_file/own_file.rs` — `OwnFile`: файл открытого проекта, замок на нём (`document::file_lock`, `flock` на соседнем `.имя.lock`) и отпечаток SHA-256 того, что мы в нём оставили (`print.rs`). `FileTrouble::{ChangedOutside{found},OpenElsewhere,LockUnreadable}`, `Consent::{OwnWork,Seen(print),FreePlace}`. Согласие идёт с самой записью (`Destination::Replacing{path,seen}`) — на отпечаток, который видел человек, и на одну попытку; отпечаток становится своим только после удачной замены. `ChosenFile::of` снимает его в потоке диалога сразу после ответа: файла не было — только на свободное место. Сверка перед заменой: содержимое, потом приметы файла (`print.rs::Found::is_still_at`). Права нового файла — от прежнего (`file_look.rs`). Пишут в проект только через него; `save_document` без сверки — для тестов и сборки сцен.
- Соседние имена (черновик записи, замок) длиннее самого файла. Мерку не угадывают: сначала полное имя (`document::atomic_file::with_sibling`), и только на отказ самой системы «слишком длинное» (unix `InvalidFilename`, Windows коды 123/206) — укороченное до 255 байт по границе знака с отпечатком целого (`fit_name`, `sibling_name`, `LONGEST_NAME`); соседа (`sibling_name`) считают от имени в нижнем регистре — на диске без различия регистра замок один, а где регистр различают, два длинных файла, отличающиеся заглавными, дают лишнее «занято» (принято, строка в `docs/backlog.md`); правило на всех системах одно, так что на NTFS/exFAT/сетевой папке старая и новая сборка берут один замок. Копию называют так, чтобы записка и замок рядом влезли целиком (`copies::BESIDE_ROOM`): по имени записки находят копию.
- `session/project/{home,saving,scribe,names}.rs` — `ProjectHome` (место, документ и поколение вместе), `Saving` (начатая запись), `Scribe` (один поток: пишет по просьбе и по сроку), `ChosenFile` (расширение дописали мы — чужого файла не заменяют).
- `session/project/desk.rs` + `desk/{judge,parting,trouble,writing,opening,person,told}.rs` — `ProjectDesk`: ведёт дело с файлом (сохранить, сохранить как, открыть, новый, закрыть) и решает всё сам; `judge(in_file, now, unsaved) -> Verdict` — единственное правило о несохранённом, его зовут и стол, и порт `ProjectActions` (`changing.rs`). Язык стола — `PendingIntent`, `UnsavedChoice`, `FileChoice`, `SaveEvent`.
- `session/project/desk/opening.rs` — открываемый файл читает поток `project-reader`; `ProjectDesk::{opening,stop_opening}`. Пока читают, чужие правки ждут (`NoEdits::Parting`). Брошенного чтения не ждёт никто: замки программы общие (`project_file::Locks`, один на `ProjectHome`), и второе чтение того же файла просто делит замок с первым.
- `session/project/aside.rs` — `ProjectHome::{put_aside,put_somewhere,left_over}`: копия работы, с которой расстаются (`PutAside` внутри `Leaving`), и копии прошлых запусков. Отложенная копия сразу принадлежит проекту; расстались — остаётся человеку, нет — уберут после сохранения.
- `session/project/tidying.rs` — уборка: `Confirmed` (где ещё лежит та же работа, сверяется с диском перед уборкой) и `ProjectHome::chore` (диск не в потоке окна: окно зовёт `does_chores_aside`, проверкам — `wait_until_tidy`). Копию никогда не переписывают и убирают только с `Confirmed`. Записка копии помнит спасённые, от которых она пошла (`Note::ancestors`): первая запись в настоящий файл убирает всю цепочку (`remove_ancestors`). Спасённый проект (`SavePoint::rescued`) не сохранён, пока его не записали.
- `Spot`/`Destination`/`Wanted` (`names.rs`): куда ведёт имя, узнают вне окна; `Wanted::seen` — отпечаток выбранной копии, при несовпадении `LoadError::NotTheChosen`.
- Случайная проверка всего этого — `src/app/save_tests/any_life.rs` с моделью `any_life/ledger.rs` (`FASTICREATOR_RANDOM_FILES`, `FASTICREATOR_RANDOM_FILES_FROM`).
- `project.open`/`project.new`: `unsaved = refuse|discard|save|keep_copy`, `project.open` ещё и `copy: newest`; `save`/`keep_copy` требуют права `save_project` (`access`).
- `app/save_flow.rs` — `SaveFlow`: окно перед столом (`Person`): диалоги, предложенное имя, слова, потерянные исходники (`save_flow/lost.rs`). Решений о файле здесь не принимают. Проверкам: `EditorApp::wait_for_opening` (`save_tests.rs`), файл на медленном диске — `session/project/slow_file.rs`.
- `app/picker.rs` — `FilePicker::{pick_project_to_open,pick_project_to_save}`, `SystemFilePicker` (rfd), `suggested_file_name`, `project_name_from_path`.
- `ui/file_menu.rs` — меню `File` (New Project, Open Project…, Save, Save As…, переключатель Autosave), возвращает `FileMenuChoice`. `ui/confirm.rs` — модальное подтверждение (`UnsavedAnswer::{Save,Discard,Cancel}`). `ui/top_bar.rs` возвращает `Vec<TopBarAction>` (`File(choice)` / `RequestClose`).

## Инварианты
- Внешний документ входит в модель только через `Project::restore(ProjectRestore)`: проверки те же, что у команд монтажа (номера, ссылки, диапазоны, вид содержимого/дорожки, кадр маркера). Счётчик номеров лежит в файле (`next_number`, с версии 51), у старых файлов начинается после самого большого; повтор и ноль — отказ. С версии 51 в файле есть личность проекта (`identity`), а качество просмотра лежит отдельной частью `view`: `mem:document-places`.
- Разбор различает причины: `NotAProjectFile`, `UnsupportedVersion` (версия 0 или больше `FORMAT_VERSION`), `Malformed` (строка/столбец), `Value(ModelError)`, `Restore(RestoreError)`, `Read{kind}`. Документ приложения заменяется только целиком.
- Сохранность: `SavePoint` хранит `Arc<Project>` эталон, `written`, `dirty` (сравнение содержимого), `saved_at`, `pending` (запись с меткой) и `failed`. Состояние `SaveState::{NeverSaved,Dirty,Saving,Saved,SaveFailed}`: `Saving` важнее прочих, `SaveFailed` показывается, пока файл не содержит текущий документ.
- Эталон — записанный снимок, а не текущий документ: правка во время записи оставляет `Dirty`. Ответ записи применяется только при совпадении `SaveTicket`; устаревший ответ игнорируется. Время сохранения приходит от успешной записи, у открытого файла — от времени файла.
- `DocumentOrigin::{New,File{written_at}}` в `replace_document` (контроллер и приложение): новый проект даёт `NeverSaved`, прочитанный файл — `Saved`.
- Путь проекта не хранится ни в UI-состоянии, ни в документе. Автосохранение — настройка `workspace.toml`; действующее значение держит `ProjectHome`.
- Чужое не затирают: файл изменён снаружи или открыт в другом окне — работа остаётся в памяти, человека спрашивают один раз на беду (`src/app/save_tests/foreign.rs`, `tests/one_writer.rs`). Пропавший файл пишут заново.
- `Popup` и `Modal` в egui первый кадр проходят как sizing pass и содержимое не рисуют: проверки меню и подтверждения ищут подписи со второго кадра.

## Тесты
`crates/document/src/project_file/tests/{round_trip,validation,storage}.rs` (круговой рейс всех наборов, причины отказа, диск и права доступа), `crates/document/src/editor/savepoint.rs::tests` (состояния и метки записи), `crates/document/src/editor/tests/history.rs` (смена проекта), `src/app/save_tests.rs` (путь пользователя: меню, подтверждение, autosave, stale completion, время сохранения). Общие средства тестов — `src/test_support.rs` (`TempDir`, `FakeWriter`, `FlakyWriter`, `fixture_project`, `project_with_asset_path`). Потоки (шаг 12): `round_trip::{chosen_clip_stream_survives_round_trip, legacy_file_without_clip_streams_reads_the_source_kind}` (dual-stream рейс и функциональный legacy-путь: поле `stream` снято из JSON → поток выводится из вида источника), `validation::{text_clip_does_not_claim_a_stream_in_the_file, source_without_any_stream_is_rejected}`.

## Правила потоков в файле (шаг 12)
- Пишутся потоки источника (`streams`) и поток медиаклипа (`ClipFile.stream`); у текстового клипа поле потока не пишется (у текста потока нет).
- У файла прежнего вида (поля нет) поток клипа выводится из **основного вида источника** (старый формат знал один поток на источник), поэтому несовместимая пара «источник одного вида на дорожке другого» сохраняет прежнюю причину отказа `TrackKindMismatch`, а не новую `StreamNotInSource`.
- Записанный поток проверяется против потоков источника при сборке (`StreamNotInSource`); источник без единого потока отклоняется (`ModelError::EmptyStreams`).

Приёмка шага 06 и список проверок: `docs/ui-readiness.md` §5.10; изменения по файлам — §15. Внутри шага сохранение устроено по той же идее, что и медиасервисы (`mem:media-services`): у результата есть поколение/метка, и запоздалый ответ никого не обманывает.


## Project-file keyframes
- `ClipFile.animation` and `EffectFile.animation`: list of `{parameter, keys: [{at_ticks, value, easing}]}` (`project_file/keyframes.rs`). Files with it are version 3; without it the older version is written, so older builds still open them.
- The old `keyframes` block is read only and converted without changing the picture.

## Project-file creative data (шаг 17)

- Формат остаётся version 1: новые optional/defaulted поля однозначны для legacy документов. `ProjectFile.transitions: Vec<TransitionFile>` и `ClipFile.effects: Vec<EffectFile>` имеют `#[serde(default)]`; `ClipFile.text_presentation: Option<TextPresentationFile>` также optional/defaulted и не пишется у media clip.
- Schema хранит tagged typed kinds: text title/subtitle+origin, text style/color/alignment, test tint/monochrome/vignette или unknown effect, test crossfade или unknown transition. Writer сохраняет stable IDs, order, enabled, parameters и duration ticks; reader собирает `EffectStack`/`TransitionRestore`, а `Project::restore` повторно проверяет всё, что зависит от документа.
- Acceptance: `project_file::tests::round_trip::subtitle_and_test_effect_add_edit_save_open_and_undo`; schema key contract включает `project.transitions`. Отсутствие новых полей не меняет semantics старых text/media clip.


## Переименование формата (2026-10-04)
- Schema owns FORMAT_NAME=`fasticreator-project`, FILE_EXTENSION=`fcut`, DEFAULT_FILE_NAME=`Untitled.fcreator`; version остаётся 1, содержимое не менялось. LEGACY_FORMAT_NAME=`opencut-project` разрешён только reader; LEGACY_FILE_EXTENSION=`ocut` реэкспортируется в picker для Open filter. Save filter/предлагаемое имя — только новый бренд.
- Legacy чтение сохраняет прежний порядок header→version→body→model; не ослабляет foreign/version/value/restore проверки. Existing Save обновляет подпись по текущему пути; Save As создаёт `.fcreator`, исходный файл остаётся неизменным.
- Tests: `crates/document/src/project_file/tests/branding.rs` (все fixtures: старый реальный файл→load→save new→reload, original preserved, future version и foreign format); `src/app/save_tests/branding.rs` (actual File Open→rendered document/status/name→Save As→background AtomicProjectWriter→reload). Кадры UI сценария имеют монотонное время.


## S20 current update

S20: save-close request is idempotent while after_write CloseWindow pending. Cancel/failed save leave playback running; edits during write require latest snapshot retry. Editor consumes approval immediately after pump_save before input, then physical shutdown drains before workspace flush and Close once. BackgroundProgressConfig poll16ms progresses worker/close without user input. Functional tests src/app/save_tests/close.rs cover actual rendered playback, picker cancellation, failure/retry/actual AtomicProjectWriter, latest snapshot, late frame exact release, missing owner and cleanup error. See docs/engine-preparation/input-close.md.
- Диалоги асинхронны: `save_flow` спрашивает через `ask_for_file`, ответ приходит следующими кадрами (`ProjectDesk::follow_choice`). Автосохранение от диалогов и кадров не зависит. Путь проекта меняется только после удачной записи; исключение — у проекта ещё нет места (иначе не сработал бы повтор).

## File version (2026-12)
- Version 53 adds `variants` (branches as diffs, absent without branches): `mem:variants`.
- One `FORMAT_VERSION` (see `schema.rs`, 53 on 2026-12-28) for every written file; all older ones are read, newer ones are refused with `UnsupportedVersion`. The old ladder "smallest version that fits" is gone: the owner does not need older builds to open new files. Raise the number when an older build would refuse or silently lose a part of the file.
- Optional parts are still skipped when unused (masks, compounds, title design, mix, speech fixes, effect copies).
- Where parts live: `masks.rs`, `compounds.rs` (`mem:compound-clips`), `text.rs` (`mem:titles`, word times: `mem:neural`), track mix and care (`mem:sound`), `speech_fixes`, `luts.rs`, `effects.rs`, `knobs.rs`.
- `speech_fixes` of the project (source, ticks in the file, text). Written only when there are any; removed together with the source.
- `color_profile` of a source (key of `color::Profile`). Written only when set by hand; an unknown key is `LoadError::UnknownColorProfile`.
- `luts` (tables as base64 of little-endian f32, each stored once) and `{kind: lut, table, input, strength}` effects referring to them by fingerprint (`project_file/luts.rs`). Older files with a LUT path are not read, by the owner's decision.
- Knob values with types (`project_file/knobs.rs`: whole, fraction, bool, choice, `{color}`, `{vector}`) and settings of unknown effects. Written only when a value is not a whole number or an effect is unknown. The kind is read from the record itself, so values and keys of a missing effect, or of a knob missing in this version, are kept and return with it.
- `EffectFile.name`, `EffectFile.folder` + `ClipFile.effect_folders` (id, name, enabled, order). A torn or nameless folder is `LoadError::BrokenEffectFolder`. Track effects have no folders.
- `EffectFile.shared {id, scope}` marks linked copies; `SourceFile.corrections` holds the templates of whole-file corrections.
- Version 24: `ClipFile.motions` (`project_file/motions.rs`: move, transition, cycle, travel); `fades` are for sound only. Picture fades, title animation and one-sided transitions of older files are dropped on purpose (owner: no compatibility).
- Version 23: `ClipFile.path` (`PathKeyFile`: place, bend smooth/corner/free with whiskers, easing), `StyleFile.pivot`, `StyleFile.separate_axes`. X/Y tracks of older files load as separate axes.
