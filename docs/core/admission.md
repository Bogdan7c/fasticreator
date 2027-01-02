# CORE-09: таблица допуска (черновик)

Обещания из задания владельца (разделы 3–10 и 12): чем доказано и чего не хватает. Составлена 31.12.2026, пересмотрена
01.01.2027 по коду `core-third` (`084545b7`). Это поиск причин, по которым блок **нельзя** считать законченным.

**Главное про сам код.** Он впереди `main` на GitHub на 542 коммита и там не проверялся: ни Linux, ни Windows, ни macOS,
ни мобильные цели его не видели.

**Как пересматривали.** Все строки не «доказано» сверены заново с названными в них проверками, «доказано» — выборочно, больше
трети, с чтением самих проверок. Запускались только дописанные при пересмотре и соседние с ними: программная карта, звуковая
подставная. Полный `cargo xtask check` и `selftest` при пересмотре не гонялись, настоящие видеокарта и микрофон не трогались.

## Как читать

Состояния: **доказано** — проверка упадёт, если обещание нарушить; **частично** — доказана часть; **нет**; **делается** — уже в
работе в соседних ветках (права, запись голоса, файл проекта и службы медиатеки, обходы окна); **ждёт замера** — проверки и
инструменты есть, не хватает [чисел с настоящей карты](#что-закроют-замеры); **нельзя проверить здесь**.

Где идёт проверка, если не помечено, — `cargo xtask check` и задание `linux` на GitHub (программная видеокарта). Пометки:

| Пометка | Где идёт |
| --- | --- |
| `[все]` | ещё и на Windows и macOS (переносимые крейты) |
| `[Л]` | только локально: на GitHub названа «НЕ ПРОВЕРЕНО» (`tests/architecture/ci-unverified.txt`) |
| `[Н]` | на GitHub идёт с правом перезапуска в одиночку (вид `нагрузка`) |
| `[Р]` | только руками: `#[ignore]`, ни одна команда не запускает |

«G6» в последней колонке — номер пробела в [списке пробелов](#пробелы).

Всего строк: 146 — доказано 94, частично 26, делается 10, ждёт замера 10, нет 4, нельзя проверить здесь 2. До пересмотра было
77, 43, 19, 0, 5 и 2.

## Числа из матрицы и стендов

| Что | Сколько |
| --- | --- |
| Строк матрицы `docs/core/coverage` | 829 |
| Из них с обходом (`bypass`) | 0 |
| Строк без своей проверки (`tests` пуст) | 168: 131 держится на общих проверках имён, у 37 названа причина (`untested`) |
| Строк без имени языка (`names` пуст) | 122: вид и память самого окна и правила модели, у каждой причина или область окна |
| Строк `service` и `extern` в `tests/architecture/exceptions.txt` | 6 (8 мест) и 1 |
| Команд, действий и работ в стенде равенства | 308: тремя дорогами без окна проходят все, с рукой в окне до конца сравниваются 66, в `uncovered.txt` 242; управления в окне нет у 22 (`controls/no_control.txt`) |
| Проверок `видеоблок` / `нагрузка` / `случайность` / `звук` в `ci-unverified.txt` | 67 / 21 / 6 / 1 строк (часть строк — целые модули) |
| Выключенных проверок (`tests/ignored.txt`) | 103, из них 21 гоняет `cargo xtask check --card` |

## CORE-01: инвентаризация и защитные проверки (раздел 3)

| Обещание | Доказательство | Состояние | Чего не хватает |
| --- | --- | --- | --- |
| Перечень действий и читаемых результатов, независимый от реестра | `tools/coverage_check.py`: каждый вариант команд документа, каждая настройка, метод памяти окна и каждое действие, работа, чтение и ресурс из `program.json` названы строкой; привязки окна — обход управлений `equivalence_tests/controls`: `the_walk_keeps_every_rule` (правила `a_control_names_what_it_does`, `every_deed_has_a_control_or_a_reason`) | доказано | Возможность одного окна без команды, настройки и имени держится только на обходе управлений |
| У каждой возможности: вход, выход, отказы, события, история, права, диагностика, адаптеры и исполняемая проверка | поля строк; `tools/coverage_check.py`: названные проверки существуют, имена из `names` есть в языке и названы все до одного, `adapters.window` сходится с привязками окна, строка без проверки и без имени называет причину в `untested` | доказано | О том ли названная проверка, скрипт не знает. Строки с именем держатся и на общих проверках имён: трёх дорогах и обходе управлений |
| Выбор, инструмент и локальная проба доступны по сессии, если меняют смысл операции | чтение `window.state`; `crates/kernel/tests/gestures.rs::a_preview_is_seen_by_its_owner_alone` `[все]`; программа называет цель явно, а не выбором (`window.point_at`) | доказано | — |
| Инвентарь, привязки UI, реестр и независимые сценарии сопоставлены | `equivalence_tests/coverage.rs::what_is_not_compared_is_named_and_only_shrinks` (реестр против сценариев); `equivalence_tests/controls`: рука нажимает каждое управление в каждом состоянии окна; `tools/coverage_check.py`: имена строк сверены с языком и с привязками окна | доказано | Без управления в окне названо 22 имени (`controls/no_control.txt`), каждое с причиной |
| Новые обходы блокируются | правила `bypass`, `service`, `mandatory`, `ignored` (`cargo xtask check --fast`), поломки в `cargo xtask selftest` | доказано | Пределы правил названы в `checks.md` (вызов по имени получателя) |
| Список старых обходов — ноль до 4.11 | `tests/architecture/exceptions.txt`, матрица | нет | 6 строк `service` (8 мест), 1 `extern`; в матрице обходов нет. G1 |

## CORE-02: самостоятельное ядро и единый вход (раздел 4)

| Обещание | Доказательство | Состояние | Чего не хватает |
| --- | --- | --- | --- |
| Ядро — библиотека в процессе, программа без окна и отдельный сервис | `crates/client/tests/talking.rs::inside_the_program`; `tests/serve.rs::two_programs_work_on_one_project_and_the_file_keeps_it`; `tests/serve_engine.rs::a_program_sees_and_hears_the_project_without_a_window` | доказано | Служба и движок собираются только под Linux |
| Локальный монтаж — типизированные вызовы без сериализации, сокета и копии проекта | `crates/kernel/tests/local_path.rs::a_window_edit_does_not_copy_the_project` и проверка при сборке там же: `EditorCommand` и `Project` не сериализуются `[все]` | доказано | — |
| Согласование версий, подключение, закрытие, переподключение к той же сессии | `crates/kernel/tests/connections.rs::both_sides_agree_on_the_language_and_the_ways_to_pass_a_frame`; `crates/client/tests/breaking.rs::a_restarted_program_returns_to_its_place` `[все]` | доказано | — |
| Одновременно окно, внешний клиент и независимый наблюдатель | `src/app/door_tests.rs::a_guest_and_the_window_hear_the_same_about_a_foreign_change`; `tests/serve_workshop.rs::a_person_and_three_programs_work_at_once_and_nothing_is_lost` | доказано | — |
| Тяжёлые данные — типизированные аренды: область, владелец, формат, срок, освобождение, цена копии | `kernel/tests/lending.rs::an_abandoned_place_returns_by_itself`, `a_resource_comes_back_exactly_once`, `the_limit_counts_what_is_really_taken`; `pieces.rs::a_lease_that_is_over_says_so` `[все]`; `ports/tests/frames.rs::a_program_without_a_window_gets_the_frame_of_its_moment` | доказано | — |
| Между процессами согласуется доступный механизм; по сети — ограниченные куски | `pieces.rs::a_resource_is_read_whole_in_pieces_no_larger_than_allowed` `[все]`; `ports/tests/frames.rs::the_way_of_delivery_is_agreed_or_refused` | частично | `Exported` и `Encoded` движок не исполняет, чужому процессу предлагают только сырые байты (`session/door`). Назвать непроверенным |
| Внешние взаимодействия идут через порты | правило `service` | делается | 6 строк `service`: окно само опрашивает службы по кадру и смотрит на диск. G1 |
| Минимальный клиент SDK без приватных модулей: открыть, узнать, прочитать, поправить, следить за ходом, кадр, экспорт | правило `crate` для `client`; `tests/serve_sdk.rs::an_outside_program_opens_reads_edits_and_sees_the_frame` | частично | Ход долгой работы и экспорт отрезка — `an_outside_program_exports_a_range`: идёт только по `cargo xtask check --card` на этой машине. G3 |
| Тот же сценарий с отдельным сервисом | те же проверки `serve_sdk.rs`: служба и клиент — два процесса | частично | То же. G3 |
| Нет GPU — описанная причина, документ, история и журнал доступны | `crates/engine/src/ports/tests/frames.rs::a_frame_needs_its_right_and_a_card`: названный отказ, правка, история и журнал | доказано | — |
| Ядро и контракты не знают egui, winit, Wayland, видеокарты, FFmpeg | правило `crate` (`tests/architecture/crates.rs`), сборки `portable` и `mobile-deps` | доказано | Для `d81a715e` сборки чужих систем не запускались. G2 |
| Адаптер объявляет ограничение и цену; качество не меняется тихо | поля аренды `is_draft`, `lacking`, `cost`; `frames.rs` портов; `measures.rs::a_place_that_is_not_cut_out_yet_makes_the_numbers_a_draft` | доказано | — |
| Пути, регистр, Unicode, блокировки, часы, процессы, без окна, жизнь приложения | `tests/serve_paths.rs`, `tests/one_writer.rs`, `tests/serve.rs` | частично | Только Linux (на Windows — тесты документа и каналов). Назвать непроверенным |
| Локальное встраивание без дочернего процесса и порта | `crates/client/tests/talking.rs::inside_the_program` `[все]` | доказано | — |
| CI: переносимое и платформенное раздельно; сборки Linux, Windows, macOS, мобильная цель, прогон без UI | `.github/workflows/checks.yml`: `portable`, `mobile-deps` | частично | Код не отправлен: `main` на GitHub позади `core-third` на 542 коммита. Мобильная цель — только `cargo check`. G2 |
| Реальный запуск на Windows, macOS, мобильных | — | нельзя проверить здесь | Называть отдельно: проверены сборки, не запуски приложения |

## CORE-03: один контракт (раздел 5)

| Обещание | Доказательство | Состояние | Чего не хватает |
| --- | --- | --- | --- |
| Команды: вход, клиент, цель, версия, ID операции, результат, затронутое или отказ | `operations/tests/language.rs::every_operation_and_reading_is_described`, `refusals.rs::a_refusal_names_the_reason_the_command_the_field_and_the_object`, `there_and_back.rs::every_operation_survives_the_way_there_and_back`; `kernel/tests/editing.rs::an_edit_is_seen_by_everyone`, `resending.rs::nothing_is_done_twice` `[все]` | доказано | — |
| Чтения различают сохранённое, подтверждённое, пробу и отрисованное | `Situation.file`; `gestures.rs`, `past.rs`; `src/app/window_tests/screen.rs::an_attempt_under_the_hand_is_not_the_document` | доказано | Сохранённое видно состоянием файла, его содержимое не читается |
| События: номер, источник, ревизия, операция; подписка от снимка без потерь | `crates/kernel/tests/news.rs::nothing_is_lost_between_the_snapshot_and_the_subscription` `[все]` | доказано | — |
| Описание возможностей: типы, пределы, права, отмена, отказы, доступность | `crates/protocol/src/capability.rs`; `describing.rs::every_reason_is_explained`; `reading.rs::availability_answers_for_this_object_now` `[все]` | доказано | — |
| Работы: владелец, версия входа, очередь, прогресс, зависимости, отмена, освобождение | `kernel/tests/jobs.rs::work_waits_for_what_it_stands_on`, `cancelling_waits_for_the_executor`; `series.rs::a_series_is_taken_whole_or_not_at_all`; `endings.rs::an_order_can_be_taken_back_at_any_moment` `[все]` | доказано | Не все службы переведены на работы: см. «Внешние взаимодействия» |
| Принятая команда, конченная работа и показанный кадр различаются | `acting.rs::a_long_action_answers_with_a_job`; `src/app/window_tests/screen.rs::accepted_counted_and_shown_are_three_different_things`; `tests/serve_diagnostics.rs::a_chain_leads_from_an_edit_to_every_frame_it_changed` | доказано | — |
| Повтор после обрыва не применяет дважды; срок ключей и «исход неизвестен» | `scenario.rs::an_edit_whose_answer_was_lost_is_applied_once`, `repeats.rs::a_forgotten_answer_is_an_unknown_outcome` `[все]` | доказано | — |
| Медленному клиенту — ограниченная очередь с отметкой пропуска; правка не ждёт | `news.rs::passing_news_gives_way_to_important_news`, `scenario.rs::a_slow_watcher_recovers_from_a_snapshot` `[все]` | доказано | — |
| Имена без подписей, виджетов и мест меню | `equivalence_tests/ux.rs::a_hidden_inspector_does_not_break_the_program`, `renamed_menu_rows_do_not_break_the_program`, `a_renamed_button_does_not_break_the_program` | доказано | — |
| Адаптер находит виджет, раскрывает панель, подсвечивает действие, объясняет, почему скрыто | `window.controls` и цель `control` у `window.point_at`; `src/app/window_tests/controls.rs`: `a_control_is_found_where_the_person_sees_it`, `what_cannot_be_done_says_why`, `a_pointed_control_is_opened_by_the_person` | доказано | Закрытую панель открывает человек кнопкой Show: программа только указывает (решение владельца от 29.12.2026) |
| Без окна доступность операции сохраняется | `tests/serve_works.rs::a_program_mixes_and_repairs_a_project_without_a_window` | доказано | — |
| CI показывает разницу схем, смысл проверяют сценарии | `cargo xtask language` (`language.json`, `protocol.json`, `program.json`); в `cargo xtask selftest` — поломки: пропали поле ответа и чтение программы | доказано | `program.json` сверяется только на Linux |
| Совместимость сохранённых проектов проверяется отдельно | `crates/document/src/project_file/tests/old_files.rs::files_of_former_versions_open_look_the_same_and_survive_saving`: настоящие файлы версий 1, 21 и 51 | доказано | — |

## CORE-04: перенос всех путей (раздел 6)

| Обещание | Доказательство | Состояние | Чего не хватает |
| --- | --- | --- | --- |
| Каждый срез: доступность, результат, чтение, события, отмена, повторное открытие; старый обход отключён | стенд равенства; правило `bypass` | частично | До конца с рукой в окне сравниваются 66 из 308 имён; остальных в окне доводит до ядра обход управлений, без окна проходят все. G6 |
| Проекты, медиатека, импорт, перепривязка, прокси, сохранение, восстановление, шаблоны, настройки | `tests/serve_opening.rs::work_left_by_one_service_is_opened_in_the_next`, `serve_settings.rs`, `serve_shelves.rs`, `variant_files.rs`; намерения `equivalence_tests/intents/files.rs`, `project.rs`, `ahead.rs` (копии, кеш) | делается | Службы файла и медиатеки доделываются в соседних ветках, не влиты; проект и полки с рукой в окне не сравниваются. G1, G6 |
| Монтаж, вложенность, выделение, скорость, переходы, маркеры, ключи, формулы, связи | команды документа открыты все (`language.json`); `crates/operations/tests` | частично | Большинство команд не сравнивается «рукой и программой». G6 |
| Плеер, кадры, звук, уровни, текст, субтитры, графика, трекинг, маски | `player.*`, `project.frame`, `project.sound`; `ports/tests/hearing.rs`; намерения `intents/objects.rs` (`tracking.attach`, `masks.pick`); `window_tests/voice.rs::a_program_records_a_take_in_plain_sight` | делается | Запись голоса чинится в соседней ветке; `motion.record.take` программе не открыт. G1 |
| Цвет: стадия, домен и причины преобразований; поведение холста, превью и экспорта прежнее | `ports/tests/measures.rs::the_path_of_colour_names_every_stage_and_its_reason`; `src/app/client_frame_tests.rs::a_client_gets_the_very_frame_the_window_shows`; `color.match` — намерение «цвет под образец» (`intents/matching.rs`) | частично | Готовый файл с превью сверяет `tests/same_picture` — только по `check --card`, на настоящем кодере ещё не запускалась; обычный прогон проверяет саму мерку на файле-дублёре `libx264`. G3 |
| Копии, частицы, физика, связи, инструменты, кеш, закрепление | `tests/serve_physics.rs`; `ports/tests/diagnostics.rs`; намерения `intents/ahead.rs` («физики нет», «очистка полки кеша»); без кадров окна — `src/session/works/tests/unseen.rs` | доказано | — |
| Рендер, экспорт, анализ, декодирование, расширения, профилирование, диагностика | `ports/tests/exports.rs` (помощник подставной); `tests/serve_engine.rs::a_program_exports_a_video_without_a_window` — по `cargo xtask check --card` | частично | На GitHub настоящий экспорт не идёт. `project.script.build` и `jobs.measurements.save` программе не открыты. G1, G3 |
| Жест: сотни движений — одна запись истории | `src/app/tests.rs::slider_drag_previews_live_and_records_one_entry` | доказано | — |
| Незаконченная проба не попадает в чужую сессию, автосохранение и экспорт | `kernel/tests/gestures.rs::a_preview_is_seen_by_its_owner_alone`, `projects.rs::an_autosave_does_not_take_what_is_in_hand` `[все]`; `ports/tests/exports.rs::what_is_in_hand_reaches_neither_the_file_nor_another_program`; `door_tests/shelves.rs::an_unfinished_gesture_never_reaches_a_shelf` | доказано | — |
| Правила доступности, проверки, изменения и сброса кеша — в ядре | `crates/document`, `crates/kernel`; правило `bypass` | делается | 6 строк `service`. G1 |

## CORE-05: совместная работа, ветки, задачи (раздел 7)

| Обещание | Доказательство | Состояние | Чего не хватает |
| --- | --- | --- | --- |
| Снимок с версией; долгое чтение не держит запись; выбор и черновик — у клиента | `reading.rs::a_snapshot_continues_with_events`, `lock_memory.rs`, `variants.rs::every_client_shows_what_it_wants` `[все]` | доказано | — |
| Пакет целиком или никак | `editing.rs::a_refused_package_leaves_no_trace`, `results.rs::a_refused_package_leaves_nothing_behind` `[все]` | доказано | — |
| Слияние по зависимостям; спор: база, текущее, предложенное; принятое отменяется целиком | `accepting.rs::a_manual_edit_is_never_overwritten`, `accepted_work_is_one_entry_of_history`; `reverting.rs` `[все]` | доказано | — |
| Ветки: создать, сохранить, сравнить, принять по частям, слить; пересечения на ключах, порядке, удалении цели, общей LUT; видео не копируется | `crates/kernel/tests/crossings.rs`, `branch_files.rs`; `crates/document/src/editor/tests/{merging,accepting}.rs`; `tests/variant_files.rs::variants_do_not_copy_the_video` | доказано | — |
| Фоновый результат привязан к входам; устаревший не заменяет свежий; ресурсы освобождаются; названо, что живёт после отключения | `jobs.rs::a_late_result_does_not_overwrite_new_work`, `results.rs::a_result_outlives_its_customer_when_told_so`, `lending.rs::an_abandoned_place_returns_by_itself` `[все]` | доказано | — |
| Ограниченные очереди, приоритет интерактивной работы, версия экспорта; окно и звук не ждут клиента и журнала | `jobs.rs::urgent_work_goes_first_but_background_is_not_starved`; `ports/tests/exports.rs::a_program_exports_one_revision_and_follows_it_to_the_end`; `recorder/tests/disk_trouble.rs` | доказано | — |
| Отдельный бюджет пробы алгоритма или шейдера | пробы эффектов (`media-engine::render::catalog_tests`) `[Н]`, пробы вне кадра у программ — под правом `Engineering` | частично | Своего бюджета, заданного клиентом, нет. Назвать непроверенным |
| Сценарий: человек, A, B, C разом; спор, обрыв при принятии, повтор, сохранение | `crates/kernel/tests/workshop.rs::four_hands_and_three_versions_of_a_film` `[все]`; `tests/serve_workshop.rs` | доказано | — |

## CORE-06: коннекторы и права (раздел 8)

| Обещание | Доказательство | Состояние | Чего не хватает |
| --- | --- | --- | --- |
| Раздел настроек для локальных программ, агентов, веб-ИИ; профили ChatGPT, Claude Web, свой; не выдавать профиль за проверенный | `src/session/door/profiles.rs` («not tested yet»); `src/app/door_tests.rs::a_connection_is_made_by_hand_on_the_page` | доказано | Пометку «not tested yet» проверка не утверждает |
| Локальный адаптер и двусторонний канал для веба; согласование, сессия, выдача, ограничение, отзыв | `crates/channel/tests/{local,guarding}.rs` `[все]`; `client/tests/owning.rs::revoked_rights_cut_the_subscription_and_the_leases_at_once` | доказано | — |
| Веб-клиент: снимок, события, правка, отказ, обрыв и повторный вход | `tests/web_bench.rs::the_web_bench_works_in_a_real_browser` `[Л]` | доказано | Только локально, на GitHub «НЕ ПРОВЕРЕНО» |
| Выбор субъекта: коннектор, клиент, роль, проект, ветка, сессия, срок | `Scope` (ветки, проект, папки, байты, срок); в окне — ступень, права по одному, срок, папки: `door_tests/rights_window.rs::every_right_is_behind_one_click_and_works_at_once` | делается | Право — у коннектора: отдельному клиенту и сессии своих прав нет. Это решение, назвать владельцу. G5 |
| Наблюдение и изменения раздельно (кадры, звук, исходники, диагностика; предложение, ветка, правка, слияние, сохранение, экспорт) | права `Right`; `sight.rs`, `branch_rights.rs` `[все]`; `door_tests/rights_window.rs::every_right_is_behind_one_click_and_works_at_once` | делается | Права чинятся в соседней ветке. `ReadSources` и `RunPrograms` не спрашивает ни одна операция: отдающих исходники и запускающих программы ещё нет. G5 |
| Инженерные и внешние действия, в том числе алгоритмы, бюджеты, приоритеты, пробы шейдеров, плагины | права `Engineering`, `CompileShaders`, `Network`, `RunPrograms` | делается | Переключения алгоритмов, бюджетов и приоритетов программой нет вовсе; плагинов нет. G5 |
| Запрет, подтверждение или разрешение; итог и причина видны | `permissions.rs::the_first_matching_grant_decides_and_says_why` `[все]` | доказано | — |
| Вход выключен до настройки; доверие по подключению, а не по имени | `connections.rs::strangers_stay_outside_until_the_owner_opens_the_door`; `guarding.rs::a_wrong_secret_and_an_unknown_connector_look_the_same` `[все]` | доказано | — |
| Права на подписках, ресурсах, журнале, фоновых результатах; отзыв рвёт всё | `news.rs::rights_are_checked_again_when_events_are_shown`; `ports/tests/diagnostics.rs::records_need_a_deeper_right_than_numbers`; `acting_in_branches.rs::a_render_ends_with_the_right_it_began_with`; `revoking.rs` | делается | Обходы предела после отзыва чинятся в `core-rights`, не влиты. G5 |
| Клиент не повышает себе права | `permissions.rs::a_client_cannot_widen_its_own_rights` `[все]` | доказано | — |
| Секреты не в проекте, журналах и пакетах | `tests/serve.rs::the_secret_leaves_no_trace` | доказано | — |
| Владелец видит клиентов, действия, отказы и отключает сразу | `connections.rs::the_owner_sees_everyone`, `the_owner_shows_a_client_the_door`; страница Connections | доказано | — |

## CORE-07: диагностика и чёрный ящик (раздел 9)

| Обещание | Доказательство | Состояние | Чего не хватает |
| --- | --- | --- | --- |
| Причинная цепочка от просьбы до показа, звука или записи файла, с разветвлениями | `recorder/tests/chain.rs::a_request_leads_to_every_frame_it_made_and_to_the_one_that_was_shown`; `tests/serve_diagnostics.rs::a_chain_leads_from_an_edit_to_every_frame_it_changed`; `media-engine/tests/sound_chain.rs::a_chain_leads_from_an_edit_to_the_sound_card`; `ports/tests/exports.rs::a_chain_leads_from_an_edit_to_the_finished_file` | доказано | Звуковая карта и помощник экспорта в этих проверках подставные |
| Ожидание, работа, GPU различаются; параллельное не складывается; погрешность часов названа | `recorder/tests/control_fault.rs::the_records_point_at_the_real_reason`; `waiting.rs::an_equal_share_is_not_blamed_with_certainty`; `trace/tests/clocks.rs::time_of_an_uncompared_clock_stays_unknown` `[все]` | доказано | — |
| Уровень 1: события | `trace/tests/levels.rs::every_level_writes_its_own_and_everything_simpler_in_its_subsystem_only`, `events_table.rs::every_label_has_its_row_and_every_row_its_label` `[все]`; `media-engine/tests/engine_events.rs::the_engine_tells_what_really_happened` | доказано | — |
| Уровень 2: состояние | `ports/tests/diagnostics.rs::the_engine_tells_its_memory_cache_and_physics` | доказано | — |
| Уровень 3: исполнение, в том числе сообщения драйвера | `crates/gpu/tests/journal.rs` | частично | Сообщения драйвера в журнал не идут (только в терминал при ручной проверке). Назвать непроверенным. G14 |
| Уровень 4: захват | `media-engine/src/render/snaps_tests.rs::every_point_holds_the_numbers_of_its_own_stage`; `ports/tests/captures.rs::a_program_takes_a_frame_from_inside_and_reads_it`; `black_box_tests/captures.rs::a_request_takes_the_still_frame_on_screen` | доказано | Цена на настоящей карте — «делается» |
| Уровень 5: пакет; целостность и читаемость без сессии; названо отсутствующее; экспорт явный | `recorder/tests/package.rs`; `tests/serve_diagnostics.rs::a_report_of_a_service_is_checked_without_the_service` | доказано | — |
| Лёгкий журнал в релизе, уровни и фильтры по подсистемам; выключенная глубокая ничего не выделяет | `recorder/tests/settings.rs::out_of_the_box_events_are_kept_in_memory_and_nowhere_else`; `snaps_tests.rs::without_an_order_nothing_is_taken_and_nothing_is_added` | доказано | — |
| RAM, диск или оба; путь, квота, ротация, срок, сжатие; сохраняются; сброс в UI | `recorder/tests/{quota,settings,kept_on_disk}.rs`; `black_box_tests/page.rs::reset_brings_everything_back_as_it_came` | доказано | — |
| Триггеры и интервалы до и после; закрепить | `recorder/tests/triggers.rs::each_trouble_is_recognised_at_its_own_threshold`, `fragments.rs` `[все]` | доказано | — |
| RAM-only не пишет на диск; объяснено; после обрыва читаются готовые блоки | `memory_only.rs::storage_is_never_even_asked`; `disk_format.rs::a_file_cut_at_any_byte_keeps_every_finished_block` `[все]`; `page.rs::memory_only_says_that_nothing_survives_a_crash` | доказано | — |
| Индикатор, цена, пропуски; медленный или полный диск не держит видео | `disk_trouble.rs::a_stuck_disk_stops_nobody_and_every_skipped_record_is_counted`; `page.rs::deep_recording_is_seen_from_anywhere` | доказано | — |
| Секреты и ввод с клавиатуры не пишутся; содержимое — отдельной галочкой; состав виден до передачи | `ports/tests/diagnostics.rs::typed_text_stays_out_of_the_journal_and_the_report`; `recorder/tests/package.rs::nothing_hidden_leaks_even_by_name`; `black_box_tests/reports.rs::the_person_sees_the_contents_and_ticks_the_personal_himself` | доказано | — |
| Покрыты все подсистемы; запросы по операции, кадру, времени, ветке параллельно монтажу; просмотр в UI | `docs/core/events.md` (сверяет `events_table.rs`); `recorder/tests/query.rs::memory_disk_and_package_answer_the_same`, `an_answer_says_what_it_does_not_know`; `serve_diagnostics.rs::a_chain_leads_from_a_job_to_the_frame_with_its_edit` | доказано | Полнота по подсистемам — только таблица событий |
| Контрольные неисправности: декодер, кеш, ожидание работы, медленный приёмник; без рекурсии; повтор без подробностей | `media-engine/tests/frame_story.rs` `[Н]`, `engine_faults.rs`; `recorder/tests/control_fault.rs`, `triggers.rs::the_recorder_does_not_feed_on_itself` | доказано | Медленный приёмник — только на подставном движке |

## CORE-Audio (раздел 9.1)

| Обещание | Доказательство | Состояние | Чего не хватает |
| --- | --- | --- | --- |
| Один микшер для плеера, службы и экспорта; без GPU-звука карта не нужна | `on_card/tests/montages.rs::the_player_and_the_file_hear_the_same_graph`, `a_montage_without_graphs_never_touches_the_card` `[Н]` | доказано | — |
| Настоящие шейдеры: генератор → обработка → сведение; вход клипа; задержка с памятью; раздельные проходы | `on_card/tests/agreement.rs::the_card_gives_the_same_sound_as_the_processor`, `copies.rs::every_pass_reads_the_very_range_the_previous_one_wrote` `[Н]` | доказано | — |
| Результат в устройство и в файл; общий API и UI, автоматика, undo, сохранение; CPU-эталон; старый звук прежний | `montages.rs`; `agreement.rs::the_card_gives_the_same_sound_as_the_processor`; `src/app/music_handle_tests.rs`; `crates/document/src/editor/tests/music.rs` | доказано | До устройства — подставная карта звука; в кодированный файл графа — только руками (G3) |
| Узел из папки без изменения ядра; проба, ошибки, возврат к рабочей версии | `on_card/tests/folders.rs::a_generator_and_an_effect_from_folders_just_play`, `broken_nodes_are_refused_before_anyone_hears_them`, `a_broken_new_version_leaves_the_previous_one_in_place` `[Н]` | доказано | — |
| Точки расширения будущей DAW записаны | `docs/core/instruments.md`, «Задел под студию»; `crates/document/src/editor/tests/modulators.rs` `[все]` (волна на ручке инструмента переживает файл и двигает значение) | доказано | Пространственный звук — только как «объектный звук» |
| Адрес блока в целых отсчётах, точные отношения к кадрам; дрейф и смена устройства | `sound/tests/promises.rs::notes_and_strikes_land_on_their_samples_at_every_rate`; `sound/src/reference/tests.rs::automation_follows_pictures_of_any_rate`; `playback/sound/tests.rs::a_card_of_another_rate_plays_the_very_same_place` | доказано | Долгий дрейф на настоящем устройстве — «делается» |
| События внутри блока: смещение, порядок, границы, ступень и плавная автоматика | `agreement.rs::an_impulse_lands_on_its_exact_sample`; `sound/src/reference/tests.rs::automation_follows_pictures_of_any_rate` | доказано | — |
| Доли, темп, размер, ноты, выразительность; BPM не сдвигает клип видео | `editor/tests/music.rs::notes_on_the_grid_follow_the_tempo_and_free_ones_do_not` `[все]` | доказано | MIDI — только задел |
| Фаза, голоса, хвосты; seek и loop отбрасывают старое; точный рендер с середины; обратное чтение | `promises.rs::a_start_in_the_middle_sounds_like_the_whole`; `on_card/tests/lateness.rs`, `returning.rs`, `montages.rs` `[Н]` | доказано | — |
| Удар физики — одно событие со своим временем и ID; огибающая и спектр с отметкой интервала | `crates/engine/src/music_tests.rs::a_fallen_body_is_heard_once_and_at_its_own_sample`; `ports/tests/hearing.rs::a_collision_is_told_by_the_very_sample_it_sounds_on`, `a_piece_of_sound_is_measured_as_it_lies_in_the_file` | доказано | — |
| Петля «звук → физика → звук» имеет задержку или предрасчёт | такой связи в редакторе нет | нет | Такой связи нет, и условие для будущей («задержка или предрасчёт») в `docs/core` не записано. Назвать. G14 |
| Колбэк не ждёт, не выделяет, не освобождает; планы освобождают вне него | `playback/sound/tests/guard.rs::the_card_never_touches_memory_and_never_waits_for_the_player`, `lock_free.rs` | доказано | — |
| Живой ввод: короткий путь с измеренной задержкой | `media-engine/src/recording`: задержку, которую называет устройство, вычитают, и дубль встаёт на своё место — `recording/tests/mod.rs::the_delay_of_the_microphone_is_taken_off_the_start_of_the_take` (устройство подставное, вызов тот же, что у настоящего) | частично | Сквозную задержку живым микрофоном не мерили; MIDI нет. G9 |
| Монтаж: ограниченный запас, задержка реакции показана, очередь короче при правке | `lateness.rs`, `chasing.rs` (запас ограничен); `sound_proof/tests.rs::an_edit_is_heard_after_the_stock_runs_out` | частично | Задержку реакции на команду меряет `sound_proof`, человеку она не показывается. G9 |
| Тяжёлый инструмент: общая отправка; при нехватке предлагать заморозку | `on_card/tests/convoys.rs` `[Н]` | частично | Заморозки и предложения нет. Назвать непроверенным. G14 |
| Экспорт крупными блоками, без тишины вместо звука; прогрев и хвост | `lateness.rs::a_file_never_gets_a_hole_instead_of_a_late_block` | доказано | — |
| Опоздание и потеря карты: без ожиданий и повтора старого, запись о выпадении | `lateness.rs::without_a_reference_a_late_block_fades_and_is_counted`, `a_lost_card_does_not_stop_the_sound` `[Н]`; `media-engine/tests/sound_story.rs` | доказано | — |
| Zero-copy внутри группы узлов | `copies.rs::three_passes_hand_the_sound_over_without_a_copy`, `an_extra_copy_does_not_go_unnoticed` `[Н]`; `crates/gpu/tests/sound.rs` | доказано | — |
| Вход и выход группы: копии сосчитаны, невидимое названо неизвестным | `playback/sound/tests/hauling.rs::every_sample_is_hauled_twice`; `ports/tests/hearing.rs::the_route_shows_the_very_buffers_of_the_card`; `sound_proof/tests.rs::an_edit_is_heard_after_the_stock_runs_out` (задержка сервера названа неизвестной) | ждёт замера | Байты и конверсии настоящего тракта — таблицей из прогона `sound_proof --real-card`. G9 |
| Кольцо слотов; читаемый слот не переписывают; наблюдатель не держит кольцо | `returning.rs::a_snapshot_in_use_is_not_overwritten`; `media-engine/tests/sound_journal.rs` | доказано | — |
| Сравнить общие буферы и отдельный выход на APU; на дискретной карте держать состояние на ней | — | нельзя проверить здесь | Дискретной карты нет; сравнение на APU не записано. G9 |
| float32, раскладки, ресэмплинг, каналы, внутренняя шина без среза | `playback/sound/tests.rs::a_card_of_another_rate_plays_the_very_same_place`, `surround_and_mono_cards_get_both_channels`; `promises.rs::every_layout_is_played_or_refused`; `media-engine/src/audio/tests.rs::the_bus_keeps_what_rises_above_full_scale` | доказано | — |
| Описание узла: ID, версия, порты, частоты, каналы, блок, точность, задержка, упреждение, хвост, тишина, CPU/GPU, офлайн | `crates/sound/src/node`; `node/tests.rs::a_node_cannot_ask_for_another_precision_or_for_live_only` | частично | Полей «точность» и «офлайн» в описании нет: выбора точности у узла нет, поле ничего бы не меняло (всё считается в `f32`); файл и прослушивание идут одним графом, так что и про офлайн выбирать нечего. Описание с такими полями отвергается — так записано в `node/mod.rs`. Отдельной проверки, что каждый узел каталога попал в файл, нет |
| Полифония, шины, посылы, sidechain, компенсация задержки; мгновенные циклы отклоняются | `promises.rs::sends_groups_and_a_sidechain_meet_on_the_same_sample`; `sound/src/graph/tests.rs::an_instant_circle_is_refused_with_its_path` | доказано | Сэмплер и пространственный звук — только задел |
| Проба и подмена узла вне звука; сбой сохраняет прежний; чужие буферы и NaN не проходят | `folders.rs::a_broken_new_version_leaves_the_previous_one_in_place`, `a_node_cannot_hear_beyond_its_own_input`, `broken_nodes_are_refused_before_anyone_hears_them` `[Н]` | доказано | — |
| Доказательства 1–3: эталон против GPU и файла, частоты и блоки, трасса копий | `agreement.rs::the_card_gives_the_same_sound_as_the_processor`, `montages.rs::the_player_and_the_file_hear_the_same_graph`, `copies.rs::three_passes_hand_the_sound_over_without_a_copy` `[Н]` | доказано | Таблица с допусками в документации не опубликована. G9 |
| Доказательство 4: CPU против GPU под нагрузкой 4K, физики, экспорта; p50/p95/p99, выпадения, дрейф | `sound_proof`: сцены с 4K, физикой, нейросетью и экспортом; что он видит беду — `sound_proof/tests.rs::a_block_made_late_on_purpose_is_seen`, `a_drift_made_on_purpose_is_seen` | ждёт замера | Прогон на настоящей карте: p50/p95/p99, выпадения, дрейф. G8 |
| Доказательство 5: задержка GPU, переполнение наблюдателя, неверный шейдер, seek в полёте; проект без GPU-звука на переносимом пути | `lateness.rs`, `folders.rs`, `sound_journal.rs` | частично | Микшер проекта вне Linux не собирается: «переносимый путь» — только крейт `sound` |
| Доказательство 6: удар, звук и GPU-эффект в 4.11; момент и буферы через API; сверка с экспортом | чтения `sound.events`, `sound.route` | нет | Делается самой сценой |

## CORE-08: исполняемые гарантии (раздел 10)

| Обещание | Доказательство | Состояние | Чего не хватает |
| --- | --- | --- | --- |
| Одна локальная команда — тот же набор, что CI | `cargo xtask check`; правило `mandatory` | доказано | `[Р]` не запускает никто. G3 |
| Живое окно, платформенные и аппаратные проверки — отдельными заданиями с результатами | `cargo xtask check --card` пишет `target/card/report-*.txt`; живое окно — журнал `plan.md` | частично | Итоги не хранятся в репозитории: `target/` чистят. G2 |
| Пропущенная проверка не считается пройденной | задание `required` краснеет на пропуске; прогон называет «НЕ ПРОВЕРЕНО» по списку и по словам самих проверок (`xtask/src/suites.rs::a_test_with_nothing_to_check_with_is_heard`) и число выключенных (`switched_off_checks_are_counted_in_the_verdict`) | доказано | — |
| Обязательный статус перед слиянием | задание `required` | частично | Ветка `main` не защищена; об этом сказано в `checks.md` |
| Границы зависимостей и видимость | правила `direction`, `extern`, `crate`, `bypass` | доказано | — |
| Полнота входов и выходов | `cargo xtask language` (`language.json`, `protocol.json`, `program.json`); `src/session/tests.rs::everything_outside_the_document_is_in_the_guide`; стенд равенства | доказано | — |
| Равенство UI, API, службы без окна и сервиса: документ, история, события, кадр, звук, экспорт | `src/app/equivalence_tests` (четыре дороги, допуски нулевые), `process.rs`, `roads/` (каждое имя: ядро, служба рядом, отдельный процесс) | частично | С рукой до конца 66 из 308. Файл экспорта сравнивает `films.rs::one_work_is_the_same_film_by_every_way`: нужен кодер видеокарты. G6, G3 |
| Регрессия UX: переименование, перенос, другой язык | `equivalence_tests/ux.rs::a_renamed_button_does_not_break_the_program`; сторожа в `tests/architecture/mandatory.rs` | доказано | Перевода интерфейса нет, «другой язык» — другие подписи |
| Сценарии и SDK | `tests/guide.rs::every_conversation_of_the_guide_is_true`; `serve_sdk.rs::an_outside_program_opens_reads_edits_and_sees_the_frame`; `client/tests/examples.rs::the_minimal_client_edits_hears_and_undoes` | доказано | — |
| История и хранение | `project_file/tests/old_files.rs::files_of_former_versions_open_look_the_same_and_survive_saving`; `tests/one_writer.rs`, `variant_files.rs`; `door_tests/shelves.rs::an_unfinished_gesture_never_reaches_a_shelf`; `ports/tests/exports.rs::what_is_in_hand_reaches_neither_the_file_nor_another_program` | доказано | — |
| Конкурентная работа | `kernel/tests/crowd.rs::a_crowd_leaves_exactly_what_was_promised`, `load.rs::everything_adds_up_after_a_storm`, `model.rs::every_event_is_accounted_for`, `workshop.rs::four_hands_and_three_versions_of_a_film` `[все]` | доказано | — |
| Права не обходятся | `branch_veils.rs`, `sight.rs`, `news.rs`, `revoking.rs` | делается | Обходы предела чинятся в `core-rights`. G5 |
| Flight Recorder | `recorder/tests/memory_only.rs::storage_is_never_even_asked`, `disk_trouble.rs::a_stuck_disk_stops_nobody_and_every_skipped_record_is_counted`, `package.rs::nothing_hidden_leaks_even_by_name` `[все]` | доказано | — |
| Звук и GPU | см. CORE-Audio | частично | Настоящий экспорт — только `check --card`, задержка — замеры. G3, G8, G9 |
| Мультиплатформа | `portable`, `mobile-deps` | частично | G2 |
| Производительность: кадр, отклик, память, копии, проходы, пересчёты | счётчики копий и проходов (`ports/tests/measures.rs::asking_for_the_path_again_draws_nothing`, `copies.rs`); `tools/budgets` (`docs/core/budgets.md`) | ждёт замера | Ни один бюджет кадра не роняет прогон; числа не сняты. G8 |
| Проверка проверок: убрать команду, поле, событие, добавить обход и запретную зависимость | `cargo xtask selftest` (`xtask/src/mutants.rs`, `selftest.rs`): убирают команду, поле протокола и ответа программы, событие, чтение программы; добавляют обход и запрещённую зависимость | доказано | — |
| Переставить или переименовать элемент — клиент зелёный | `equivalence_tests/ux.rs::renamed_menu_rows_do_not_break_the_program`, `a_renamed_button_does_not_break_the_program` | доказано | — |
| Сравнение: настоящие щелчки против клиента, копии проекта, допуски заранее | `equivalence_tests/compare_tests.rs::a_spoiled_result_turns_red`, `numbers_are_bound_to_the_real_senders`; стенд `equivalence_tests/stand.rs` | доказано | Щелчки — в окне тестов, не в окне системы |

## Бюджеты (раздел 10)

| Режим и цель | Доказательство | Состояние | Чего не хватает |
| --- | --- | --- | --- |
| Глубокая диагностика выключена: нет readback и выделений | `snaps_tests.rs::without_an_order_nothing_is_taken_and_nothing_is_added`; `recorder/tests/triggers.rs::nobody_interested_means_no_work` | доказано | — |
| Лёгкий журнал ≤ 1 % | `examples/journal_cost`, `tools/budgets` (часть `observing`); числа в `events.md` — с программной карты | ждёт замера | G8 |
| Телеметрия ≤ 1 %, совместный режим отдельно | то же | ждёт замера | G8 |
| Локальный API без IPC, сериализации, копии и ожидания общей блокировки | `local_path.rs::a_window_edit_does_not_copy_the_project` и проверка при сборке (команды и проект не сериализуются); `lock_memory.rs::the_weight_of_an_edit_never_goes_under_the_lock` `[все]` | ждёт замера | Сколько держат замок сессии — числом из `lock_cost` |
| Неактивный удалённый адаптер: без опроса и нагрузки | `crates/channel/tests/idle.rs::an_idle_door_neither_polls_nor_spends_the_processor` (только Linux) | доказано | MCP нет |
| Глубокий захват: стоимость видна, бюджет, остановка | `page.rs::deep_recording_is_seen_from_anywhere`, `numbers_reach_the_recorder_and_stop_at_their_limits` | ждёт замера | Цена на настоящей карте — строка `capture` у `journal_cost`. G8 |
| До и после на 780M: p50/p95/p99, память, копии, экспорт; шесть сцен | `tools/budgets` (`docs/core/budgets.md`): прежняя сборка `dc0ddbf4` против нынешней; 1080p, 4K, цвет, физика, 3000 клипов, клиенты | ждёт замера | Числа не сняты; скраббинг и экспорт (`--with-export`) входят. G8 |

## CORE-09: условия допуска (раздел 12)

| Условие | Состояние | Чего не хватает |
| --- | --- | --- |
| Полное покрытие нынешнего редактора | частично | G1, G6 |
| Нет обходов | нет | G1 |
| SDK без UI и с сервисом | частично | Экспорт и ход — только `check --card`. G3 |
| Работающий веб-канал | доказано | Проверка в браузере — только локально |
| Настройки и отзыв прав | делается | G5 |
| Совместные правки и ветки | доказано | — |
| Пять уровней записи | частично | Сообщения драйвера не пишутся, G14 |
| Проверенные бюджеты | ждёт замера | G8 |
| Действующие архитектурные проверки | доказано | Только локально: на GitHub этот код не шёл, G2 |
| CORE-Audio: сравнение с эталоном, трасса копий, задержка, отказы | ждёт замера | G8, G9 |
| Непроверенное перечислено отдельно | частично | эта таблица, [пробелы](#пробелы) и [то, что не доказать на этой машине](#не-доказать-на-этой-машине) |

## Пробелы

Сверху — самые опасные. **Блок** — без закрытия сцену начинать нельзя; **назвать** — можно записать в «непроверенное».
Номера прежние; G4, G12, G13 и G15 закрыты проверками и из списка убраны.

| № | Пробел | Сцене | Самый дешёвый способ закрыть |
| --- | --- | --- | --- |
| G1 | Обходы не ноль: 6 строк `service` и 1 `extern` в исключениях; в матрице обходов нет. `motion.record.take`, `project.script.build`, `jobs.measurements.save` программе не открыты | Блок | Довести идущие службы; трём оставшимся назначить исполнителя или записать решение владельца, почему это не обход |
| G2 | Код не отправлен на GitHub; полного прогона на Radeon для нынешней вершины в журнале нет | Блок | После слияний: `cargo xtask check`, `cargo xtask check --card`, отправить `main`, дождаться `required`, записать номер прогона |
| G3 | Настоящий экспорт по общему входу идёт только по `check --card` на этой машине; сравнение готового файла с превью (`tests/same_picture`) на настоящем кодере ещё не запускалось | Блок | `check --card` перед сценой, итог — в `plan.md`; в нём же `tests/same_picture` (кодирует отдельный процесс-помощник) |
| G5 | Права: два обхода предела после отзыва; своих прав у отдельного клиента и сессии нет | Блок | Обходы чинятся. Права клиента и сессии — записать как решение, а не пробел |
| G6 | Рука в окне и программа сравнены до конца (документ, история, кадр, звук) для 66 из 308 имён; остальные 242 названы в `uncovered.txt`: в окне их держит обход управлений, без окна — три дороги | Блок для служб, остальное назвать | По намерению на каждую перенесённую службу; командам документа — указывать «та же дорога, что» с проверкой дороги |
| G8 | Бюджеты не измерены; цена захвата на настоящей карте неизвестна; нагрузка звука, p95/p99, дрейф | Блок | [Замеры](#что-закроют-замеры) на спокойной машине, числа в документ |
| G9 | Нет опубликованной таблицы доказательств звука: задержка от команды до выхода, трасса байтов на настоящем тракте, что неизвестно о драйвере | Блок | Прогон `sound_proof --real-card`, таблица в `docs/core` |
| G10 | 67 строк `видеоблок` на GitHub не идут: зелёный CI ничего не говорит о видео | Назвать | Локальный прогон (G2) и живое окно; записать это в отчёт сцены |
| G11 | Служба и движок только под Linux; реальных запусков на других системах нет | Назвать | Строка в отчёте: что собрано, что запускали |
| G14 | Не сделано из обещанного: сообщения драйвера не в журнале; нет предложения заморозки; условие для петли «звук → физика» не записано; точность и доступность офлайн у узла звука не поля, а общее правило | Назвать | Записать в отчёт и `backlog.md` |

## Что закроют замеры

Снимать на спокойной машине, в релизной сборке. Видеокарту и звук человека эти команды занимают настоящие.

| Строки таблицы | Команды |
| --- | --- |
| «До и после на 780M», «Производительность», «Проверенные бюджеты», «Лёгкий журнал», «Телеметрия» | `tools/budgets/build.sh before ~/budgets/before`, `tools/budgets/build.sh after ~/budgets/after`, `python3 tools/budgets --before ~/budgets/before --after ~/budgets/after --self-check`, затем то же с `--with-export` вместо `--self-check`; живое окно — `python3 tools/budgets --watch "$(pgrep -n -x fasticreator)" --name "после: 4K играет" --seconds 60 --notebook ~/budgets/live.jsonl` |
| «Глубокий захват: стоимость» (строка `capture`), «Лёгкий журнал», «Телеметрия» | `cargo run --release -p media-engine --example journal_cost` |
| «Локальный API» (сколько держат замок) | `cargo run --release -p kernel --example lock_cost`, `cargo run --release -p kernel --example variant_cost` |
| «Доказательство 4», «Вход и выход группы», «CORE-Audio» | `cargo run --release -p engine --example sound_proof -- --real-card --seconds 600`, то же с `--with-export` |

## Не доказать на этой машине

Это нужно сделать руками или там, где есть чего нет здесь.

1. **Mac и Windows.** Проверяются только сборки и переносимые части. Саму программу там никто не запускал; службы и движка там
   пока нет вовсе.
2. **Телефоны и планшеты.** Только проверка, что код собирается под них.
3. **Отдельная (дискретная) видеокарта.** Есть только встроенная в процессор: как поведёт себя память на отдельной карте,
   неизвестно.
4. **Настоящий сетевой диск.** Зависший или пропавший диск проверки изображают сами; на настоящем сетевом не пробовали.
5. **Выключение питания.** Обрыв программы и недописанный файл проверяются, настоящий обрыв питания — нет.
6. **Живой микрофон.** Запись проверена на подставном. Задержку от голоса до дубля и выдернутый микрофон надо пробовать вживую.
7. **Что слышно из колонок.** Задержку после звукового сервера и самих колонок программа не знает и пишет «неизвестно».
