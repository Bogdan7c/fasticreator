# События журнала

Всё, что программа пишет в общий журнал (`crates/trace`): что случилось, с кем и из-за чего. Читает его чёрный ящик
(`crates/recorder`), а почему кадр опоздал, отвечает `Story::explain`.

Таблицу сверяет с кодом `crates/trace/tests/events_table.rs`: новая метка без строки здесь или строка без метки — ошибка.
Единицы, вид записи и номера сверяются ещё раз на настоящих записях: `crates/gpu/tests/journal.rs` и
`crates/media-engine/tests/frame_story.rs`.

## Как читать

- **Уровень** — с какого уровня подсистемы событие пишется. `events` — по одному на событие жизни, включён всегда. `telemetry` — длительности
  и счётчики. `frame_snapshot` — подробности внутри кадра. `trace` — то, что само может помешать тому, что меряет.
- **Вид** — событие, отрезок (начало и конец) или счётчик.
- **О чём** и **Из-за чего** — номера. Прочерк — номера нет, а не «неизвестно»: неизвестный номер просто не записан.
- Названий, путей и текста в записях нет: только номера и коды. Номер прохода расшифровывает `gpu::journal::pass_names`, и это уже
  содержимое проекта: имя могло достаться от файла человека. Отдавать его можно только вместе с правом на содержимое.

## Как номера связаны

```text
операция, версия ─► план ─► кадр ─► работа кадра ─► отправка (видеокарта, полоса, счёт) ─► готов ─► окно
                                        └► часть работы ─► её части
```

- Номера едут с кадром: `trace::FrameTrace`. Причины плана приходят снаружи вместе с монтажом: `Programme::planned`. Не пришли — план
  есть, а причина неизвестна.
- Части работы пишут о её номере `job`, а целое называет этот номер причиной. Поэтому время части не засчитывается целому.
- Чьё-то отсутствие видно, только когда оно кончилось: окно не приходило за кадром, поток не рисовал или не сводил. О нём пишут задним
  числом и только если оно кому-то помешало, а пропавшие кадры и тишина называют его причиной.
- Кадр монтажа доезжает до окна в `gpu::WindowFrame::carry`. «Показан» не говорит никто: Vulkan знает только, что очередь показа кадр
  приняла и прошла.
- Проходы лежат на часах видеокарты (`card.clock`). Рядом сверки с часами процессора и их погрешность; после прыжка — новые часы.

## Кадр

| Метка | Уровень | Вид | Числа | О чём | Из-за чего | Что значит |
| --- | --- | --- | --- | --- | --- | --- |
| `playback.plan` | events | событие | — | plan | operation, revision, plan, job, event | Проигрыватель принял новую версию монтажа |
| `playback.frame.ordered` | events | событие | at: ticks, purpose: code | frame | plan | Кадр заказан |
| `playback.frame.handed` | events | событие | behind: ns | frame | submission, job | Окно забрало кадр. `behind` — на сколько позже его мгновения; у кадра паузы и у первого кадра, пока звук ещё не дошёл до динамика, числа нет. Если окно приходило редко, названо и его отсутствие |
| `playback.frame.late` | events | событие | late_by: ns, error: ns | frame | submission | Видеокарта дорисовала кадр позже мгновения, в которое его должны были увидеть |
| `playback.frame.skipped` | events | событие | frames: count, at: ticks, why: code | frame | frame, job | Кадры, которых человек не увидел, по записи на каждую причину. О чём — сам пропавший, если его успели нарисовать, иначе первый нарисованный после них. Причина — кадр, который рисовали в их время, или тот, кого не было на месте |
| `playback.frame.failed` | events | событие | code: code | frame | — | Кадр не нарисован: отказ видеокарты |
| `playback.frame.unused` | telemetry | событие | — | frame | — | Нарисован зря: прыгнули, остановились или изменили монтаж |
| `playback.frame.prepare` | telemetry | отрезок | — | frame, job | job | Вся работа процессора над кадром |
| `playback.frame.clip` | frame_snapshot | отрезок | clip: count | job | job | Один клип внутри неё |
| `playback.frame.ready` | telemetry | событие | error: ns | frame | submission | Видеокарта закончила кадр. Время — её, `error` — насколько оно неточно |
| `playback.window_away` | telemetry | отрезок | — | job | — | Готовый кадр уже пора было показать, а окно за ним не приходило. Пишется, если это длилось не меньше кадра |
| `playback.thread_away` | telemetry | отрезок | — | job | job | Поток картинки занимался не кадрами, хотя место впрок было: ждал замка, открывал файлы или ему не дали процессор. Пишется, если из-за этого пропали кадры. Причина — работа, за которой его видели последней: по ней находится то, что держало поток, например чтение отметок времени |
| `playback.ready_frames` | telemetry | счётчик | frames: count | — | — | Сколько кадров нарисовано впрок |
| `synchronization.drift` | events | событие | by: ns | frame | job | Картинка отстала от звука не меньше чем на кадр. Причина названа, если не приходило окно |
| `synchronization.clock_jumped` | events | событие | by: ns | — | — | Часы звука переставлены разом. Больше нуля — время отступило |

