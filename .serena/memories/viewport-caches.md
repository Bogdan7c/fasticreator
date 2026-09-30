# Виртуализация и идентичность содержимого (шаг 20)

## Владельцы и границы
- `ui::left_library::show` возвращает `LibraryFrame { actions, visible: Vec<MediaContentKey> }`; `layout::show_panels` передаёт видимую часть `EditorApp`. `compose` вызывает `sync_library_media` после отрисовки панелей: запросы следуют за viewport текущего кадра.
- `app::library_media::LibraryMediaPresentation` владеет ограниченными LRU-кэшами thumbnails/waveform/terminal marker и request→content mapping. `LibraryVisuals::visual_for(MediaContentKey)` даёт только borrowed view; document/UI не владеют текстурами.
- `MediaContentKey = MediaId + MediaRevision`. `model::media::content::{ContentRevision, RevisionSequence}` отделяет текущую ревизию снимка от общего `Arc<AtomicU64>` выдачи номеров. `MediaLibrary` владеет последовательностью, новый принятый source присоединяется к ней; relink выдаёт очередной номер только при настоящем изменении пути. Clone/Undo/Redo возвращает адрес снимка, но не откатывает счётчик. Поэтому ни повторный relink после Undo, ни новый source с повторно выданным MediaId не коллидируют с кэшем оставленной ветки.
- Сессионная ревизия/счётчик не сериализуются и игнорируются в PartialEq источника/реестра. Dirty определяется сохранёнными фактами: путь, streams, geometry и прочие поля, а не адресом кэша.
- Запросы вне viewport снимаются через `MediaService::cancel_out_of_view` (`CancelReason::OutOfView`); service удерживает in-flight запись до terminal event, cache снимает ownership без terminal marker. Возврат карточки разрешает повтор; поздний ответ не присваивается другой карточке.

## Интервалы таймлайна
- `Track` владеет `clip_intervals::ClipIntervals`: ленивый `OnceLock<Arc<IntervalEnds>>`, в котором массив дерева хранит максимальные концы поддеревьев. Нельзя делать partition_point по clip.end(): сортируются только начала, перекрытия разрешены, включая документы с main-track overlap при restore.
- Read API `Track::clip_indices_in_window(first, last)` возвращает упорядоченные номера клипов, пересекающих закрытое окно (кромка ещё рисуется). Пустая дорожка и перевёрнутые границы дают пустой iterator. Индекс не входит в PartialEq/файл проекта и не создаёт Dirty; готовый индекс разделяется снимками, инвалидация одного Track не меняет снимок.
- Инвалидация принадлежит model owner: insert/take, split, trim и speed. Split вставляет правую часть через insert_clip; trim пересортировывает начала после изменения геометрии. При добавлении новой команды, меняющей интервалы, обязательно сохранить сортировку и сбросить индекс.
- `ui::timeline::visible::visible_clips` пользуется read API дорожки и отдельно добавляет ведущий клип жеста. Не расширять непрерывный диапазон до ведущего клипа: это вернуло бы все невидимые промежуточные клипы.
- TrackRows рассчитывает offsets/visible_rows, `tracks::show` рисует viewport. ID заголовков относится к TrackId, но widget ID клипа — только к ClipId в общей области ID: смена дорожки во время live move не меняет адрес dragged/drag_stopped.
- `cards::grid_row_height` — точная сумма thumbnail + label; внутренняя item_spacing.y карточки равна нулю. Межстрочный gap задаётся отдельно в show_rows и не должен снова добавляться между thumbnail и label.

## Приёмочные тесты
- `app/media_identity_tests.rs`: relink→texture→Undo→другая привязка→новая texture, Undo/Redo, повторный MediaId после отмены AddMediaSource, возвращение к сохранённому пути снимает Dirty.
- `app/track_drag_tests.rs`: реальные pointer frames; после смены дорожки движение продолжается, отпускание закрывает жест, одна Undo возвращает track и время.
- `ui/timeline/visibility_tests.rs` (подмодуль `timeline::tests`): реальная отрисовка длинного overlay после прокрутки за короткие перекрывающиеся клипы.
- `model/project/clip_intervals_tests.rs`: пустой/обратный window, кромки, неизменность документа, ошибка/no-op, trim/speed/move/insert/delete, split и независимость старого снимка.
- `ui/left_library/cards_layout_tests.rs`: измерение настоящей карточки egui с межстрочным gap; высота совпадает с параметром виртуализации.
- `app/load_tests.rs` и `ui/timeline/tests.rs`: viewport budgets, bounded resources, delayed mock, idle и synthetic stress fixtures. Эти проверки не равны полной приёмке шага 20: сравнение времени UI-frame до/после остаётся отдельным требованием промпта.

Связанные контракты: `mem:document-model`, `mem:library-media`, `mem:editor-history`, `mem:timeline-geometry`.