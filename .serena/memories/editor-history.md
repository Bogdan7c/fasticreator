# История правок, жесты и сохранность (шаг 04)

План/статус: `docs/ui-readiness.md` (разделы 3, 5.8, 6, 8, 12). Код: `crates/document/src/editor/{history,savepoint,gesture,action}.rs` + `controller.rs`.

## Модули
- `history.rs` — одна `History` на всех авторов: у шага есть автор и операция, `HistoryLimits { states, bytes }` (`[history]` в `workspace.toml`): число шагов — на каждого автора, память — одна на историю и версии. `HistoryOutcome::{Restored, Disputed(Box<Conflict>), NothingToDo}`. Снимки, а не журнал обратных команд. Если после шага документ никто не менял, Undo подменяет снимок; иначе это слияние (`history_step.rs`, `Sides::merge`), и чужого оно не трогает. Подробно: `mem:document-places`, раздел об авторах.
- `savepoint.rs` — `SavePoint` (`Arc<Project>` эталон + `written` + кэш `dirty` + `saved_at` + `pending` + `failed`), `SaveState::{NeverSaved, Dirty, Saving, Saved, SaveFailed}`, метка записи `SaveTicket`, `SaveBegin{ticket, snapshot}`, `DocumentOrigin::{New, File{written_at}}`. Протокол: `begin_write(&document)` делает снимок и метку, `complete_write(ticket, written_at, &document)` ставит эталоном **записанный снимок** и пересчитывает dirty, `fail_write(ticket, &document)` отмечает отказ; ответ с чужой меткой игнорируется. `refresh()` вызывается на каждом переходе документа и после ответа записи. Контроллер: `begin_save() -> Option<SaveBegin>` (отказ, если запись уже идёт), `complete_save`, `fail_save`, `save_in_progress()`, `saved_at()`. `mark_saved` удалён — состояние сохранности ставит только подтверждённая запись. Подробности формата и пути файла: `mem:project-file`.
- `gesture.rs` — `OpenGesture { changes: Vec<DocumentChange>, revision_at_begin }`, `GestureOutcome::{Committed(DocumentChange), NothingChanged, Cancelled, AlreadyClosed}`, `GestureError::AlreadyOpen`.
- `action.rs` — `EditorAction::{Command, BeginGesture, FinishTyping, CommitGesture, CancelGesture, Undo, Redo}`: низкоуровневый маршрут editor-команд; шаг 19 добавил над ним application-owned intent router, см. `mem:editor-actions`.

## Инварианты
- `OpenGesture` хранит место, шаги, основу и показанное отдельно от подтверждённого; чужая правка ложится под жест, не лёгший шаг снимает жест целиком (`GestureOutcome::Lost`): `mem:document-places`. История ограничена числом и памятью (`[history]`).
- Ревизия `DocumentRevision` отражает только актуальность чужого расчёта: растёт на каждом настоящем изменении, включая Undo/Redo и смену проекта, и НИКОГДА не уменьшается. Dirty ревизией не считается.
- Dirty = `document != baseline` (`Project: PartialEq`), кэш обновляется на переходах документа, не каждый кадр. Undo к сохранённому состоянию снова даёт `Saved`, ветвление после Undo — `Dirty`.
- Пока открыт жест, `apply` не пишет запись истории, а копит изменения жеста (дедуп по равенству `DocumentChange`); `commit_gesture` пишет одну запись, `cancel_gesture` возвращает документ к состоянию на курсоре истории и записей не трогает.
- Правило посторонних команд одно: любая команда во время жеста входит в этот жест (включая удаление объекта жеста). Проверка «изменился ли документ» — по ревизии (`OpenGesture::changed_since`), она O(1).
- `undo`/`redo` во время открытого жеста => `HistoryError::GestureOpen`; `can_undo()/can_redo()` возвращают false и во время жеста (кнопки гаснут).
- Новое изменение после Undo стирает повторяемую ветку (`History::record` обрезает хвост по курсору).
- Набор текста: подряд идущие `ClipTextChanged` одного автора складываются в одну запись (`History::extend`), пока не придёт `finish_typing`, Undo/Redo, другая или чужая команда.
- Граница памяти: `HistoryLimits`, вытесняются самые старые шаги (включая начальное состояние).
- Жест при внешних событиях: потеря фокуса окна и отпущенная кнопка без подтверждения панели => подтверждение; `replace_document(document, DocumentOrigin)` => жест снимается, история и savepoint начинаются заново; `DocumentOrigin::New` даёт `NeverSaved`, `DocumentOrigin::File{written_at}` даёт `Saved` с временем файла.
- Dirty не считается по ревизии: эталон сравнения — содержимое, а не счётчик. Правка во время идущей записи оставляет `Dirty`, потому что эталоном становится записанный снимок, а не текущий документ.

## UI-маршрут
- Панели возвращают `Vec<EditorAction>`; исполняет только `EditorApp::apply_actions`. Порядок в `compose`: `follow_gesture_input` (Escape + `ctx.stop_dragging()`) до панелей, `close_orphan_gesture` после них.
- Инспектор: `DragLifecycle` следит за `drag_started`/`drag_stopped` слайдеров; действия кадра собираются как Begin -> команды -> Commit.
- Кнопки Undo/Redo в тулбаре таймлайна (индексы 1 и 2) берут `timeline::HistoryButtons { undo, redo: Availability }`.
- `Availability::{Enabled, Disabled}` в `widgets/control.rs` — граница ввода: control выделяется через стабильный `allocate_control` ID, недоступность блокирует и mouse, и keyboard, а причина видна в tooltip/accessibility. `chrome::{icon_button_with,toggle_switch_with,track_slider_with}` передаёт availability этому владельцу; панель не дублирует проверку lock.
- Фиктивных подписей сохранения нет: шапка показывает `notices::save_state_label(save)`, служебная полоса — плейхед. Время сохранения придёт с файлом проекта (шаг 06).

## Тесты
- `editor/tests/history.rs`: приёмка истории и жестов (split->Undo->Redo, 100 обновлений = 1 запись, group undo = 1 запись, atomic cancel, branching, savepoint, граница памяти, отказы).
- `app.rs::tests`: `history_buttons_restore_and_delete_the_clip_again`, `undo_button_is_inert_while_history_is_empty`, `escape_cancels_the_document_gesture`, `focus_loss_commits_the_open_gesture`, `slider_drag_previews_live_and_records_one_entry` (настоящее перетаскивание: ручка слайдера ищется по фигурам кадра, см. `inspector_slider_knob`).
- Инвариант «Undo/Redo не обращаются к декодеру» держится тем, что `editor` не зависит от `backend`; теста на него нет (появится с медиасервисами, шаг 05).


## Keyframe-команды (шаг 16)

- `EditorCommand::{SetClipKeyframe, DeleteClipKeyframe, MoveClipKeyframe, SetClipKeyframeEasing, StopClipAnimation}` исполняются через `EditorController` как обычные document changes (`ClipKeyframesChanged`) и поэтому persist/Undo/Redo получают бесплатно из snapshots.
- Drag keyframe-lane и canvas transform используют `BeginGesture`/`CommitGesture`; cancel внешнего document gesture очищает временный `state.timeline` drag без изменения документа.
- Auto-key lives in `editor::style_edit`: `EditMoment::new(project, at)` + `commands_for_look` / `command_for_knob` / `commands_for_reset`. Inspector, canvas and alignment buttons all use it; an animated knob gets a key at the playhead, a constant one changes the whole clip.
