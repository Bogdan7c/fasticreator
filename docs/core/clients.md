# Как подключить свою программу

Скрипт, пульт, агент или веб-страница могут работать с открытым проектом рядом с человеком: читать его, править, слышать о чужих
правках и отменять свои. Говорят они с тем же ядром, что и окно редактора, и по тем же правилам.

Этот файл — для тех, кто пишет такую программу. Разговоры ниже настоящие: проверка `tests/guide.rs` повторяет их слово в слово
против настоящей службы, а разговор с окном — против живого окна. Многоточие `"…"` в ответе значит «здесь будет ваше».

| Что нужно | Где лежит |
| --- | --- |
| Все операции и чтения с их входами | [`language.json`](language.json), а у живого редактора — просьба `capabilities` |
| Все сообщения, причины отказа и действия ядра | [`protocol.json`](protocol.json) |
| Готовая библиотека для Rust | крейт `client`, пример [`minimal.rs`](../../crates/client/examples/minimal.rs) |
| Кадр в файл, секунда звука и вывод видео с ходом | пример [`media.rs`](../../crates/client/examples/media.rs) |
| Страница для браузера | [`web/index.html`](../../crates/client/examples/web/index.html), её отдаёт пример `web_bench` |

Язык ещё не заморожен (версия 0.4): до первой большой версии он может меняться и в младшем числе.

## 1. Получить коннектор

Дверь по умолчанию закрыта. Владелец открывает её в настройках и заводит программе **коннектор**: имя, права и секрет. Секрет показывают один
раз, редактор хранит только его отпечаток. То же из командной строки:

```
fasticreator --connectors add "My helper" --level edit --folder ~/Videos/film
connector: my-helper-1a2b3c
secret: fcreator_…
```

Секрет равен вашим правам. Его не кладут в код, в адрес, в аргументы запуска и в журналы; примеры берут его из переменной окружения.

| Ступень | Что можно |
| --- | --- |
| `none` | Подключиться и ничего не видеть |
| `watch` | Читать проект и слышать о правках |
| `suggest` | Править сколько угодно в своей рабочей ветке; правку самого проекта и принятие работы каждый раз подтверждает владелец |
| `edit` | Править и сохранять самому |

Файлы — отдельное право: читать и писать можно только в названных папках. Настройки редактора — тоже отдельное: ни одна ступень их не
открывает, их дают в правах коннектора переключателями **See the editor settings** и **Change the editor settings** или ключами `--read-settings` и
`--change-settings`. Второе включает и первое. Скачивать модели нейросетей тоже не даёт ни одна ступень: редактор выходит за ними в сеть. Разрешают это
переключателем **Download models** или ключом `--network`.

Так же отдельно дают право менять личные полки (**Change your presets**, ключ `--change-shelves`) и право приносить код
своих эффектов (**Bring its own effects**, ключ `--own-effects`). Видны полки вместе с содержимым проекта.

## 2. Выбрать канал

**Локальный канал** — сокет Unix `editor-<номер процесса>.sock` в папке `$XDG_RUNTIME_DIR/fasticreator` (где её нет — `$TMPDIR/fasticreator`). Папка
и сокет открыты только владельцу. Одно сообщение — одна строка JSON в UTF-8, в конце `\n`. Путь сокета у системы короткий: в Linux 107 байт, в
macOS 103. Не поместился — редактор называет его длину, а папку покороче задаёт `folder` в разделе `[door]`.

macOS отвечает «connection refused» и живому редактору, если в него входят слишком многие сразу. Попробуйте ещё раз несколько мгновений спустя; библиотека `client` делает это сама.

В Windows вместо сокета — именованный канал, а строки те же. Адрес — файл `editor-<номер процесса>.pipe` в папке `%LOCALAPPDATA%\fasticreator`; в нём
одна строка, имя канала вида `\\.\pipe\fasticreator-…`. Имя каждый раз новое. Библиотека `client` делает всё сама, по тому же адресу. Без неё:

1. Прочитайте имя из файла и откройте канал на чтение и запись, как обычный файл.
2. Прежде чем назвать секрет, убедитесь, что файл держит редактор: открыть его на запись в это время нельзя (ошибка 32), а имя в нём прежнее.
   Файл упавшего редактора никто не держит, и под его именем может ждать кто угодно.
3. Читать и писать одновременно из двух потоков через обычный файл Windows не даст: откройте канал с `FILE_FLAG_OVERLAPPED` или спрашивайте и
   ждите ответа по очереди.

Половины у такого канала нет. Закрыли его — значит, ушли: ответов уже не будет, а начатый кадр бросят. Дождитесь ответов и закрывайте потом.

**Веб-канал** — WebSocket на этом же компьютере, `ws://127.0.0.1:47810/`. Одно сообщение — один текстовый кадр. Снаружи к нему не подключиться.

**stdin и stdout** — когда редактор запускает сама ваша программа: `fasticreator --serve film.fcreator --stdin`. Строки те же, что в локальном
канале, а секрет не нужен: чей это поток, и так известно. Права называют при запуске, `--level` и `--folder`.

## 3. Представиться

Снаружи первым сообщением идёт стук, `knock`, вторым — приветствие, `hello`. Имя в приветствии показывают человеку, прав оно не даёт. Через stdin
начинают сразу с приветствия.

```json dialog
→ {"type":"knock","connector":"my-helper-1a2b3c","secret":"fcreator_this-one-is-only-an-example"}
→ {"type":"hello","version":{"major":0,"minor":6},"name":"My helper"}
← {"type":"welcome","version":{"major":0,"minor":6},"session":"…","client":2,"project":"…","grants":"…","limits":"…","capabilities":"…"}
```

`session` и `client` запомните: с ними программа вернётся на своё место после обрыва. В `limits` — наибольший размер сообщения, сколько просьб
может ждать ответа разом и сколько секунд ядро помнит ответ на ключ операции. Отпечаток `capabilities` не изменился — список возможностей
перечитывать незачем.

Неверный секрет и незнакомый коннектор отвечают одинаково:

```json dialog
→ {"type":"knock","connector":"my-helper-1a2b3c","secret":"fcreator_somebody-elses-guess-goes-here"}
← {"type":"refused","refusal":{"code":"forbidden","reason":"connection.not_admitted"}}
```

## 4. Просить

У каждой просьбы свой номер `id`, и ответ приходит с ним же. Ответы идут в порядке просьб, события — между ними, одним потоком. Просьбы можно слать
не дожидаясь ответов, но не больше `requests_at_once`: лишние подождут в канале.

