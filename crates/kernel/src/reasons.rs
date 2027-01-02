//! Постоянные имена причин отказа самого ядра. Причины документа и языка лежат в `operations::reasons`, а словарь у клиента один:
//! [`dictionary`].
use operations::reasons::Reason;
use std::collections::BTreeMap;

operations::reasons! {
    // Подключение.
    CONNECTION_CLOSED = "connection.closed", "Это подключение закончилось. Просьбу можно прислать заново через новое.";
    VERSION = "connection.version", "Клиент говорит на другой версии языка сообщений.";
    GUESTS_CLOSED = "connection.guests_closed", "Внешний вход выключен.";
    TOO_MANY_CLIENTS = "connection.too_many", "Чужих клиентов подключено столько, сколько разрешил владелец.";
    /// Которое из двух не сошлось, не говорят: по ответу подбирали бы имена.
    NOT_ADMITTED = "connection.not_admitted", "Такого коннектора нет или секрет не тот.";
    GREETING_FIRST = "connection.greeting_first", "Подключение начинают с knock, если этому каналу он нужен, и hello.";
    GREETING_LATE = "connection.greeting_late", "Подключение не представилось вовремя.";
    DOOR_CROWDED = "connection.crowded", "Подключений сейчас столько, сколько дверь выдерживает.";
    SESSION_CLOSING = "session.closing", "Программа заканчивает и ни правок, ни настроек, ни вещей на полки больше не принимает: записать их было бы уже некому.";

    // Сообщения.
    MESSAGE_TOO_LARGE = "message.too_large", "Сообщение больше предела. Его не разбирали, а связь закончена.";
    MESSAGE_MALFORMED = "message.malformed", "Это не сообщение языка. Что с ним не так, сказано в why.";

    // Права.
    OWNER_ONLY = "right.owner_only", "Это может только владелец.";
    RIGHTS_KNOWN = "right.already_known", "Права этого коннектора в этой сессии уже названы.";
    NOT_GRANTED = "right.not_granted", "Такого права не выдавали.";
    DENIED = "right.denied", "Владелец прямо запретил.";
    CLIENT_LIMITED = "right.client_limited", "Владелец урезал это самое подключение: соседям того же коннектора может быть можно.";
    OTHER_VARIANT = "right.other_variant", "Право выдано на другой вариант проекта.";
    OTHER_PROJECT = "right.other_project", "Право выдано на ветку другого проекта или не сказано, какого. Номера веток у каждого свои.";
    OUTSIDE_FOLDERS = "right.outside_folders", "Файл лежит вне папок, на которые выдано право.";
    PLACE_NOT_NAMED = "right.place_not_named", "Право ограничено местом, а место в просьбе не названо.";
    NEEDS_FOLDER = "right.needs_folder", "Права на файлы действуют только в папках программы, а ни одной у неё нет.";
    FOLDER_UNREADABLE = "right.folder_unreadable", "Папку из выдачи не прочесть: что ею прикрыто, неизвестно, и это закрыто.";
    EXPIRED = "right.expired", "Срок права вышел.";
    BYTES_SPENT = "right.bytes_spent", "Отдано столько байт, сколько разрешил владелец.";
    OWNER_SAID_NO = "right.owner_said_no", "Владелец ответил «нет».";
    OWNER_ASKED = "right.owner_asked", "Владельца спросили. Ту же просьбу присылают ещё раз, когда он ответит.";
    TOO_MANY_QUESTIONS = "right.too_many_questions", "Вопросов владельцу без ответа уже слишком много.";

    // Файлы.
    PATH_NOT_ABSOLUTE = "path.not_absolute", "Путь начинается не от корня.";
    PATH_BROKEN_LINK = "path.broken_link", "Путь идёт через ссылку в никуда.";
    PATH_UNREADABLE = "path.unreadable", "Путь не прочитать.";
    /// Свой код назвал файл через ссылку. Подменить её могут между проверкой и открытием, поэтому называют сразу настоящий.
    PATH_IS_LINK = "path.is_link", "Файл назван через ссылку. Настоящий путь рядом, в real.";

    // События.
    NOT_SUBSCRIBED = "events.not_subscribed", "Клиент не подписан на события.";
    EVENT_UNKNOWN = "event.unknown", "События с таким номером ещё не было.";

    // Повторы.
    OPERATION_CHANGED = "operation.changed", "Под этим ключом уже приходила другая просьба.";
    OPERATION_FORGOTTEN = "operation.forgotten", "Выполнена ли эта операция, ядро уже не помнит. Состояние надо перечитать.";
    OPERATION_OF_FORMER_PROJECT = "operation.former_project", "Та же просьба выполнена в проекте, который с тех пор закрыли.";
    OPERATION_UNDERWAY = "operation.underway", "То же самое под этим ключом ещё делается.";
    /// Документ при этом цел.
    CRASHED = "kernel.crashed", "Расчёт или часть программы упали посреди дела. Документ цел.";

    // Версии и проект.
    REVISION_FORGOTTEN = "revision.forgotten", "Версию, от которой правят или которую читают, ядро уже не помнит. Документ надо перечитать.";
    REVISION_UNKNOWN = "revision.unknown", "Такой версии ещё не было.";
    QUERY_NAMED_TWICE = "read.named_twice", "Двум чтениям программа дала одно имя. Ответило бы одно, а о другом никто бы не узнал.";
    ONLY_CONFIRMED = "read.only_confirmed", "Это чтение рассказывает о программе: у него нет ни пробы, ни состояния в файле.";
    ONLY_ROOT = "read.only_root", "Это чтение рассказывает о программе, а не о месте в монтаже: адресуют его корню.";
    PAGE_MOVED = "page.moved", "Между страницами список стал другим, а прежнего уже нет. Читать надо сначала.";
    REVISION_NOT_HERE = "revision.not_here", "Прежнюю версию читают только у подтверждённого.";
    PROJECT_REPLACED = "project.replaced", "Открыт другой проект. Номера объектов и версий прежнего к нему не относятся.";
    DOCUMENT_MOVES_ON = "document.moves_on", "Документ всё время уходит вперёд: правку готовили столько раз, сколько велено.";
    /// Читать и сохранять можно.
    SESSION_DAMAGED = "session.damaged", "Само ядро упало. Править нельзя, пока проект не откроют заново.";
    TOO_MANY_COMMANDS = "package.too_large", "Команд в пакете больше, чем разрешил владелец.";
    /// Команды документа тут ни при чём: пакет не стал собирать сам код программы.
    REFUSED_BY_AUTHOR = "package.refused_by_author", "Код программы, который собирал пакет, сам от него отказался.";
    NEVER_SAVED = "file.never_saved", "Проект ещё не записывали в файл.";

    // Ветки.
    VARIANT_NOT_FOUND = "variant.not_found", "Такой ветки у проекта нет.";
    VARIANT_NAME = "variant.bad_name", "Имя ветки — от одного до 128 печатных знаков.";
    VARIANT_IS_MAIN = "variant.is_main", "Главную ветку не называют иначе и не убирают.";
    VARIANT_HAS_CHILDREN = "variant.has_children", "Из этой ветки выросла другая: сначала убирают её.";
    VARIANT_IN_HAND = "variant.in_hand", "В этой ветке рука владельца ведёт вещь. Убирают её, когда он закончит.";
    VARIANT_NOT_YOURS = "variant.not_yours", "Чужую ветку убирает только владелец: вернуть её было бы нечем.";
    VARIANT_NUMBERS_ENDED = "variant.numbers_ended", "Номера веток в этом проекте кончились: выдать прежний нельзя.";
    TOO_MANY_VARIANTS = "variant.too_many", "Веток у проекта столько, сколько разрешил владелец.";
    VARIANT_NOT_RELATED = "variant.not_related", "Работу принимают между веткой и той, из которой она выросла.";
    VARIANT_SAME = "variant.same", "Ветку не сравнивают с ней самой.";
    VARIANT_NOT_YOUR_DISPUTE = "variant.not_your_dispute", "Спор с чужой работой решает владелец.";
    VARIANT_UNSEEN = "variant.unseen", "Это решают о том, что видели. Назовите версию ветки, которую видели: at.";
    VARIANT_CHANGED_SINCE = "variant.changed_since", "В ветке есть то, чего не было в названной версии. Посмотрите на неё и решите заново.";
    VARIANT_DECIDED_UNSEEN = "variant.decided_unseen", "Спор решают о том, что видели. Назовите обе сравнённые версии: at и into_at.";
    VARIANT_WORK_MOVED_ON = "variant.work_moved_on", "Часть этой работы уже приняли после названной версии. Сравнить надо заново.";
    VARIANT_NOTHING_TO_ACCEPT = "variant.nothing_to_accept", "Принимать нечего: в названном ветки не расходятся.";
    /// Рядом — чего именно: `pick`.
    VARIANT_PICK_NOT_CHANGED = "variant.pick_not_changed", "Названного среди перемен этой ветки нет.";
    /// Правило рядом, в `rule`, а в `because_of` — объекты, на которых оно ломается.
    VARIANT_CANNOT_PART = "variant.cannot_part", "Взятое отдельно от остального сломало бы документ.";

    // Отмена и повтор.
    HISTORY_NO_SUCH_EDIT = "history.no_such_edit", "Такой правки в этой ветке история не помнит, или её уже отменили.";
    HISTORY_NOT_YOURS = "history.not_yours", "Чужую работу отменяет только владелец.";
    HISTORY_ENDED = "history.nothing_left", "Отменять или повторять нечего.";
    HISTORY_MOVED_ON = "history.moved_on", "После названной версии клиент правил ещё: снять пришлось бы не то, о чём он просил.";

    // Жесты.
    TOO_MANY_GESTURES = "gesture.too_many", "Незаконченных жестов у клиента уже слишком много.";
    GESTURE_EXISTS = "gesture.exists", "Жест с таким номером у клиента уже открыт.";
    GESTURE_LATE = "gesture.late_show", "Проба опоздала: уже показана более свежая.";
    GESTURE_OTHER_NUMBER = "gesture.other_number", "Подтверждают не ту пробу, что показана последней.";
    GESTURE_RECOUNTED = "gesture.recounted", "Чужая правка или ответ службы изменили то, что под рукой. Новая проба рядом, в preview.";
    GESTURE_LOST = "gesture.lost", "Жест снят: другой убрал то, что он правил, или упал расчёт. Почему, сказано в why.";
    GESTURE_OVER = "gesture.over", "Такого жеста у клиента нет или он уже закончен.";

    // Действия и ресурсы.
    ACTION_NOT_AVAILABLE = "action.not_available_here", "Эта программа таких действий не умеет.";
    ACTION_UNKNOWN = "action.unknown", "Действия с таким именем нет.";
    ACTION_CRASHED = "action.crashed", "Действие упало на полпути. Что из него успело выполниться, неизвестно.";
    RESOURCE_NOT_AVAILABLE = "resource.not_available_here", "Эта программа таких ресурсов не отдаёт.";
    LEASE_HAS_NO_BYTES = "lease.has_no_bytes", "Этот ресурс отдан не байтами, и читать у него нечего: путь доставки назван в аренде.";
    LEASE_ENDED_BEFORE = "lease.ended_before", "Ресурс короче места, с которого просят читать.";
    RESOURCE_LACKING = "resource.lacking", "Готово ещё не всё, а черновика просили не давать. Чего не хватило, сказано в lacking.";

    // Кадры, звук и видео.
    ENGINE_NOT_HERE = "engine.not_available_here", "Кадры, звук и видео эта программа не считает. Документ, история и чтения работают.";
    ENGINE_FAILED = "engine.failed", "Движок не справился. Почему, сказано в why.";
    ENGINE_BUSY = "engine.busy", "Просьб о кадрах или звуке ждёт столько, сколько разрешено. Повторить немного позже.";
    ENGINE_CLOSING = "engine.closing", "Редактор закрывается: ни кадров, ни звука он больше не делает.";
    CARD_NOT_OPENED = "card.not_opened", "Видеокарта не открылась, и считать не на чем. Вид беды сказан в why; подробности видит владелец.";
    MOMENT_OUTSIDE = "moment.outside", "Этого места в монтаже нет: оно раньше начала или позже конца.";
    PICTURE_TOO_LARGE = "picture.too_large", "Такую большую картинку здесь не отдают. Предел стороны — в most.";
    SOUND_NOT_PLAYED = "sound.not_played", "Этот клип сам не звучит: в нём нет ни инструмента, ни звука, или он выключен.";
    SOUND_TOO_LONG = "sound.too_long", "Столько звука за раз не отдают. Предел в отсчётах — в most.";
    EXPORT_WRONG_EXTENSION = "export.wrong_extension", "Имя видео кончается на .mp4, .mov или .mkv: по нему узнают контейнер.";
    EXPORT_CODEC = "export.codec_not_here", "Такого кодека в этот контейнер не кладут.";
    EXPORT_LOST_FILES = "export.lost_files", "Файлов, которые нужны этому отрезку, нет на месте. Сколько их, сказано в count.";
    EXPORT_OUTSIDE = "export.outside", "Отрезок выходит за конец монтажа, или монтаж пуст.";
    EXPORT_ODD_SIZE = "export.odd_size", "Стороны видео бывают только чётными: цвет хранится по одному на два пикселя.";
    EXPORT_NO_FOLDER = "export.no_folder", "Такой папки нет.";
    EXPORT_OVER_SOURCE = "export.over_source", "Это исходник самого проекта: видео его бы затёрло.";
    EXPORT_SAME_FILE = "export.same_file", "Этот файл уже пишет другая работа, или два видео заказа идут в один файл. Все такие имена перечислены в files, а чьи они — в fields.";
    EXPORT_FOLDER_CHANGED = "export.folder_changed", "Папку для видео подменили или перенесли, пока работа ждала: разрешали не её.";
    EXPORT_NOT_REPEATED = "export.not_repeated", "Повторить можно видео, которое не записалось или было отменено, пока его помнит список.";
    EXPORT_FAILED = "export.failed", "Видео не записалось. Вид беды, если он известен, сказан в why; подробности видит владелец.";

    // Службы.
    EXECUTORS_STUCK = "works.stuck", "Диск или другая часть системы не отвечает, и браться за такую работу пока некому. Повторить позже.";
    HELPER_NOT_STARTED = "works.helper_not_started", "Помощник — отдельный процесс, которым работает служба, — не запустился. Что именно случилось, говорит why.";
    TOO_MANY_ORDERS = "works.too_many", "Сразу составляют слишком много просьб. Повторить, когда дойдут прежние.";
    PLACE_TAKEN = "works.place_taken", "Там, куда вставало готовое, уже лежит другой файл. Чужого не заменяют.";
    REPLACEMENT_UNCONFIRMED = "works.replacement_unconfirmed", "Файл заменён, и работа готова, но диск не подтвердил, что новый переживёт обрыв питания. Это предупреждение в итоге работы, warning, а не отказ. Что именно случилось, говорит why.";
    RESULT_NOT_STORED = "works.not_stored", "Готовое не записалось на диск. Что именно случилось, говорит why.";
    SOUND_SILENT = "sound.silent", "В монтаже нечего слушать.";
    MEDIA_HAS_NO_SOUND = "media.has_no_sound", "У файла нет звука, а он нужен.";
    MEDIA_OTHER_KIND = "media.other_kind", "Картинка и видео друг друга не заменяют.";
    MEDIA_FILE_MISSING = "media.file_missing", "Такого файла на диске нет.";
    MEDIA_FILE_UNREADABLE = "media.file_unreadable", "Файл не прочитался. Подробности видит владелец.";
    MEDIA_FILE_CHANGED = "media.file_changed", "Файл изменился, пока его читали: проверено было уже не то. Попробуйте ещё раз.";
    MODEL_UNKNOWN = "model.unknown", "Такой модели в каталоге нет или не названо ни одной. Имена перечисляет models.list.";
    MODEL_NETWORK = "model.network", "Скачивание остановилось: сеть или сервер не отвечают. Продолжится оно с того же места.";
    MODEL_DAMAGED = "model.damaged", "Скачанное не сошлось с суммой и удалено. Скачать надо заново.";
    MODEL_NO_SPACE = "model.no_space", "На диске мало места. Сколько байт нужно и сколько есть, сказано в needed и free.";
    MODEL_BUSY = "model.busy", "Эту модель уже скачивает другое окно редактора.";
    MODEL_NOT_STORED = "model.not_stored", "Модель не легла на диск. Подробности видит владелец.";
    // Службы: предметы.
    TRACKING_REPAIRING = "tracking.repairing", "Путь этого предмета уже чинит другая работа, она названа в job. Дождитесь её или остановите.";
    TRACKING_FRAME_GONE = "tracking.frame_gone", "Нынешнее видео кончается раньше кадра, на котором предмет обвели: искать в нём не от чего. Обведите его заново, tracking.object.search.";
    TRACKING_MODEL_ABSENT = "tracking.model_absent", "Названной нейросети на этом компьютере нет. Скачать её — models.fetch со входом из fetch, искать без неё — looks: never.";
    TRACKING_NOT_SEARCHING = "tracking.not_searching", "Эта работа сейчас ничего не ищет: стоит в очереди, уже кончилась или занята другим. Готовый путь читают у самого предмета, tracked_object.path.";
    TRACKING_NOTHING_TO_COVER = "tracking.nothing_to_cover", "Этот клип не ждёт, что перед ним пройдут: он не лежит на поверхности, не просит уходить за проходящих или его сейчас не показывают.";
    MASKS_NOT_SHOWN = "masks.not_shown", "Эту маску сейчас ничто не показывает: клип или дорожка выключены либо силуэт никому не нужен. Вырезать её начнут, когда она понадобится.";
    CLIP_NOT_STEADIED = "clip.not_steadied", "Тряску у этого клипа не убирают, и изучать у него нечего. Включает стабилизацию clip.set_steadiness.";
    TRACKING_NOTHING_HERE = "tracking.nothing_here", "В этой точке кадра нет того, что просили найти: лица, предмета или плоской поверхности. Картинки под ней может не быть вовсе.";
    TRACKING_CLIP_CUT = "tracking.clip_cut", "Клип, ради которого искали, тем временем разрезали: за целью поехала бы одна половина. Выберите часть и найдите предмет для неё: tracking.object.search.";
    MASKS_NOTHING_HERE = "masks.nothing_here", "Здесь вырезать нечего: точка или рамка лежат мимо картинки клипа, либо сеть не видит под ними предмета. Помогает рамка вокруг него, around.";
    MASKS_OTHER_FRAME = "masks.other_frame", "Предмет показали на другом кадре, и на этом точки легли бы на чужое место. Момент файла, где он показан, назван в shown_at.";
    MASKS_FIXED_BY_HAND = "masks.fixed_by_hand", "Этот кадр поправлен кистью, и точки его уже не меняют. Поправки кадров — fixes в mask.show_object.";
    TRACKING_SURFACES_ABSENT = "tracking.surfaces_absent", "Нейросети, которая видит поверхности, на этом компьютере нет. Скачать её — models.fetch со входом из fetch.";
    COLOR_NO_SHOT = "color.no_shot", "Плана в этом месте нет: клип выключен, скрыт вместе с дорожкой, стоит в другое время или своей картинки у него нет.";
    COLOR_NOTHING_TO_MATCH = "color.nothing_to_match", "Кадр чёрный или пустой, сравнивать цвет не с чем.";
    MASKS_MODEL_ABSENT = "masks.model_absent", "Нейросетей, которые вырезают предметы, на этом компьютере нет. Скачать их — models.fetch со входом из fetch.";

    // Службы: впрок.
    PROXY_NOT_WRITTEN = "proxy.not_written", "Этой записью копия не пишется: кодер или его ключи не подошли. Подробности видит владелец.";
    PIECE_NOT_WRITTEN = "cache.piece_not_written", "Кусок, который готовили впрок, не вышел. Показ обходится без него. Подробности видит владелец.";
    TRIAL_BROKE = "cache.trial_broke", "Проба записи сорвалась: помощник погиб, замолчал или не сохранил ответ. Негодной запись из-за этого не названа, и попробовать ещё раз можно сразу. Вид беды, если он известен, сказан в why.";
    FRAMES_ARE_OFF = "frames.off", "Готовые кадры монтажа выключены: настройка render_cache.frames.";
    PHYSICS_NOTHING = "physics.nothing", "В этом монтаже никто не падает, ничего не льётся и не рябит: считать нечего.";
    PHYSICS_NOT_WHOLE = "physics.not_whole", "Не хватает того, от чего зависит падение, и само оно не появится. Не записано ничего: без этого в файл легло бы другое падение. Чего и на каком клипе — в what и clip, почему — в why: not_started — за это никто не возьмётся, пока не попросят; failed — взялись, и не вышло; lost — готовое пропало с диска; file_missing — нет файла media, по картинке которого узнают форму.";
    PHYSICS_NOT_REMOVED = "physics.not_removed", "Файл с посчитанной физикой не удалился. Что именно случилось, говорит why.";
    PHYSICS_NEEDED_ELSEWHERE = "physics.needed_elsewhere", "Эта же сохранённая физика нужна и другому монтажу. Кому в этом проекте — в places (и коротко, номера веток, — в variants), каким соседним проектам — в projects. Удалить её всё равно: прислать question из этого отказа в поле agreed.";
    PHYSICS_CHANGED = "physics.changed", "Согласие удалить физику дали на другой вопрос: с тех пор монтаж или файлы стали другими. Не удалено ничего. Просят снова, без agreed.";
    PHYSICS_FOLDER_BUSY = "physics.folder_busy", "Папку с физикой рядом с проектом держит другое окно: оно ставит туда файл или прибирает. Обычно это доли секунды, и просьбу стоит повторить.";
    PHYSICS_NOT_BROUGHT = "physics.not_brought", "Физику рядом с прежним файлом проекта не прочесть, и к новому она не доехала. Прежняя цела, а попробовать ещё раз можно: physics.move.";
    NOTHING_WAITS = "cache.nothing_waits", "Просьбы с таким номером нет: она исполнена, снята, или открыли другой проект. Живые называет cache.waiting.";

    // Службы: файлы и речь.
    CAPTIONS_NONE = "captions.none", "В этом монтаже нет ни одного субтитра, который видит зритель: писать в файл нечего.";
    CACHE_HELD = "cache.held", "На эти полки прямо сейчас пишут и не отпускают их: на них ничего не тронуто. Какие — held.";
    CACHE_IN_EXPORT = "cache.in_export", "Идёт экспорт, и всё названное нужно ему: after_export. Что можно очистить и сейчас — now.";
    CACHE_NOT_CLEARED = "cache.not_cleared", "Стереть удалось не всё: часть файлов кеша не отдаёт диск. Сколько стёрли — freed.";
    MEDIA_FILE_CLOSED = "media.file_closed", "Открыть этот файл системе не разрешено.";
    MEDIA_NOT_A_FILE = "media.not_a_file", "Под этим именем не файл, а папка, труба или устройство.";
    MEDIA_FILE_TOO_LARGE = "media.file_too_large", "Файл слишком велик: такие читают целиком, и предел в байтах назван в most.";
    MEDIA_FILE_RESTLESS = "media.file_restless", "Файл меняется чаще, чем на него смотрят, и прочесть его не выходит. Обновится он, когда успокоится.";
    MEDIA_DISK_SILENT = "media.disk_silent", "Диск, на котором лежит файл, не отвечает.";
    MEDIA_NO_FILE = "media.no_file", "Перечитывать нечего: эта вещь сделана в редакторе, а не взята из файла.";
    MEDIA_IS_TEMPLATE = "media.is_template", "Это шаблон графики: в проект он не ложится. На полку его кладёт shelf.import, полка templates.";
    MEDIA_ONE_PICTURE = "media.one_picture", "Картинка у частиц одна: с for называют один файл.";
    MEDIA_NOT_A_PICTURE = "media.not_a_picture", "Картинкой частиц становится картинка или видео, а не рисунок SVG и не таблица.";
    MEDIA_NOT_WANTED = "media.not_wanted", "Пока файл читали, того, для чего его просили, не стало.";
    DRAWING_UNREADABLE = "drawing.unreadable", "Файл — не рисунок SVG, или нарисовать в нём нечего. Что с ним не так, сказано в why.";
    TABLE_UNREADABLE = "table.unreadable", "Таблица не прочиталась. Что с ней не так, сказано в why.";
    SPEECH_MODEL_MISSING = "speech.model_missing", "Слушать нечем: моделей на этом компьютере нет. Готовый вход для models.fetch — в fetch, сколько качать — в bytes.";
    SPEECH_NOT_RUN = "speech.not_run", "Нейросеть не пошла на видеокарте: не хватило памяти или карты нет. Закройте то, что её занимает, или выберите модель поменьше.";
    SPEECH_STOPPED = "speech.stopped", "Слушать велели перестать: speech.stop. Расслышанное осталось.";
    VOICE_NOT_CLEANED = "voice.not_cleaned", "У этого клипа очистка голоса выключена или голоса из файла у него нет. Включает её clip.set_voice_care.";
    TABLE_IS_WORKBOOK = "table.is_workbook", "Книги электронных таблиц не читаются. Сохраните её как CSV и ввезите этот файл.";

    // Чёрный ящик.
    RECORDING_OFF = "recording.off", "Чёрный ящик выключен, и рассказать ему нечего.";
    INCIDENT_GONE = "incident.gone", "Такого происшествия нет: не было или его уже вытеснили новые.";
    INCIDENT_STILL_RECORDING = "incident.still_recording", "Время после беды ещё идёт: рассказ будет через несколько секунд.";
    INCIDENT_NO_ROOM = "incident.no_room", "Закрепить происшествие негде: место занято прежними. Освободить их может владелец.";
    CAPTURE_GONE = "capture.gone", "Такого снимка у происшествия нет или попросили его не тем именем. Имена и номера — в diagnostics.captures.";
    REPORT_FAILED = "report.failed", "Отчёт не записался. Подробности видит владелец.";
    INCIDENT_ON_DISK = "incident.on_disk_only", "Память выключена, и записи о том времени лежат только в файлах.";

    // Настройки программы.
    SETTING_UNKNOWN = "settings.unknown", "Настройки с таким именем нет. Имена перечисляет settings.list.";
    SETTING_CLOSED = "settings.owner_only", "Эту настройку видит и меняет только владелец в своём окне: она открывает доступ, решает, что программа запишет на диск или сотрёт, следит за работой или требует прочитать предупреждение.";
    SETTING_WRONG_VALUE = "settings.wrong_value", "У этой настройки таких значений не бывает. Каким бывает значение, говорит schema в settings.list.";
    SETTING_TOO_LARGE = "settings.too_large", "Столько текста или строк настройка не держит.";
    SETTING_OUT_OF_RANGE = "settings.out_of_range", "Число за пределами настройки. Пределы рядом, в least и most.";
    SETTINGS_MOVED_ON = "settings.moved_on", "После версии, которую назвал клиент, кто-то уже менял эти же настройки. Их надо перечитать.";
    SETTING_FOLDER = "settings.folder_not_usable", "Такой папки нет, или писать в неё нельзя.";
    SETTINGS_FILE_DAMAGED = "settings.file_damaged", "Файл настроек не разобрать, и трогать его программа не стала. Перемена действует, но в файл попадёт, только когда его починят.";
    SETTINGS_FILE_NEWER = "settings.file_newer", "Файл настроек записала более новая программа, и трогать его эта не стала. Перемена действует до закрытия.";
    SETTINGS_NOT_WRITTEN = "settings.not_written", "Файл настроек пока не записался. Перемена действует, запись повторят.";

    // Личные полки.
    SHELF_ITEM_UNKNOWN = "shelf.item_unknown", "Такой вещи на полке нет. Что на ней лежит, говорит shelf.list.";
    SHELF_NAME_TAKEN = "shelf.name_taken", "Под этим именем на полке уже лежит другое, и оно цело. Назовите иначе или скажите if_exists, что делать.";
    SHELF_MOVED_ON = "shelf.moved_on", "После версии, которую назвал клиент, эту вещь на полке уже меняли. Её надо перечитать.";
    SHELF_CANNOT = "shelf.cannot", "Эта полка так не умеет. Что она умеет, говорит can в shelf.list без имени полки.";
    SHELF_BAD_NAME = "shelf.bad_name", "Такого имени у вещи быть не может: оно пустое, слишком длинное или не годится этой полке.";
    SHELF_NOTHING_TO_TAKE = "shelf.nothing_to_take", "В этом месте монтажа нет того, что кладут на такую полку.";
    SHELF_FILE_DAMAGED = "shelf.file_damaged", "Файл полки не разобрать, и трогать его программа не стала: в нём может быть чужая работа. Полка заработает, когда его починят.";
    SHELF_NOT_WRITTEN = "shelf.not_written", "На диск не легло, и полка осталась прежней. Вид беды сказан в why.";
    SHELF_NOT_READ = "shelf.not_read", "Полку или вещь на ней сейчас не прочитать. Вид беды сказан в why.";
    SHELF_NOWHERE = "shelf.nowhere", "Держать эту полку негде: личной папки у программы нет.";
    SHELF_WRONG_FILE = "shelf.wrong_file", "Файл не тот, какие лежат на этой полке, или испорчен. Что с ним не так, сказано в why.";

    // Файл проекта.
    PROJECT_UNSAVED = "project.unsaved", "В проекте есть то, чего нет в файле. Сначала project.save или согласие это потерять: unsaved = discard и work — версия работы из situation, которую вы видели (в отказе она тоже названа). Сделали после неё ещё что-то — нужно новое согласие.";
    PROJECT_NO_KEPT_COPY = "project.no_kept_copy", "Копий несохранённой работы от прошлых запусков нет, или владелец о них уже знает.";
    PROJECT_NOT_NAMED = "project.not_named", "Проект ещё не записывали. Имя файла даёт project.save_as.";
    FILE_BUSY = "file.busy", "Файл проекта сейчас пишут.";
    FILE_EXISTS = "file.exists", "Такой файл уже есть. Записать поверх него: if_exists = replace. Если занято несколько имён одного заказа, они названы в files.";
    FILE_WRONG_NAME = "file.wrong_name", "Имя файла проекта кончается на .fcreator.";
    FILE_NOT_WRITTEN = "file.not_written", "Файл не записался. Прежний цел.";
    /// Что с этим делать, решает человек или тот, кто просил: ядро чужой работы не затирает.
    FILE_CHANGED_OUTSIDE = "file.changed_outside", "Файл проекта с тех пор изменила другая программа. Он цел, а работа осталась в памяти. Записать поверх: project.save_as в этот же файл с if_exists = replace; взять то, что в файле: project.open.";
    FILE_OPEN_ELSEWHERE = "file.open_elsewhere", "Этот файл открыт в другом окне или в службе, и пишет в него оно. Здесь проект можно сохранить под другим именем: project.save_as.";
    FILE_LOCK_UNREADABLE = "file.lock_unreadable", "Рядом с файлом лежит замок другого пользователя, и прочесть его нельзя: возможно, проект открыт у него. Здесь его можно сохранить под другим именем: project.save_as.";
    FILE_NOT_READ = "file.not_read", "Файл не прочитался. Открытый проект прежний.";
    WINDOW_BUSY = "window.busy", "Окно редактора занято: не взялось за просьбу вовремя, расстаётся с проектом, или занят человек — чем, сказано в doing. Ничего не сделано, просьбу можно повторить.";

    // Окно редактора и показ.
    WINDOW_ABSENT = "window.absent", "Редактор запущен без окна: указывать и проигрывать здесь негде.";
    WINDOW_NOT_READY = "window.not_ready", "Окно ещё не показало ни одного кадра. Повторить немного позже.";
    WINDOW_OTHER_VARIANT = "window.other_variant", "Этого объекта в этой ветке нет, он есть в другой. Где он, сказано в place: назовите это место в просьбе.";
    WINDOW_OTHER_MONTAGE = "window.other_montage", "Этот объект стоит в другом монтаже. Где он, сказано в place: назовите это место в просьбе.";
    WINDOW_CANNOT_POINT = "window.cannot_point", "Указать можно на клип, переход, маркер, правку, маску, булавку, зону, силу, отслеженный предмет и таблицу.";
    WINDOW_CONTROL_HIDDEN = "window.control_hidden", "Сделать это сейчас можно, но управления не видно: его панель закрыта, раздел свёрнут или прокручен, или оно в меню. Где оно бывает, сказано в panels.";
    WINDOW_NO_CONTROL = "window.no_control", "В окне такого управления не бывает: действие есть только у программ.";
    WINDOW_NOT_IN_PANEL = "window.not_in_panel", "В названной панели такого управления не бывает. Где оно бывает, сказано в panels.";
    WINDOW_MOVED = "window.moved", "Пока просьба шла, человек открыл в окне другое место: нынешнее — в place. Ничего не сделано.";
    WINDOW_HIDDEN = "window.hidden", "Окно редактора свёрнуто или целиком закрыто другими: человек не увидел бы, что микрофон включён. Попросите его открыть окно.";
    WINDOW_UNCONFIRMED = "window.unconfirmed", "Драйвер видеокарты не подтверждает, что именно на экране, и доказать, что человек увидел, кто включает микрофон, нечем. Программам микрофон здесь не открывают; сам человек пишет голос как обычно.";
    VOICE_NAME_HIDDEN = "voice.name_hidden", "Имя программы не поместилось на плашке записи, а без него человек не узнал бы, кто включает микрофон. Попросите его увеличить окно или дать программе имя короче.";
    VOICE_TOO_LATE = "voice.too_late", "Человек увидел, кто включает микрофон, но диск или устройство заняли больше voice.seen_within_seconds, и судить по тому показу уже нельзя. Микрофон не включали. Просьбу можно повторить.";
    VOICE_NO_PLACE = "voice.no_place", "Записи голоса негде лежать: проект ещё не сохранён, а личной папки у программы нет.";
    VOICE_NOT_PLACED = "voice.not_placed", "Голос записан, а на монтаж не встал: документ отказал. Файл остался в папке записей.";
    VOICE_ANOTHER_RECORDING = "voice.another_recording", "Под этим именем лежит уже не та запись, которую нашли: её никто не показывал, и она осталась на месте. Найдите её заново и спросите ещё раз.";
    PLAYER_NO_DEVICE = "player.no_device", "Проигрывателя нет: видеокарта не открылась, или окно закрывается.";
    PLAYER_NOT_LOADED = "player.not_loaded", "Монтаж в проигрыватель ещё не загружен. Повторить немного позже.";
    PLAYER_NOTHING_TO_PLAY = "player.nothing_to_play", "Играть нечего: монтаж пуст, или в эту сторону от названного места ничего нет.";
    PLAYER_SPEED = "player.no_such_speed", "Такой скорости у показа не бывает. Пределы — в least и most, назад играют с тем же числом и минусом.";
    SPEECH_NOT_HEARD = "speech.not_heard", "Речь монтажа ещё не расслышана целиком: слов в ней не найти. Слушает её speech.transcribe или человек, кнопкой в окне.";
    SPEECH_NO_WORDS = "speech.no_words", "В этом отрезке никто не говорит.";

    // Работы.
    JOB_QUEUE_FULL = "job.queue_full", "Очередь работ этого клиента полна.";
    JOB_SERIES_TOO_LONG = "job.series_too_long", "Столько работ в одном заказе не бывает. Предел назван в most: закажите несколькими просьбами.";
    JOB_INPUT_RESERVED = "job.input_reserved", "Этим именем среди входов работы ядро зовёт сам проект. Входу службы нужно другое.";
    JOB_WAITS_FOR_LATER = "job.waits_for_later", "Работа заказа ждёт той, что стоит в нём позже или самой себя. Ждать можно только названных раньше.";
    JOB_TARGET_CHANGED = "job.target_changed", "То, что работа заменила бы своим, после просьбы поправили, убрали или отменили. Сделанное осталось, а что именно — названо в changed. Нужно всё равно — попросите заново.";
    JOB_FORGOTTEN = "job.forgotten", "Работа была, но её итог уже забыт.";
    JOB_NOT_CANCELLABLE = "job.not_cancellable", "Такую работу не отменить.";
    JOB_SILENT = "job.silent", "Работа слишком долго не подавала признаков жизни, и её остановили: чаще всего молчит диск или сеть. Сколько она молчала, говорит seconds.";
    JOB_IS_OVER = "job.is_over", "Работа уже закончена.";
    JOB_NOT_READY = "job.not_ready", "Работа ещё ждёт других.";
    JOB_WRONG_STATE = "job.wrong_state", "Из этого состояния работу так не перевести.";
    JOB_DEPENDENCY_FAILED = "job.dependency_failed", "Не получилась работа, на которой стоит эта.";
    JOB_TIME_LIMIT = "job.time_limit", "У работы вышло время.";
    JOB_MEMORY_LIMIT = "job.memory_limit", "Работа заняла больше памяти, чем ей дали.";
    JOB_EXECUTOR_LOST = "job.executor_lost", "Исполнитель работы пропал, не сказав, чем кончилось.";

    // Аренды.
    LEASE_DELIVERY = "lease.delivery", "Этим путём подключение ресурсов не отдаёт.";
    LEASE_TOO_MANY = "lease.too_many", "Клиент держит столько ресурсов, сколько можно.";
    LEASE_TOO_LARGE = "lease.too_large", "Ресурс не помещается в память, которую клиенту дали.";
    LEASE_ROOM_TAKEN = "lease.room_taken", "Память, которую владелец отвёл всем клиентам вместе, занята.";
    LEASE_LARGER_THAN_TOLD = "lease.larger_than_told", "Ресурс вышел больше, чем программа обещала, и отдавать его нельзя.";
    LEASE_OVER = "lease.over", "Такой аренды у клиента нет или она закончилась.";
}

/// Все причины отказа, какие клиент может встретить: и ядра, и документа, и языка.
pub fn dictionary() -> BTreeMap<String, String> {
    let all: [&[Reason]; 2] = [operations::reasons::ALL, ALL];
    let all = all.into_iter().flatten();
    all.map(|own| (own.name.to_owned(), own.meaning.to_owned()))
        .collect()
}