## Файлы и кеши

| Метка | Уровень | Вид | Числа | О чём | Из-за чего | Что значит |
| --- | --- | --- | --- | --- | --- | --- |
| `decoding.open` | telemetry | отрезок | clip: count | job | job | Файл открывают прямо в кадре |
| `decoding.open_ahead` | telemetry | отрезок | clip: count | job | plan | Файл открывают впрок, в своём потоке |
| `decoding.wait_open` | telemetry | отрезок | clip: count | job | job | Кадр ждёт файла, который ещё открывается |
| `decoding.read` | telemetry | отрезок | clip: count, path: code, decoded: count | job | job | Чтение и декодирование до нужного кадра |
| `decoding.import` | telemetry | отрезок | clip: count | job | job | Кадр декодера становится текстурами |
| `decoding.on_processor` | events | событие | clip: count | job | frame | Запасной путь: файл декодирует процессор. Один раз на открытый файл |
| `cache.looked` | telemetry | счётчик | cache: code, hits: count, misses: count | job | — | Обращения к кешу за один кадр |

## Видеокарта и память

| Метка | Уровень | Вид | Числа | О чём | Из-за чего | Что значит |
| --- | --- | --- | --- | --- | --- | --- |
| `card.submit` | telemetry | отрезок | lane: code, in_flight: count | submission, job | frame | Процессор отдаёт запись драйверу. `in_flight` — сколько их в полосе вместе с ней |
| `card.queued` | telemetry | отрезок | lane: code | submission | submission | Отправка принята, а видеокарта занята. Причины — кто стоял впереди |
| `card.pass` | telemetry | отрезок | place: count, pass: code | submission | — | Один проход на часах видеокарты |
| `card.sound_pass` | trace | отрезок | place: count, pass: code | submission | — | То же для звука: чтение отметок может задержать его поток |
| `card.unnamed` | telemetry | отрезок | — | submission | — | Работа без подписи: до первого прохода отправки, между ними или после последнего. Короче двадцатой доли отправки не пишется |
| `card.finished` | telemetry | событие | known_by: code | submission | — | Отправка закончена целиком, вместе с работой без подписи |
| `card.unmeasured` | telemetry | событие | passes: count | submission | — | Проходы, время которых узнать не удалось: их не закончили или в отправке их больше 256. Само время видно в `card.unnamed` |
| `card.wait` | telemetry | отрезок | lane: code, answer: code | job | submission | Процессор стоит и ждёт видеокарту |
| `card.read_marks` | telemetry | отрезок | — | job | submission | Чтение отметок времени. Причина есть, если драйвер заставил в нём ждать |
| `card.copied` | telemetry | счётчик | to_card: bytes, from_card: bytes, within_card: bytes, copies: count | submission | — | Что перевезла отправка |
| `card.pipeline` | telemetry | отрезок | pass: code | job | — | Драйвер собирает шейдер. Без номера работы — в стороне, кадр не ждёт |
| `card.refused` | events | событие | fault: code, lane: code | — | frame, job | Отправка или шейдер не приняты |
| `card.lost` | events | событие | — | — | frame, job | Видеокарта пропала. Один раз |
| `card.window_wait` | telemetry | отрезок | answer: code | — | — | Окно ждёт свободную картинку у системы показа |
| `card.present.sent` | events | событие | — | frame | submission | Окно с этим кадром отдано видеокарте |
| `card.present.accepted` | events | событие | — | frame | — | Очередь показа приняла кадр: на экране его ещё не было |
| `card.present.refused` | events | событие | answer: code | frame | — | Очередь показа отказалась: на экран не попадёт |
| `card.present.passed` | events | событие | — | frame | — | Система показа прошла кадр. Увидел ли его человек, она не говорит |
| `card.present.dropped` | events | событие | — | frame | — | Система показа выбросила принятый кадр |
| `card.present.unknown` | events | событие | — | frame | — | Судьбу принятого кадра узнать нельзя |
| `memory.exhausted` | events | событие | purpose: code, wanted: bytes, taken: bytes | — | — | Видеопамяти не хватило и после того, как запасы подвинулись |
| `memory.evicted` | telemetry | событие | wanted: bytes, released: bytes | — | — | Запасы уступили место живой работе |