```json dialog
→ {"type":"knock","connector":"my-helper-1a2b3c","secret":"fcreator_this-one-is-only-an-example"}
→ {"type":"hello","version":{"major":0,"minor":6},"name":"My helper"}
← {"type":"welcome","client":3}
→ {"type":"request","id":1,"do":"situation"}
← {"type":"situation","id":1,"situation":{"project":"…","variant":1,"revision":1,"event":4,"file":"never_saved","can_undo":false,"can_redo":false}}
→ {"type":"request","id":2,"do":"availability","place":{"variant":1},"operations":["marker.add"]}
← {"type":"availability","id":2,"revision":1,"list":{"marker.add":"ready"}}
→ {"type":"request","id":3,"do":"read","query":"marker.list","place":{"variant":1},"page":{"most":50}}
← {"type":"page","id":3,"page":{"revision":1,"event":4,"items":"…"}}
→ {"type":"request","id":4,"do":"subscribe","topics":["document"],"after":4}
← {"type":"subscribed","id":4,"event":4}
→ {"type":"request","id":5,"do":"edit","operation":"beat-1","place":{"variant":1},"expected":1,"label":"Mark the beat","commands":[{"op":"marker.add","input":{"at":"1.5s"}}]}
← {"type":"receipt","id":5,"receipt":{"operation":"beat-1","revision":2,"mode":"apply","created":"…","touched":"…","repeated":false}}
← {"type":"event","number":5,"client":3,"operation":"beat-1","event":"edited","variant":1,"revision":2,"label":"Mark the beat","touched":"…"}
← {"type":"event","number":6,"event":"unsaved","variant":1,"revision":2}
← {"type":"told","up_to":6,"thinned":0}
→ {"type":"request","id":6,"do":"edit","operation":"beat-1","place":{"variant":1},"expected":1,"label":"Mark the beat","commands":[{"op":"marker.add","input":{"at":"1.5s"}}]}
← {"type":"receipt","id":6,"receipt":{"operation":"beat-1","revision":2,"mode":"apply","created":"…","touched":"…","repeated":true}}
→ {"type":"request","id":7,"do":"undo","operation":"beat-2","variant":1,"expected":2}
← {"type":"receipt","id":7,"receipt":{"operation":"beat-2","revision":3,"mode":"apply","touched":"…","repeated":false}}
```

- **`expected`** — версия, которую вы видели, когда решали, что править. Проект с тех пор изменился — ядро сводит правку с чужой, а если вы спорите
  об одном и том же, отвечает `conflict` и называет спорные места.
- **`operation`** — ключ, который вы придумываете каждой правке, отмене и действию. С ним просьбу можно повторить: второй раз она не применится, а
  ответ придёт тот же, с `"repeated": true`. Правка под номером 6 выше — именно такой повтор.
- **Пакет** `commands` применяется целиком или не применяется вовсе и отменяется одним шагом. Имя, данное созданному объекту в `created_as`, можно
  ставить вместо его номера в следующих командах пакета.
- **`"mode":"dry_run"`** в правке — примерка: ответ тот же, проект не меняется.
- **`undo`** снимает последнюю вашу правку. Работу человека и других программ она не трогает, даже если те правили позже. Не последнюю отменяет
  `history.revert` (раздел 8).

## 5. Слушать

Подписка начинается с события `after`: возьмите его из снимка (`situation`) или из ответа на чтение, и между ними ничего не потеряется. Темы —
`document`, `jobs`, `playback`, `frames`, `clients`, `diagnostics`, `settings`, `shelves`. Тема, на которую нет права, вернётся в `closed`: из неё придёт только ваше.

`told` говорит, до какого события вам рассказано всё. `gap` — часть событий выброшена, потому что вы не успевали читать: перечитайте `situation`
и продолжайте с его `event`. Ждать медленную программу ядро не станет: перестала читать совсем — связь закончится.

## 6. Отказы

Отказ — это `code`, постоянная причина `reason` и подробности. Слов для человека в нём нет, их значения — в списке `reasons`.

```json dialog
→ {"type":"knock","connector":"my-helper-1a2b3c","secret":"fcreator_this-one-is-only-an-example"}
→ {"type":"hello","version":{"major":0,"minor":6},"name":"My helper"}
← {"type":"welcome","client":4}
→ {"type":"request","id":1,"do":"act","operation":"copy-1","seen":9,"action":"project.save_as","input":{"path":"/somewhere/else.fcreator"}}
← {"type":"refused","id":1,"refusal":{"code":"forbidden","reason":"right.not_granted","missing_right":"write_files"}}
→ {"type":"request","id":2,"do":"dance"}
← {"type":"refused","id":2,"refusal":{"code":"malformed","reason":"message.malformed"}}
```

| Код | Что делать |
| --- | --- |
| `busy`, `not_ready` | Повторить немного позже, с тем же ключом |
| `needs_confirmation` | Спросили владельца. Дождаться события `answered` и прислать ту же просьбу ещё раз, с тем же ключом. Открыли другой проект — прежние ответы и вопросы сброшены, спросят заново |
| `conflict` | Перечитать названное в `conflicts` и решить заново |
| `outcome_unknown` | Ядро вас забыло, и применилась ли правка, неизвестно. Перечитать проект, а не повторять |
| `forbidden` | Права нет: просить владельца, а не повторять |
| остальные | Просьба такой не пройдёт: поле и допустимые значения — в подробностях |

### Когда в файл проекта не записать

Кроме `file.not_written` (диск) у `project.save` и `project.save_as` есть ещё три отказа. Проект при этом цел и открыт, работа в нём не сохранена:

| Причина | Что случилось | Что делать |
| --- | --- | --- |
| `file.changed_outside` (`conflict`) | Файл изменила другая программа, и её работа цела | Сохранить в другой файл; заменить чужое — `project.save_as` в тот же файл с `"if_exists": "replace"` (нужно право `write_files`); взять чужое — `project.open` с `"unsaved": "discard"` |
| `file.open_elsewhere` (`not_allowed_here`) | Проект открыт в другом окне или службе, пишет в него она | Сохранить в другой файл или повторить, когда там закроют |
| `file.lock_unreadable` (`not_allowed_here`) | Рядом лежит замок другого пользователя, и прочесть его нельзя: возможно, проект открыт у него | Сохранить в другой файл |

Копия спасённой работы открывается как проект без файла: `project.save` ответит `project.not_named`, нужен `project.save_as`.

Ждать отказа не нужно: о беде говорит событие `file_trouble` темы `document` и поле `file_trouble` в `situation`. Прошла беда — придёт то же событие
без причины.

## 7. Обрывы

Связь оборвалась — подключайтесь заново и назовите прежнее место:

```json dialog
→ {"type":"knock","connector":"my-helper-1a2b3c","secret":"fcreator_this-one-is-only-an-example"}
→ {"type":"hello","version":{"major":0,"minor":6},"name":"My helper","resume":{"session":"…","client":4}}
← {"type":"welcome","client":4}
```

Номер клиента прежний — вы на своём месте: просьбу без ответа повторите с тем же ключом, подпишитесь с последнего услышанного события. Номер новый
— место уже отдано: ключи прежнего больше ничего не значат, проект надо перечитать. То же, если просьба без ответа старше, чем
`limits.operations_kept_s` приветствия: столько ядро помнит ключ, а позже повтор применился бы второй раз. Своим правом возвращаться нельзя, если владелец отключил
коннектор или этого клиента.

## 8. Свой вариант рядом с проектом

Предложить большую переделку лучше не поверх работы человека, а рядом: завести **рабочую ветку**, править её как обычный проект и показать, что
вышло. Материал при этом не копируется, а пока ветку не приняли, человек её правок у себя не видит.

```json dialog
→ {"type":"knock","connector":"my-helper-1a2b3c","secret":"fcreator_this-one-is-only-an-example"}
→ {"type":"hello","version":{"major":0,"minor":6},"name":"My helper"}
← {"type":"welcome","client":5}
→ {"type":"request","id":1,"do":"act","operation":"cut-1","seen":9,"action":"variant.make","input":{"name":"Tighter cut"}}
← {"type":"done","id":1,"output":{"id":2,"name":"Tighter cut","made_by":"…","parent":1,"revision":4,"is_yours":true}}
→ {"type":"request","id":2,"do":"edit","operation":"cut-2","place":{"variant":2},"expected":4,"commands":[{"op":"marker.add","input":{"at":"2s"}}]}
← {"type":"receipt","id":2,"receipt":{"operation":"cut-2","mode":"apply","repeated":false}}
→ {"type":"request","id":3,"do":"read","query":"variant.compare","place":{"variant":2}}
← {"type":"page","id":3,"page":{"items":[{"side":"theirs","unit":"…","theirs":"…"}]}}
→ {"type":"request","id":4,"do":"act","operation":"cut-3","seen":9,"action":"variant.accept","input":{"from":2,"label":"Tighter cut"}}
← {"type":"done","id":4,"output":{"from":2,"into":1,"receipt":{"operation":"cut-3","repeated":false},"taken":"…"}}
```

| Просьба | Вид | Что делает | Права |
| --- | --- | --- | --- |
| `variant.make` | действие | Заводит ветку `name` от версии `at` ветки `parent`. Без них — от нынешней версии главной. То, что в родителе вам закрыто, а в своей ветке открылось бы, — отказ | `edit_own_variant` |
| `variant.rename` | действие | Называет ветку `variant` иначе: `name` | как править эту ветку |
| `variant.remove` | действие | Убирает ветку `variant` вместе с непринятым. Чужую убирает только владелец | как править эту ветку |
| `variant.choose` | действие | О какой ветке, `variant`, рассказывает `situation` | `read_project` |
| `variant.list` | чтение | Ветки, которые вам видно | `read_project` |
| `variant.compare` | чтение | Чем ветка места просьбы отличается от родителя: `theirs` — сделано в ней, `ours` — в родителе, `dispute` — и там и там по-разному. Ответ называет обе сравнённые версии: свою — `revision`, родителя — `against`. Следующая страница — о них же: её просят тем же входом и `after` из прошлого ответа | `read_project`, `read_content` |
| `variant.accept` | действие | Принимает работу из `from` в `into` (без него — в родителя) одной записью истории, её имя — `label`. `at` — версия, на которую смотрели, `choice` — какая часть, `prevails` — споры, решённые в пользу этой работы, `into_at` — версия `into`, на которую при этом смотрели, `mode`: `dry_run` — примерка. В ответе `taken` — что вошло, `pulled` — что потянулось за названным, `left` — что брать разрешали, а таким, как в работе, оно не стало | `merge` в принимающей ветке |
| `history.list` | чтение | Правки ветки от новых к старым: кто сделал, `made_at` — когда, в секундах от начала 1970 года, `touched` — чего коснулась, самое заметное первым, `touched_in_all` — сколько всего объектов | `read_project` |
| `history.revert` | действие | Отменяет в ветке `variant` свою правку `edit` — её версию из `history.list`, — даже если после неё были другие. `reach` — одну её или с вашими следующими, `mode`: `dry_run` — примерка. Чужую — только владелец | как править эту ветку |

Список длиннее страницы продолжают, прислав в `page.after` то, что пришло в `next`, и ничего больше: версию помнит само продолжение. Так во всех
чтениях. Списка, который вы начали читать, может уже не быть: приняли часть работы, забыли старую версию, сделал шаг жест. Тогда приходит `conflict`
с причиной `page.moved` — читайте с первой страницы. Библиотека `client` перечитывает сама.

Принятие ничего не затирает: где человек и вы поменяли одно и то же, приходит `conflict` со спорными местами. Решает их человек, или вы берёте
остальное: `"choice":{"except":[…]}`. Беря свежее из проекта в свою ветку (`"from":1,"into":2`), спор можно решить в пользу проекта: спорное
называют в `prevails` вместе с обеими сравнёнными версиями, `at` и `into_at`, и ответ перечислит, что уступило, в `overruled`. Поменяли спорное
ещё раз — придёт новый `conflict`: сравните и решите заново. В чужой ветке это решает только владелец. Со ступенью `suggest` править в своей ветке можно без вопросов, а принятие подтверждает владелец.

Своя ветка — это только она: открыть, начать или записать проект из неё нельзя. На что действует просьба, говорит `acts_on` в `capabilities`:
`one_variant` — на одну ветку, `whole` — на всё сразу, и права на такое без ограничения по веткам. Личные полки у всех веток одни. Взять на
полку вещь из монтажа (`from`) можно с правом в ветке `variant`, а прислать на полку своё или отдать вещь с неё — только с правом без
ограничения.

## 9. Что можно вне документа