## Звук

| Метка | Уровень | Вид | Числа | О чём | Из-за чего | Что значит |
| --- | --- | --- | --- | --- | --- | --- |
| `sound.block` | telemetry | отрезок | buffered: audio_frames | job | job | Один кусок сведения. `buffered` — сколько ещё было у карты |
| `sound.clip` | telemetry | отрезок | clip: count | job | job | Звук одного клипа внутри куска: чтение, скорость, эффекты, громкость. У клипа с графом отрезков бывает два: вход графу подают раньше, чем клип сводят |
| `sound.late` | events | событие | took: ns, lasts: ns | — | event | Кусок готовился дольше, чем звучит |
| `sound.thread_away` | telemetry | отрезок | — | job | — | Поток звука не сводил: спал между досыпаниями, ждал замка, открывал карту или ему не дали процессор. Пишется, если карта за это время осталась без звука |
| `sound.starved` | events | событие | frames: audio_frames, times: count | — | event, job | Карта просила звук, а его не было. Причины — всё, чем поток звука был занят с прошлого куска: время без сведения и сам кусок. Кто из них дольше, тот и виноват |
| `sound.xrun` | events | событие | times: count | — | — | О пропуске сообщила сама карта |
| `sound.card.opened` | events | событие | rate: hertz | — | — | Звуковая карта открыта |
| `sound.card.lost` | events | событие | why: code | — | — | Звука не будет, пока карту не откроют снова |
| `sound.card.returned` | events | событие | — | — | — | Пропавшая посреди игры карта снова играет |
| `sound.card.rerouted` | events | событие | times: count | — | — | Система увела звук на другое устройство |
| `sound.card.realtime_denied` | events | событие | — | — | — | Поток карты остался без старшинства: пропуски вероятнее |
| `sound.graph.block` | telemetry | событие | first_frame: audio_frames, waited: ns | job | submission | Видеокарта отдала блок графа |
| `sound.graph.departed` | telemetry | событие | blocks: count | submission, job | — | Общая отправка блоков всех графов ушла к видеокарте |
| `sound.graph.late` | events | событие | first_frame: audio_frames, frames: audio_frames | job | submission | Не отдала к сроку |
| `sound.graph.covered` | events | событие | first_frame: audio_frames, frames: audio_frames | job | submission | Блок посчитал процессорный эталон |
| `sound.graph.missed` | events | событие | first_frame: audio_frames, frames: audio_frames | job | submission | Прозвучало по аварийной политике |
| `sound.graph.card_failed` | events | событие | — | — | — | Граф больше не зовёт видеокарту |
| `sound.graph.card_returned` | events | событие | — | — | — | Видеокарта вернулась в граф |
| `sound.graph.too_loud` | events | событие | first_frame: audio_frames, samples: count | — | — | Отсчёты прижаты к пределу громкости |