| Действие | Вход | Права |
| --- | --- | --- |
| `project.save` | — | `save_project` |
| `project.save_as` | `path`, `if_exists`: `refuse` или `replace` | `save_project`, `write_files` |
| `project.open` | `path`, `unsaved`: `refuse` или `discard` | `edit_directly`, `read_files` |
| `project.new` | `unsaved` | `edit_directly` |
| `job.cancel` | `job` | своя работа |
| `settings.set` | `values`, `expected` | `change_settings`; для папок и файлов — ещё право на это место |
| `settings.reset` | `names`, `expected` | то же |
| `sound.balance` | `loudness`, `variant` | `edit_directly` |
| `media.source.relink` | `media`, `path`, `variant` | `edit_directly`, `read_files` |
| `models.fetch` | `models` | `network` |
| `shelf.put` | `shelf`, `name`, `effect`, `content` или `from` с `at` и `variant`, `if_exists`, `expected` | `change_shelves`; с `from` — ещё `read_project` и `read_content`; присланному эффекту — `compile_shaders` |
| `shelf.rename` | `shelf`, `name`, `effect`, `to`, `expected` | `change_shelves` |
| `shelf.remove` | `shelf`, `name`, `effect`, `expected` | `change_shelves` |
| `shelf.import` | `shelf`, `path`, `if_exists`, `expected` | `change_shelves`, `read_files`; эффекту и шаблону — ещё `compile_shaders` |
| `shelf.export` | `shelf`, `name` или `from` с `variant`, `path` | `change_shelves`, `read_content`, `write_files` |
| `export.video` | `path`, `if_exists`, `variant`, `range`, `frame`, `size`, `frame_rate`, `codec`, `quality`, `sound`, `if_shape_differs`, `if_client_leaves` | `export`, `write_files` |

`path` — полный путь к файлу `.fcreator`. В живом окне другой проект открывает само окно: пока человек занят диалогом или ведёт что-то рукой, ответ —
`window.busy`. `seen` в просьбе — последнее событие, о котором вы знаете: действие, посланное до смены проекта, к новому не применится.

Просьба относится к проекту, который был открыт, когда она пришла. Успели открыть другой — ответ `project.replaced`: ни `project.save`, ни
согласие заменить файл (`if_exists: replace`) его не касаются. `unsaved: discard` — согласие потерять ту работу, что уже была: человек или
другая программа успели сделать что-то ещё — `project.unsaved`, и решать надо заново.
Тот же ответ, `window.busy`, получает и правка, пока человек закрывает проект или открывает другой: повторите её немного позже под тем же ключом.
Окно закрылось совсем — будет `session.closing`, открыло другой проект — `project.replaced`.
У `settings.*` и `shelf.*` его не нужно: настройки и полки не часть проекта. Пришлёте — на него не посмотрят. Нужен он, только когда вещь берут из
монтажа, полем `from`.

### Службы: то, что редактор считает и готовит в стороне

Службу просят действием. Ответ приходит сразу и называет номер работы, `job`; чем она занята, рассказывает тема `jobs`, итог лежит там же, а отменяет
её `job.cancel`. Окно редактора заказывает то же самое теми же действиями, поэтому человек видит вашу работу, а вы — его. В библиотеке `client` это
`order` и `wait_for_job`.

```json dialog
→ {"type":"knock","connector":"my-helper-1a2b3c","secret":"fcreator_this-one-is-only-an-example"}
→ {"type":"hello","version":{"major":0,"minor":6},"name":"My helper"}
← {"type":"welcome"}
→ {"type":"request","id":1,"do":"act","operation":"loud-1","seen":1,"action":"sound.balance","input":{"loudness":-14}}
← {"type":"done","id":1,"output":{"job":"…"}}
→ {"type":"request","id":2,"do":"act","operation":"loud-2","seen":1,"action":"sound.balance","input":{"loudness":14}}
← {"type":"refused","id":2,"refusal":{"code":"out_of_range","reason":"value.out_of_range","field":"loudness","details":{"least":-60.0,"most":0.0}}}
→ {"type":"request","id":3,"do":"act","operation":"net-1","seen":1,"action":"models.fetch","input":{"models":["edgetam"]}}
← {"type":"refused","id":3,"refusal":{"code":"forbidden","reason":"right.not_granted","missing_right":"network"}}
```

- **`sound.balance`** выравнивает голоса, кладёт под них музыку и доводит ролик до `loudness` LUFS (видео в сети — −14, подкаст — −16, эфир — −23). Выходит
  одной правкой от вашего имени; итог — `loudness`, которая вышла, и `revision`.
- **`media.source.relink`** читает файл и ставит его на место прежнего, если его хватает всем клипам. Не хватает — `media.too_short`, `media.has_no_picture`,
  `media.has_no_sound`, `media.other_kind`; не прочитался — `media.file_missing`, `media.file_unreadable`; изменился, пока его читали, —
  `media.file_changed`. Итог — `media` и `version`, ревизия файла у источника. Команда языка `media.relink` меняет путь, не глядя
  в файл.
- **`models.fetch`** скачивает модели нейросетей. Ответ сразу называет лицензию и размер каждой: `terms: non_commercial` значит, что на сделанном с ней
  зарабатывать нельзя. Скачанное не пропадает ни при отмене, ни при обрыве, а двое за одной моделью вдвоём не ходят. Какие модели есть и что из них
  здесь, говорит чтение `models.list`, право `read_telemetry`.
- **Правка легла** — работа кончается `done`. Пока считали, изменилось то, от чего зависит итог, — `outdated`: не применилось ничего, закажите ещё раз.
  Правка в стороне не мешает. Открыли другой проект — тоже `outdated`, а скачивание идёт дальше.
- Отобрали право или закрыли ветку — применять будет нечего: права сверяют и в конце. Вы ведёте жест — готовый баланс подождёт, пока он кончится.
- Программа, которая отключилась, уносит свою работу с собой.
- Сколько работ одного рода идёт разом, решает раздел `[clients]`; остальные ждут в очереди. Работа, которой нужна видеокарта, уступает её показу и
  экспорту и на это время `paused`.
- **Файл** работа открывает сама, поэтому и право на него сверяют тогда же: заказ принят, а кончится он отказом `right.*`. Владельца велено спросить —
  `needs_confirmation` с номером вопроса; ответит он — закажите ещё раз.
- **Вход** — каким документ был в миг просьбы. Нашли источнику другой файл, пока ваш заказ был в пути, — `outdated`.
- Отменить можно всегда. Готовое ставят на место — состояние `publishing`, и о нём приходит событие: то, что уже встаёт, останется, а остального не
  сделают. Оставаться больше нечему — работа всё равно кончится `done`.
- На месте, куда просили положить файл, уже лежит другой — `works.place_taken`: чужого не заменяют. Не приняли правку, ради которой файл сделан, — нет и
  файла.
- Работа, которая долго не подаёт признаков жизни, кончается `job.silent`, в `seconds` — сколько она молчала. Долгой это не мешает: доля, шаг и вопрос
  кодека — уже признаки. Сколько молчать можно, говорит `limits.silent_ms`; нет его — служба предупредила, что узнать это неоткуда.