## Экспорт

| Метка | Уровень | Вид | Числа | О чём | Из-за чего | Что значит |
| --- | --- | --- | --- | --- | --- | --- |
| `export.started` | events | событие | frames: count | job | operation, revision, plan, job, event | Начат. `frames` — сколько кадров будет в файле |
| `export.finished` | events | событие | frames: count | job | — | Файл готов и лежит под своим именем |
| `export.cancelled` | events | событие | frames: count | job | — | Остановил человек: это не сбой |
| `export.failed` | events | событие | frames: count, code: code | job | — | Сорван. `frames` — сколько кадров успели записать |
| `export.frame` | telemetry | отрезок | index: count | frame, job | job | Один кадр файла: собран, закодирован, сведён его звук |
| `export.encode` | telemetry | отрезок | — | job | job | Кадр принимает кодер |
| `export.sound` | telemetry | отрезок | — | job | job | Звук этого кадра: сведение клипов внутри него названо отдельно |

## Клиенты и работы

Пишет ядро (`crates/kernel/src/record.rs`).

| Метка | Уровень | Вид | Числа | О чём | Из-за чего | Что значит |
| --- | --- | --- | --- | --- | --- | --- |
| `clients.joined` | events | событие | client: count, connection: count | — | — | Клиент подключился |
| `clients.left` | events | событие | client: count | — | — | Отключился |
| `clients.forgotten` | events | событие | client: count | — | — | Его больше не ждут |
| `clients.rights_changed` | events | событие | client: count | — | — | Права изменились |
| `clients.asked` | events | событие | client: count, question: count | — | — | Клиент спросил человека |
| `clients.answered` | events | событие | client: count, question: count, allowed: code | — | — | Человек ответил |
| `clients.answer_ended` | events | событие | client: count, question: count | — | — | Разрешение закончилось |
| `clients.refused` | events | событие | client: count, code: code | — | operation | Ядро отказало |
| `clients.events_lost` | events | событие | client: count, lost: count, resume_after: count | — | — | Клиент не успевал читать |
| `clients.leased` | telemetry | событие | client: count, resource: count, bytes: bytes | — | — | Клиенту выдан тяжёлый результат |
| `clients.lease_ended` | telemetry | событие | resource: count, why: code | — | — | Он возвращён |
| `commands.applied` | events | событие | client: count | revision | operation | Правка клиента вышла новой версией документа |
| `commands.undone` | events | событие | client: count | revision | operation | Клиент отменил или вернул своё: это тоже новая версия |
| `commands.crashed` | events | событие | — | — | — | Чужой код упал рядом с документом: подготовка правки, порт программы, расчёт службы |
| `session.damaged` | events | событие | — | — | — | Само ядро упало под замком: править больше нельзя, читать и сохранять можно |
| `project.opened` | events | событие | — | revision | — | Открыт другой проект; версия — его первая |
| `commands.acted` | events | событие | client: count | operation | — | Клиент сделал что-то вне документа: сохранил, вывел, открыл |
| `project.saved` | events | событие | — | revision | operation | Эта версия лежит в файле. Причины нет, если сохранила сама программа |
| `commands.repeated` | events | событие | client: count | operation | — | Команда пришла второй раз и второй раз не выполнялась |
| `jobs.changed` | telemetry | событие | state: code, event: count | job | operation, job | Состояние работы изменилось |
| `jobs.over` | events | событие | state: code, event: count, ran_ms: count, memory: bytes | job | operation, job | Работа закончилась |
| `jobs.result_dropped` | events | событие | settled: code | job | — | Результат пришёл, а он уже не нужен |