- Диск не отвечает, и остановить чтение нельзя — отменённая работа всё равно кончается, хоть и не сразу. Зависло всё, что читает файлы, — новый заказ
  получит `works.stuck` с кодом `busy`, и ваша работа, которая стояла в очереди, кончится им же: повторите позже. Диск завис, пока файл вставал на место, —
  `outcome_unknown`: проверьте, что вышло.
- Отказ называет предмет номером, `media: "media:7"`, а не именем: имена читают отдельно, правом `read_content`.

### Окно и показ

Что в окне открыто, выбрано и играет, читают через `window.state`: нужно право `read_project`, а слова речи и имя файла вывода видны с
`read_content`. Просят окно по праву `control_playback`; из ступеней оно есть у `edit`.

**Окном управляет человек.** Программа не выбирает, не выделяет отрезка, не открывает инструментов и не уводит в другое место: клавиши человека
всегда о том, что открыл и выбрал он сам. Она указывает, а он нажимает `Show`. Прямо просят только пустить, остановить и встать на время.

| Действие | Вход | Что делает |
| --- | --- | --- |
| `window.point_at` | `at`: `{"object": …}`, `{"key": {"clip", "knob", "at"}}`, `{"words": {"from", "to"}}`, `{"span": {"from", "to"}}`, `"place"` или `"nothing"`; `why`, `place`, `version` — по желанию | Подсвечивает это на таймлайне и подписывает внизу окна: кто показывает, на что и зачем. По `Show` окно само переходит туда, выбирает указанное и открывает его |
| `player.play` | `from`, `until`, `rate`, `version` — всё по желанию | Пускает. Уже играет, а условий нет — ничего не меняет |
| `player.pause` | — | Останавливает на месте |
| `player.seek` | `at`; `version` — по желанию | Ставит плейхед и останавливает |

```json dialog with a window
→ {"type":"knock","connector":"my-helper-1a2b3c","secret":"fcreator_this-one-is-only-an-example"}
→ {"type":"hello","version":{"major":0,"minor":6},"name":"My helper"}
← {"type":"welcome","client":"…"}
→ {"type":"request","id":1,"do":"read","query":"window.state","place":{"variant":1}}
← {"type":"page","id":1,"page":{"revision":"…","event":"…","items":{"version":"…","place":{"variant":1},"player":{"at":"0s","is_playing":false,"rate":1.0,"sound":"heard","is_without_gaps":false},"chosen":{},"open":{},"tools":{"on_clips":"select","links_clips":true,"closes_gaps":true}}}}
→ {"type":"request","id":2,"do":"act","operation":"look-1","seen":"…","action":"window.point_at","input":{"at":{"object":"clip:3"},"why":"the light drops here"}}
← {"type":"done","id":2}
→ {"type":"request","id":3,"do":"act","operation":"look-2","seen":"…","action":"player.play","input":{"from":"1s","until":"3s"}}
← {"type":"done","id":3}
→ {"type":"request","id":4,"do":"act","operation":"look-3","seen":"…","action":"player.seek","input":{"at":"60s"}}
← {"type":"refused","id":4,"refusal":{"code":"out_of_range","reason":"value.out_of_range","field":"at","details":{"least":"0s","most":"8s"}}}
```

- **Место** в `read` называют корнем любой ветки: окно открыто на своей, и она названа в ответе. В `seen` стоит `event` из последнего ответа или события.
- **Подсветка** у коннектора одна: новая снимает прежнюю, `"nothing"` гасит. Она переживает ваш уход: сценарий может показать и закончить. Гаснет она,
  когда человек нажал `Show` или закрыл подпись, предмет пропал, проект сменился или коннектору закрыли вход. `why` — одна строка до 200 знаков.
  Указать можно на клип, переход, маркер, ключ, слова, отрезок, а внутри клипа — на правку, маску, булавку, зону, силу и предмет слежения. Предмет в
  другом монтаже или другой ветке называют вместе с `place`: туда человека приведёт `Show`. Пока человек обрезает, пишет или рисует контур, `Show`
  погашен, а подсветка его ждёт.
- **Другое место** тоже советуют: `{"place": {"variant": 2}, "at": "place"}` — ветку, монтаж, вид или формат, а `{"object": "table:1"}` — таблицу.
  Подпись скажет «My helper suggests looking at variant “Warm”». Пришёл человек туда сам — подпись гаснет.
- **Рука важнее.** Человек ведёт клип, обрезает, пишет, отвечает на вопрос, записывает голос или движение, слушает монтаж без пауз — на всё, кроме `window.point_at`, ответ
  `window.busy`, и в `doing` сказано, чем он занят. Не сделано ничего, просьбу можно повторить. Чем занят человек, видно и в снимке: поле `busy`.
- **Время — о том месте, которое вы видели.** Пока `player.play`, `player.seek` или `window.point_at` без `place` шли, человек открыл другую ветку, монтаж, вид или формат — ответ
  `window.moved`, а в `place` сказано, где он теперь: время там другое. Назовите `version` — номер снимка, на который смотрели, и окно сверится с
  ним; без него сверяют с местом на миг просьбы. Указание с `place` ни с чем не сверяют.
- **Отказы**, кроме обычных: `window.other_montage` и `window.other_variant` — объект есть, но не здесь, а `place` в подробностях годится как есть;
  `window.cannot_point` — на такое не указать; `player.no_device`, `player.not_loaded`, `player.nothing_to_play`; `speech.not_heard` — речь
  слушает человек, программа этого не начинает.
- **Следить** удобнее подпиской на тему `playback`. Событие `window_changed` называет номер снимка, изменившиеся части (`place`, `player`, `range`,
  `chosen`, `open`, `tools`, `export`, `busy`), место плейхеда и того, кто это сделал. Частые перемены сложены в одну новость. Не успели прочитать —
  в `told` будет число выброшенных: перечитайте снимок целиком.
- Пока показ идёт, `at` в снимке считают на миг чтения. Кадра окно ради этого не рисует, поэтому читать можно и часто.

В библиотеке `client` это `window`, `point_at`, `point`, `play`, `pause`, `seek`.

### Кадр и звук

Кадр (`project.frame`, право `read_frames`) и участок звука (`project.sound`, право `read_sound`) берут в аренду: в приветствии назовите способ
`raw`, попросите `acquire`, прочитайте байты кусками через `fetch` и верните аренду через `release`. В тексте байты идут строкой base64. В библиотеке
`client` это один вызов: `picture` и `sound`.

```json dialog with a card
→ {"type":"knock","connector":"my-helper-1a2b3c","secret":"fcreator_this-one-is-only-an-example"}
→ {"type":"hello","version":{"major":0,"minor":6},"name":"My helper","deliveries":["raw"]}
← {"type":"welcome","client":2}
→ {"type":"request","id":1,"do":"acquire","resource":"project.frame","input":{"at":"1s","within":{"width":320,"height":320}},"place":{"variant":1}}
← {"type":"lease","id":1,"lease":{"id":1,"revision":1,"shape":"picture","width":320,"height":180,"pixel":"rgba8","delivery":"raw","is_draft":false,"inputs":"…"}}
→ {"type":"request","id":2,"do":"fetch","resource":1,"offset":0}
← {"type":"piece","id":2,"resource":1,"offset":0,"total":230400,"bytes":"…"}
→ {"type":"request","id":3,"do":"release","resource":1}
← {"type":"done","id":3}
```

- **`at`** — момент монтажа, **`within`** — рамка, в которую вписать кадр с его пропорциями. Большая картинка стоит дорого: её копируют из
  видеопамяти, поэтому сторона не длиннее `picture_side` из раздела `[clients]`.
- **`quality`**: `final` — так кадр ляжет в файл, `draft` — веществу хватит черновика.
- **`lacking`** в ответе называет, чего не хватило: файла, устойчивого пути, копии без шума. Нужен только полный кадр — попросите
  `"if_lacking": "refuse"`.
- **`inputs`** — отпечаток всего, от чего зависит кадр. Совпал с прежним — кадр тот же, и байты можно не забирать. У звука он пуст, пуст он и у
  кадра, который нарисовался не весь: два таких друг за друга не выдают.
- Недостающим зовут только то, от чего зависит просьба: потерянная музыка кадру не мешает, пока под неё ничего не движется, а звуку нет дела до
  картинки.
- Память под ответ занимают до работы. Нет места у вас — `lease.too_large`, у всех клиентов вместе — `lease.room_taken`; ждёт слишком много
  просьб — `engine.busy`. Ни одна из них не стоила видеокарте ничего: верните прежнее или повторите позже.
- Ушли, потеряли право или открыт другой проект — начатый кадр бросают на полпути. Закрыли только свою половину сокета — ответа дождётесь (в Windows половин у локального канала нет).
- **`look`** показывает одну сторону монтажа: без названных правок, один клип, место, на которое действует правка.
- Звук просят отсчётами: `first_frame` и `frames`; приходят f32 от младшего байта, каналы вперемежку.
- Срок аренды — в `expires_in_ms`. Кончился он или отозвали право — чтение отвечает причиной, а не пустотой.
- В кадре только подтверждённое: того, что человек ещё ведёт рукой, там нет.

### Видео в файл

`export.video` ставит работу в общую с окном очередь и отвечает её номером: `{"job": 7}`. Версия проекта закреплена в этот миг, поздние
правки в файл не попадут. Ход и итог приходят темой `jobs`, отмена — `job.cancel`. Обязателен один `path`: контейнер узнают по имени
(`.mp4`, `.mov`, `.mkv`), остальное — как в окне экспорта. Существующий файл не тронут без `"if_exists": "replace"`, а исходники проекта —
никогда. Это верно и для файла, который появился, пока видео ждало или писалось: готовое встаёт на своё место одним движением и чужого не
заденет (`file.exists`). Папку, на место которой подставили другую, узнают (`export.folder_changed`). Не записалось — придёт `export.failed`
с видом беды; пути и слова системы видит только владелец. Программа, которая отключилась, уносит свою работу с собой; `"if_client_leaves":
"finish"` просит дописать и без неё.

### Настройки редактора

Вид окна, поведение ползунков, подавление шума, плавность, кеш и ещё больше сотни настроек читают и меняют по именам. Меняет их и человек в
своём окне, и другая программа, и правка файла `workspace.toml` руками; действует всё одинаково и сразу, если в описании не сказано
`"applies": "after_restart"`.

```json dialog with the settings
→ {"type":"knock","connector":"my-helper-1a2b3c","secret":"fcreator_this-one-is-only-an-example"}
→ {"type":"hello","version":{"major":0,"minor":6},"name":"My helper"}
← {"type":"welcome","client":2}
→ {"type":"request","id":1,"do":"read","query":"settings.get","input":{"names":["noise.strength","interface.theme"]},"place":{"variant":1}}
← {"type":"page","id":1,"page":{"items":{"version":1,"values":{"noise.strength":100,"interface.theme":"dark"}}}}
→ {"type":"request","id":2,"do":"act","operation":"quiet-1","action":"settings.set","input":{"values":{"noise.strength":60,"interface.theme":"light"},"expected":1}}
← {"type":"done","id":2,"output":{"version":2,"changed":["interface.theme","noise.strength"]}}
→ {"type":"request","id":3,"do":"act","operation":"quiet-2","action":"settings.set","input":{"values":{"noise.strength":500}}}
← {"type":"refused","id":3,"refusal":{"code":"out_of_range","reason":"settings.out_of_range","field":"settings.noise.strength","details":{"least":1.0,"most":100.0}}}
→ {"type":"request","id":4,"do":"act","operation":"quiet-3","action":"settings.reset","input":{"names":["noise.strength"]}}
← {"type":"done","id":4,"output":{"version":3,"changed":["noise.strength"]}}
→ {"type":"request","id":5,"do":"read","query":"settings.get","input":{"names":["door"]},"place":{"variant":1}}
← {"type":"refused","id":5,"refusal":{"code":"forbidden","reason":"settings.owner_only","field":"settings.door"}}
```

- **`settings.list`** описывает каждую настройку: имя, что она значит, `schema` со всеми пределами и исходным значением, страницу окна, когда
  она вступает в силу и `access`. Форму для человека можно строить прямо по нему.
- **`access`**: `open` — хватает права на настройки; `place` — в значении лежит путь, и нужно ещё право из `also_needs` на это самое место;
  `owner_only` — закрыта, а `why` говорит почему: `opens_access` (пускает чужих), `writes_to_disk` (решает, что программа запишет или сотрёт),
  `keeps_watch` (следит за человеком), `needs_warning` (рядом с выбором человек обязан прочитать предупреждение).
- Путь, на который у вас нет права, в `settings.get` не показан: его имя лежит в `hidden`. Заменить такой путь тоже нельзя.
- **`settings.set`** меняет всё названное или ничего. Число за пределом — отказ, а не ближайшее годное: вы бы думали, что получили своё.
- **`expected`** — версия из `settings.get`. Кто-то с тех пор менял названное — `settings.moved_on` с именами и новой версией. Чужие перемены в
  других настройках просьбе не мешают. Без `expected` побеждает последний. Счёт версий начинается с каждым запуском редактора заново.