## Потоки и часы

Под этими именами в записях видны их хозяева. Сами по себе событиями не бывают.

| Имя | Кто это |
| --- | --- |
| `playback.picture_thread` | Поток картинки проигрывателя |
| `sound.thread` | Поток звука: сводит и досыпает карту |
| `decoding.opening_thread` | Открывает файлы впрок |
| `recorder.collector` | Собирает записи для чёрного ящика |
| `recorder.disk` | Пишет их на диск |
| `card.clock` | Часы видеокарты |

## Коды

Числа не переставляют: по ним читают и старые записи.

| Где | Значения |
| --- | --- |
| `lane` | 1 кадр, 2 фон, 3 звук |
| `fault` | 1 видеокарта не подходит, 2 пропала, 3 не хватило памяти, 4 не ответила в срок, 5 шейдер, 6 другое |
| `purpose` у памяти | 0 ещё не названо, 1 холсты, 2 картинки, 3 исходники, 4 таблицы, 5 интерфейс, 6 перевозка, 7 веса нейросетей, 8 их работа, 9 симуляции, 10 звук, 11 декодеры |
| `purpose` у кадра | 1 игра, 2 пауза, 3 уточнение паузы |
| `known_by` | 1 сказали часы видеокарты, 2 заметил процессор — на самом деле раньше |
| `answer` у `card.wait` | 1 готово, 2 срок вышел, 3 отказ |
| `answer` у `card.window_wait` | 1 картинка есть, 2 окно пустое, 3 срок вышел, 4 окно изменилось, 5 поверхность пропала, 6 отказ |
| `answer` у `card.present.refused` | 1 окно изменилось, 2 поверхность пропала |
| `why` у `playback.frame.skipped` | 1 не успели нарисовать, 2 нарисован, но окно пришло слишком поздно, 3 не рисовали: готовые кадры ждали окна, 4 не рисовали: поток картинки был занят другим, 5 часы звука ушли вперёд разом |
| `path` | 1 видеокарта, 2 процессор |
| `cache` | 1 кадр файла, 2 титр, 3 маска, 4 готовая склейка дорожек |
| `why` у `sound.card.lost` | 1 сообщила об ошибке, 2 замолчала, 3 не открылась, 4 не вышло свести звук |
| `why` у `clients.lease_ended` | 1 вернул, 2 вышел срок, 3 клиент ушёл, 4 отняли право, 5 открыли другой проект |
| `code` у кадра и экспорта | 1 нет файла, 2 не открылся, 3 нет дорожки, 4 чтение, 5 фильтр, 6 кодер, 7 запись файла, 8 звуковая карта, 9 микрофон, 10 негодная просьба, 11 не за что зацепиться, 12 поверхность меняется, 13 остановлено, 14 нейросеть; от 101 — отказ видеокарты: 100 и `fault` |
| `state` | 1 в очереди, 2 идёт, 3 на паузе, 4 останавливается, 5 готова, 6 устарела, 7 сбой, 8 отменена |

## Цена

`cargo run --release -p media-engine --example journal_cost`: монтаж играет без остановки, а уровень меняется по кругу. Меряется
время процессора у потоков картинки и звука. 27.12.2026, видеокарту изображал процессор, кадр 33,3 мс, восемь голосов:

| Уровень | Записей на кадр | Картинка, прибавка на кадр | Звук, прибавка на кадр |
| --- | --- | --- | --- |
| `off` | 0 | разницы с программой без журнала не видно | то же |
| `events` | 2 | в пределах разброса | в пределах разброса |
| `telemetry` | 110 | 25–32 мкс на свободной машине; на занятой от −28 до +93 мкс, это меньше 0,3 % кадра | до 22 мкс, 0,07 % кадра |

Отметки времени на видеокарте отдельной цены не имеют: проигрыватель ставит их и без журнала, чтобы знать, сколько стоит кадр.