- **`settings.reset`** забывает то, что стояло, когда вы просили. Успел кто-то выбрать другое — останется оно.
- Это не правка проекта: в отмену она не идёт, версия документа не меняется.
- Событие `settings_changed` темы `settings` называет версию и имена, а значений в нём нет: их читают. Человек ведёт ползунок — придёт
  несколько событий в секунду, а не сотни, и последнее всегда о том, на чём он остановился.
- `trouble` в ответе — перемена действует, но в файл не легла: файл настроек сломан (`settings.file_damaged`), его писала программа новее
  (`settings.file_newer`) или не пустил диск (`settings.not_written`). Сломанный файл никто не перезаписывает, пока человек его не починит.
- Редактор закрывается — ни правок, ни настроек он больше не берёт: `session.closing`. То, на что он ответил «готово» раньше, войдёт в последнюю
  запись. События о последних переменах он отправит, пока связь жива, но ждать их не обещает.
- Экспорт, расчёт и кадр, которые уже начались, доделывают с прежними настройками.

### Полки человека

Наборы ручек, плавности, стили титров, эффекты, таблицы цвета, шаблоны и шрифты лежат не в проекте, а у человека, и общие для всех его проектов.
Кладёт на них и он сам, и другая программа, и второй редактор: все видят одно и то же.

```json dialog with the shelves
→ {"type":"knock","connector":"my-helper-1a2b3c","secret":"fcreator_this-one-is-only-an-example"}
→ {"type":"hello","version":{"major":0,"minor":6},"name":"My helper"}
← {"type":"welcome","client":2}
→ {"type":"request","id":1,"do":"act","operation":"shelf-1","action":"shelf.put","input":{"shelf":"effect_presets","effect":"gaussian_blur","name":"Dream","content":{"radius":37.5}}}
← {"type":"done","id":1,"output":{"version":2,"shelf":"effect_presets","effect":"gaussian_blur","name":"Dream","changed":true}}
→ {"type":"request","id":2,"do":"read","query":"shelf.list","input":{"shelf":"effect_presets"},"place":{"variant":1}}
← {"type":"page","id":2,"page":{"items":{"version":2,"shelf":"effect_presets","items":[{"effect":"gaussian_blur","name":"Dream"}]}}}
→ {"type":"request","id":3,"do":"read","query":"shelf.get","input":{"shelf":"effect_presets","effect":"gaussian_blur","name":"Dream"},"place":{"variant":1}}
← {"type":"page","id":3,"page":{"items":{"version":2,"name":"Dream","content":{"radius":37.5}}}}
→ {"type":"request","id":4,"do":"act","operation":"shelf-2","action":"shelf.put","input":{"shelf":"effect_presets","effect":"gaussian_blur","name":"Dream","content":{"radius":5.0}}}
← {"type":"refused","id":4,"refusal":{"code":"conflict","reason":"shelf.name_taken","details":{"name":"Dream","replaces":true}}}
→ {"type":"request","id":5,"do":"act","operation":"shelf-3","action":"shelf.put","input":{"shelf":"effect_presets","effect":"gaussian_blur","name":"Dream","content":{"radius":5.0},"if_exists":"replace","expected":2}}
← {"type":"done","id":5,"output":{"version":3,"changed":true}}
→ {"type":"request","id":6,"do":"act","operation":"shelf-4","action":"shelf.remove","input":{"shelf":"effect_presets","effect":"gaussian_blur","name":"Dream","expected":2}}
← {"type":"refused","id":6,"refusal":{"code":"conflict","reason":"shelf.moved_on","field":"expected","details":{"name":"Dream","version":3}}}
→ {"type":"request","id":7,"do":"act","operation":"shelf-5","action":"shelf.remove","input":{"shelf":"effect_presets","effect":"gaussian_blur","name":"Dream","expected":3}}
← {"type":"done","id":7,"output":{"version":4,"changed":true}}
→ {"type":"request","id":8,"do":"act","operation":"shelf-5","action":"shelf.remove","input":{"shelf":"effect_presets","effect":"gaussian_blur","name":"Dream","expected":3}}
← {"type":"done","id":8,"output":{"version":4,"changed":true}}
```

Последняя просьба — повтор: ответ потерялся, и программа послала её ещё раз под тем же `operation`. Ей отдали прежний ответ, а не «такой вещи нет».

- **`shelf.list`** без имени полки говорит, какие они: `effect_presets`, `curves`, `title_styles`, `effects`, `luts`, `templates`, `fonts`, — сколько на них лежит,
  что полка умеет (`can`) и заменяет ли лежащее (`replaces`). С именем — вещи страницами. Вещь зовут по `name`; у наборов есть ещё `effect`.
- **`shelf.get`** отдаёт содержимое на языке правок. Набор годится в `effect.set`, плавность — в `key.set_easing`, эффект — в `own.code`, а
  таблица — в `lut.table` у `effect.add`, шаблон — в `template.accept`. Стилю для `title.dress` допишите `name`. У шрифта содержимого нет: только семейства.
- **Положить** можно присланное (`content`), стоящее в монтаже (`from`: клип, правка, переход, движение на краю) или файл (`shelf.import`). Шаблон
  берут только из монтажа и из файла. Из монтажа берётся подтверждённое; `at` говорит, в какой миг смотреть на анимированное.
- **Имя занято** — `shelf.name_taken`. `"if_exists": "replace"` заменит, где это можно, `"add_number"` положит рядом, а каким вышло имя, скажет ответ. Точно
  такая же вещь уже лежит — это не отказ: `"changed": false`.
- **`expected`** — версия из ответа. Эту вещь с тех пор меняли — `shelf.moved_on`; перемены других вещей не мешают. Счёт начинается с каждым
  запуском редактора заново.
- **Убрать** набор, плавность и стиль значит убрать насовсем, отмены здесь нет. Шаблон уходит в папку `Removed`. Эффекты, таблицы и шрифты
  убирает только человек: `shelf.cannot`.
- Заменяют вещь целиком: полей, которые дописала в неё другая программа, в новой не будет. Две записи с одним именем в файле бывают; отвечает по
  имени первая.
- Ответ «готово» приходит, когда всё уже на диске. Личной папки у компьютера нет — `shelf.nowhere`, записать не вышло — `shelf.not_written`. Файл полки сломан — `shelf.file_damaged`: его не тронут, пока человек не починит, а `shelf.list`
  покажет прежнее и назовёт беду в `trouble`.
- Событие `shelf_changed` темы `shelves` называет полку и затронутые вещи, чья бы рука их ни сменила. Нет в нём `items` — перемен слишком
  много: перечитайте полку.

### Что внутри редактора

Чтения `diagnostics.status`, `diagnostics.incidents`, `engine.memory`, `engine.cache` и `engine.physics` открывает `read_telemetry`: оно есть у всех
ступеней, кроме `none`. Записи чёрного ящика — `diagnostics.journal`, `diagnostics.report`, `diagnostics.explain` — открывает `read_deep`. В ступени его
нет: коннектору его дают ключом `--diagnostics`. Читают их у корня и без `state`: они рассказывают о программе, а не о месте в монтаже.

## 10. Если вы — веб-страница

- Адрес страницы владелец вписывает в коннектор: `--page http://localhost:5173`. Страницу, открытую двойным щелчком, подключить нельзя: у неё нет
  адреса.
- Чужой странице и чужому имени хоста дверь отказывает до секрета, ещё на рукопожатии. Браузер странице причины не говорит.
- Секрет уходит первым сообщением, а не в адресе: адрес остаётся в истории и журналах.
- Разрешающих заголовков CORS дверь не отдаёт: кроме WebSocket, на этом порту нет ничего.

## 11. Настройки двери

Раздел `[door]` файла `workspace.toml`; то же меняют в настройках редактора, и действует это сразу. Здесь — обычные значения.

```toml
[door]
local = false          # локальный канал
web = false            # веб-канал
web_address = "127.0.0.1"   # или "::1"; наружу дверь не открывается
web_port = 47810       # 0 — любой свободный
# folder = "…"         # папка локального канала, если обычная не подходит; в Windows — внутри %LOCALAPPDATA%
connections = 64       # подключений сразу
strangers = 16         # сколько из них могут представляться одновременно
greeting_seconds = 10  # за сколько представиться
stalled_seconds = 20   # сколько ждать начатое сообщение и того, кто не читает
silence_seconds = 30   # когда проверить молчащего веб-клиента
allow_minutes = 60     # на сколько разрешает средняя кнопка просьбы
```

Размер сообщения, число просьб и то, сколько отдавать за раз, — в разделе `[clients]`, общем для всех: `picture_side = 1280` (сторона картинки),
`sound_seconds = 60` (длина звука), `piece_kilobytes = 1024` (кусок байтов), `engine_rest_seconds = 20` (когда без просьб закрыть файлы),
`engine_waiting = 16` (просьб в очереди), `lease_megabytes = 512` и `all_leases_megabytes = 1024` (память отданного одному и всем),
`story_rows = 100`, `story_rows_most = 1000` и `story_seconds = 10` (страница и время журнала), `exports_kept = 50` (законченных видео в памяти),
`silent_export_seconds = 900` (сколько служба ждёт видео, которое молчит), `window_milliseconds = 100` и `playhead_milliseconds = 250` (как часто
рассказывать о переменах окна и о самом ходе показа). Там же — сколько работ одного рода службы делают разом:
`files_at_once = 1`, `downloads_at_once = 3`, `sounds_at_once = 1`, `networks_at_once = 1`, `helpers_at_once = 1`; сколько секунд такой работе можно
молчать: `files_silent_seconds = 30`, `downloads_silent_seconds = 90`, `sounds_silent_seconds = 60`, `networks_silent_seconds = 120`,
`helpers_silent_seconds = 60`, от 1 до 86400. Долгую работу это не обрывает: считают не время, а молчание. `stuck_seconds = 10` — сколько ждать
работу, которой велели остановиться, а `stuck_replaced = 4` — скольких зависших разом заменять новыми потоками. Новые числа действуют после
перезапуска.

Коннектор, заведённый в другой программе или из терминала, действует сразу: прежде чем отказать, дверь перечитывает список.

## 12. Редактор без окна

`fasticreator --serve film.fcreator` открывает проект без окна и печатает адреса открытых каналов, по одному в строке: локальный
открыт всегда, веб-канал — если он включён в `[door]`. Где локального канала не бывает (не Linux, не macOS и не Windows), хватает и веб-канала.

SIGTERM, SIGHUP, Ctrl+C и закрытый stdin (с `--stdin`) заканчивают службу: она сразу сохраняет проект, закрывает дверь, до двадцати секунд
дожидается начатого, дописывает то, что за это время вышло, и уходит. Вторая такая просьба ждать перестаёт. Проект без файла ложится в папку
`Unsaved projects` личной папки редактора, и служба говорит где. Туда же ложится копия, когда свой файл записать нельзя: диск не отвечает, файл
изменила другая программа или он открыт в другом окне; тогда код выхода — ошибка. Личная папка не приняла — копию кладут рядом с проектом, а нельзя
и туда — во временную папку системы. Если та лежит в памяти, работа доживёт только до перезагрузки: служба говорит об этом и выходит с ошибкой. О копии спросит окно редактора при следующем запуске. Перестали доходить сами сигналы — служба сохраняет проект
и выходит с причиной. Согласия спросить не у кого, поэтому ступень `suggest` здесь получает «нет», а вывод видео разрешают заранее, ключом
`--export` у коннектора или у программы за stdin.

Окна у службы нет: `window.state` и действий с окном и показом в её списке нет, а на прямую просьбу она отвечает причиной.

```json dialog
→ {"type":"knock","connector":"my-helper-1a2b3c","secret":"fcreator_this-one-is-only-an-example"}
→ {"type":"hello","version":{"major":0,"minor":6},"name":"My helper"}
← {"type":"welcome","client":"…"}
→ {"type":"request","id":1,"do":"act","operation":"play-1","seen":9,"action":"player.play"}
← {"type":"refused","id":1,"refusal":{"code":"unavailable","reason":"window.absent"}}
```

Видеокарту служба открывает по первой просьбе о кадре, звуке или видео. Нет её — всё остальное работает, а на эту просьбу придёт `card.not_opened`.
Звук без неё балансируют тоже: те же отсчёты считает процессор. Работы, которые не кончились к концу службы, она бросает.
Кеш у службы и окна общий, но устойчивых путей, копий без шума и масок сама она впрок не считает: чего нет, названо в `lacking`.
Уходя, служба отменяет недописанное видео; то, что просили закончить без заказчика, она дописывает, если закончить велел закрытый stdin. Видео,
которое молчит дольше `silent_export_seconds`, она бросает, а помощника, который не слышит отмены, через несколько секунд останавливает.

## 13. От чего это защищает, а от чего нет

Защищает: от чужих пользователей этого компьютера, от страниц браузера, которым владелец не доверял, от подмены DNS, от подбора секрета, от программы
со своими правами, которая хочет больше, от огромных сообщений, толпы подключений и того, кто не читает.

Не защищает: от программы, которая уже работает под вашим пользователем и может читать ваши файлы, память и ввод, — ей и дверь не нужна; от
того, кому вы сами отдали секрет; от подмены самого редактора. Соединение не шифруется: оно не покидает этого компьютера.
