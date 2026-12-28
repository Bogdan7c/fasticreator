//! Постоянные имена причин отказа. Клиент сравнивает имя, а не фразу, поэтому переименовать причину — изменить язык.

/// Причина и что она значит. Список целиком едет в файл схемы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reason {
    pub name: &'static str,
    pub meaning: &'static str,
}

/// Заводит причины и их список. Имени без объяснения в нём не бывает.
#[macro_export]
macro_rules! reasons {
    ($($(#[$note:meta])* $name:ident = $text:literal, $meaning:literal;)+) => {
        $($(#[$note])* pub const $name: &str = $text;)+

        /// Все причины этого словаря.
        pub const ALL: &[$crate::reasons::Reason] =
            &[$($crate::reasons::Reason { name: $text, meaning: $meaning }),+];
    };
}

reasons! {
    // Разбор присланного.
    OPERATION_UNKNOWN = "operation.unknown", "Операции с таким именем нет.";
    VALUE_UNREADABLE = "value.unreadable", "Значение не похоже на то, что здесь ждут.";
    VALUE_WRONG_TYPE = "value.wrong_type", "Значение другого типа.";
    VALUE_OUT_OF_RANGE = "value.out_of_range", "Число вне допустимого.";
    VALUE_WRONG_LENGTH = "value.wrong_length", "В списке не столько значений, сколько нужно.";
    VALUE_UNKNOWN_NAME = "value.unknown_name", "Такого имени в списке допустимых нет.";
    VALUE_NOT_FINITE = "value.not_finite", "Не число или бесконечность.";
    FIELD_UNKNOWN = "field.unknown", "Такого поля у операции нет.";
    FIELD_MISSING = "field.missing", "Обязательное поле не названо.";
    FIELD_NOT_HERE = "field.not_here", "Поле верное, но здесь ему не место: у такого вида вещей его не бывает.";
    MEASURE_UNKNOWN = "measure.unknown", "Меру не назвали, а снять её не с чего: в этот момент у клипов ничего не видно.";
    OBJECT_UNREADABLE = "object.unreadable", "Имя объекта не разобралось.";
    OBJECT_WRONG_KIND = "object.wrong_kind", "Назван объект другого вида.";
    PART_UNKNOWN = "part.unknown", "У объекта такого вида нет части с таким именем.";
    CREATED_UNKNOWN = "created.unknown", "Ни одна прежняя команда пакета так своё не назвала.";
    CREATED_NOT_THERE = "created.not_there", "Команда с таким именем не создала объекта этого вида.";
    CREATED_NAME_TAKEN = "created.name_taken", "Имя созданного в этом пакете уже занято.";
    KNOB_UNKNOWN = "knob.unknown", "Такой ручки здесь нет.";
    KNOB_VALUE_WRONG = "knob.value_wrong", "Значение не того вида, какой нужен этой ручке.";
    RECORD_BROKEN = "record.broken", "Запись в формате проекта испорчена.";
    RECORD_TOO_NEW = "record.too_new", "Запись сделана более новой версией программы.";
    NAME_EMPTY = "name.empty", "Имя пустое.";
    PACKAGE_EMPTY = "package.empty", "В пакете нет ни одной команды.";

    // Место правки.
    SEQUENCE_GONE = "place.sequence_gone", "Монтажа, в котором просили править, больше нет.";
    LOOK_GONE = "place.look_gone", "Вида графики, в котором просили править, больше нет.";
    FORMAT_GONE = "place.format_gone", "Формата кадра, в котором просили править, больше нет.";

    // Эффекты и цвет.
    EFFECT_UNKNOWN = "effect.unknown", "Эффекта с таким именем нет ни у программы, ни в проекте.";
    EFFECT_CODE_BROKEN = "effect.code_broken", "Описание эффекта не разобралось.";
    EFFECT_NOT_FOUND = "effect.not_found", "Правки с таким номером у клипа нет.";
    EFFECT_PLACE_NOT_FOUND = "effect.place_not_found", "Соседа, возле которого просили поставить правку, нет.";
    EFFECT_HAS_NO_CODE = "effect.has_no_code", "Кода у этой правки нет: это таблица цвета или эффект, от которого осталось одно имя.";
    EFFECT_UNSUPPORTED = "effect.unsupported", "Такому клипу эта правка не подходит.";
    EFFECT_FOLDER_NOT_FOUND = "effect_folder.not_found", "Папки правок с таким номером нет.";
    LUT_UNKNOWN = "lut.unknown", "Таблицы цвета с таким отпечатком в проекте нет.";
    LUT_BROKEN = "lut.broken", "Числа таблицы цвета не складываются в таблицу.";
    LUT_EXPECTED = "lut.expected", "Действие относится к таблице цвета, а выбран другой эффект.";

    // Файлы.
    MEDIA_NOT_FOUND = "media.not_found", "Файла с таким номером в библиотеке нет.";
    MEDIA_IN_USE = "media.in_use", "Файл стоит на таймлайне.";
    MEDIA_HAS_NO_PICTURE = "media.has_no_picture", "У файла нет картинки.";
    MEDIA_HAS_NO_STREAM = "media.has_no_stream", "Такого потока в файле нет.";
    MEDIA_NAME_EMPTY = "media.name_empty", "Имя файла пустое.";
    MEDIA_PATH_EMPTY = "media.path_empty", "Путь к файлу пустой.";
    MEDIA_HAS_NO_LENGTH = "media.has_no_length", "Длина файла нулевая.";
    MEDIA_HAS_NO_STREAMS = "media.has_no_streams", "У файла нет ни картинки, ни звука.";
    MEDIA_FRAME_WITHOUT_PICTURE = "media.frame_without_picture", "Размер кадра назван у файла без картинки.";
    MEDIA_NUMBER_TAKEN = "media.number_taken", "Файл с таким номером уже есть.";
    MEDIA_TOO_SHORT = "media.too_short", "Клип выходит за конец файла.";
    SPEECH_FIX_EMPTY = "speech.fix_empty", "Исправление без текста или с пустым отрезком.";

    // Дорожки и место на таймлайне.
    TRACK_NOT_FOUND = "track.not_found", "Дорожки с таким номером нет.";
    TRACK_LOCKED = "track.locked", "Дорожка заперта.";
    TRACK_WRONG_KIND = "track.wrong_kind", "Клип такого вида на эту дорожку не встаёт.";
    SPOT_TAKEN = "spot.taken", "Место занято другим клипом.";
    TIME_OUT_OF_RANGE = "time.out_of_range", "Момент выходит за пределы таймлайна.";
    TIME_NEGATIVE = "time.negative", "Момент раньше начала.";
    RANGE_EMPTY = "range.empty", "Конец отрезка не позже начала.";
    GAP_NOT_HERE = "gap.not_here", "Под этой точкой дорожки нет пустого места между клипами.";
    CUT_NOT_HERE = "cut.not_here", "После этого клипа ничего не вырезано.";
    RANGES_OUT_OF_ORDER = "range.out_of_order", "Отрезки идут не по порядку или заходят друг на друга.";
    RANGE_NOTHING_TO_CUT = "range.nothing_to_cut", "В выделенном времени нечего вырезать.";

    // Клипы.
    CLIP_NOT_FOUND = "clip.not_found", "Клипа с таким номером нет.";
    CLIP_SOURCE_BEFORE_START = "clip.source_before_start", "Клип начинается раньше начала материала.";
    CLIP_SPLIT_OUTSIDE = "clip.split_outside", "Точка разреза вне клипа.";
    CLIP_TRIM_OUTSIDE = "clip.trim_outside", "Край ушёл бы за другой край клипа.";
    CLIP_TOO_SHORT = "clip.too_short", "С такой скоростью от клипа не осталось бы и кадра.";
    CLIPS_NOT_ADJACENT = "clip.not_adjacent", "Клипы не стоят встык.";
    CLIP_NOTHING_TO_SLIP = "clip.nothing_to_slip", "У клипа нет материала, который можно сдвинуть.";
    CLIP_NO_ROOM_TO_TRIM = "clip.no_room_to_trim", "Кончился материал или место.";
    CLIP_NOT_TEXT = "clip.not_text", "Клип — не титр.";
    CLIP_NOT_CAPTION = "clip.not_caption", "Клип — не субтитр из речи.";
    CLIP_NOT_SHAPE = "clip.not_shape", "Клип — не фигура.";
    CLIP_NOT_GROUP = "clip.not_group", "Клип — не группа.";
    CLIP_NOT_COMPOUND = "clip.not_compound", "Клип — не графика.";
    CLIPBOARD_EMPTY = "clipboard.empty", "Копировать нечего.";
    CLIPBOARD_NO_EFFECTS = "clipboard.no_effects", "У скопированного клипа нет правок картинки.";
    LINK_NOT_FOUND = "link_group.not_found", "Связанных между собой клипов с таким номером нет.";
    LINK_NEEDS_TWO = "link.needs_two", "Связывают хотя бы два клипа.";
    LINK_SAME_TRACK = "link.same_track", "Связанные клипы лежат на одной дорожке.";
    LINK_TRIM_UNSUPPORTED = "link.trim_unsupported", "Связанным клипам такую подрезку не сделать.";
    LINK_TRACK_LOCKED = "link.track_locked", "Связанный клип лежит на запертой дорожке.";

    // Титры, фигуры, семья клипов.
    TEXT_RANGE_WRONG = "text.range_wrong", "Отрезок не лежит внутри текста или режет букву.";
    SHAPE_UNRELATED = "shape.unrelated", "У фигур этих видов нет общих ручек.";
    PARENT_REJECTED = "parent.rejected", "Клип не может принадлежать этому.";
    MATTE_REJECTED = "matte.rejected", "Этой картинкой клип не вырезать.";
    PIN_NOT_FOUND = "pin.not_found", "Такой булавки у клипа нет.";
    ZONE_NOT_FOUND = "zone.not_found", "Такой зоны у копий нет.";
    FORCE_NOT_FOUND = "force.not_found", "Такой силы у частиц нет.";
    PIN_REJECTED = "pin.rejected", "Приколоть нечего, такой булавки нет или их уже слишком много.";
    COPIES_REJECTED = "copies.rejected", "Повторять нечего: своей картинки у клипа нет.";
    COPIES_GUIDE_REJECTED = "copies.guide_rejected", "По этому клипу копии не поставить: он не фигура.";
    COPIES_TOO_MANY_ZONES = "copies.too_many_zones", "Больше зон у копий не бывает.";
    PHYSICS_REJECTED = "physics.rejected", "Такому клипу физика не подходит, или в этой роли он участвовать не может.";
    PARTICLES_ABSENT = "particles.absent", "У клипа нет частиц.";
    PARTICLES_CLIP_REJECTED = "particles.clip_rejected", "Из этого клипа частицам лететь неоткуда, или он не годится им в картинки.";
    PARTICLES_TOO_MANY_FORCES = "particles.too_many_forces", "Больше сил у частиц не бывает.";
    GROUP_NOTHING_VISIBLE = "group.nothing_visible", "Среди выбранного нет ничего, что видно в кадре.";
    LAYER_NOTHING_BENEATH = "layer.nothing_beneath", "Под слоем нет ничего, что он мог бы изменить.";
    LAYER_ON_MAIN_TRACK = "layer.on_main_track", "Главная дорожка — самая нижняя: слою под ней менять нечего.";

    // Маски, движения, ручки.
    MASK_NOT_FOUND = "mask.not_found", "Маски с таким номером нет.";
    MASK_NEEDS_PICTURE = "mask.needs_picture", "Маска ограничивает картинку, а у клипа только звук.";
    MASK_SHAPE_WRONG = "mask.shape_wrong", "Маске такой фигуры это не подходит: из этих точек контура не построить, или своего места у неё нет.";
    MOTION_NOT_FOUND = "motion.not_found", "Движения с таким номером нет.";
    MOTION_REJECTED = "motion.rejected", "Такое движение клипу не подходит.";
    LEAD_REJECTED = "lead.rejected", "Эта ручка не может вести ту.";
    FORMULA_REJECTED = "formula.rejected", "В формуле ошибка, её ссылка пропала или сама зависит от этой ручки.";
    KEY_NOT_FOUND = "key.not_found", "Ключа в этот момент нет.";
    KEY_PLACE_TAKEN = "key.place_taken", "В этот момент уже стоит другой ключ.";
    KEY_OUTSIDE_CLIP = "key.outside_clip", "Момент лежит за краем клипа.";
    KNOB_NOT_ANIMATED = "knob.not_animated", "У клипа нет такой ручки, или она не анимируется.";
    TRACKED_OBJECT_NOT_FOUND = "tracked_object.not_found", "Отслеженного предмета с таким номером нет.";
    FOLLOW_REJECTED = "follow.rejected", "Такой клип или маска за этим предметом ехать не могут.";

    // Графика, таблицы, форматы.
    COMPOUND_NOT_FOUND = "compound.not_found", "Графики с таким номером нет.";
    COMPOUND_IN_USE = "compound.in_use", "Графика стоит на таймлайне.";
    COMPOUND_IS_OPEN = "compound.is_open", "Графика сейчас открыта сама.";
    COMPOUND_NAME_EMPTY = "compound.name_empty", "Имя графики пустое.";
    COMPOUND_INTO_ITSELF = "compound.into_itself", "Графика оказалась бы внутри самой себя.";
    COMPOUND_RETIMED = "compound.retimed", "Разобрать можно только графику с обычной скоростью и направлением.";
    LOOK_NOT_FOUND = "look.not_found", "Такого вида у графики нет.";
    LOOKS_DIFFER = "look.clips_differ", "В одном из видов эти клипы другие: в новой графике их значения пропали бы.";
    FORMAT_NOT_FOUND = "format.not_found", "Такого формата кадра в проекте нет.";
    OUTSIDE_KNOB_NOT_FOUND = "outside.knob_not_found", "Такой ручки графика наружу не показывает, или вынести её нельзя.";
    CHART_NO_NUMBERS = "chart.no_numbers", "В таблице нет ни одного числа, по которому можно рисовать.";
    TABLE_NOT_FOUND = "table.not_found", "Таблицы с таким номером нет.";
    TABLE_FOLLOWS_FILE = "table.follows_file", "Таблица идёт за файлом: правку руками он затёр бы.";
    TABLE_CELL_NOT_FOUND = "table.cell_not_found", "Такой строки или колонки в таблице нет.";
    TABLE_FULL = "table.full", "Больше ячеек таблица не вмещает.";

    // Инструменты и ноты.
    INSTRUMENT_NOT_FOUND = "instrument.not_found", "Инструмента с таким номером нет, или в паттерне их несколько, а чья нота, не сказано.";
    INSTRUMENT_UNKNOWN = "instrument.unknown", "Инструмента с таким именем у программы нет.";
    PATTERN_NOT_FOUND = "pattern.not_found", "Паттерна с таким номером нет.";
    PATTERN_LENGTH_WRONG = "pattern.length_wrong", "Круга такой длины не бывает.";
    NOTE_NOT_FOUND = "note.not_found", "Ноты с таким номером в этом паттерне нет.";
    NOTE_REJECTED = "note.rejected", "Такую ноту не сыграть: конец не позже начала, она раньше начала паттерна, или высота и сила не те.";
    CLIP_NOT_INSTRUMENT = "clip.not_instrument", "Клип — не инструмент.";
    CLIP_PLAYS_HITS = "clip.plays_hits", "Клип отвечает на удары, а правка касается нот.";
    HITS_REJECTED = "hits.rejected", "Удары этого клипа не слышны: в физике он не участвует, или высота и длина ответа не те.";
    MUSIC_WRONG = "music.wrong", "Такого темпа, размера или лада не бывает.";

    // Переходы и маркеры.
    TRANSITION_NOT_FOUND = "transition.not_found", "Перехода с таким номером нет.";
    TRANSITION_JOINT_WRONG = "transition.joint_wrong", "Здесь нет склейки или края, на котором мог бы стоять переход.";
    TRANSITION_PLACE_TAKEN = "transition.place_taken", "На этом месте уже стоит переход.";
    TRANSITION_KIND_WRONG = "transition.kind_wrong", "Этот эффект — не переход.";
    TRANSITION_NO_MATERIAL = "transition.no_material", "На такую длину перехода не хватает материала.";
    MARKER_NOT_FOUND = "marker.not_found", "Маркера с таким номером нет.";
    MARKER_FRAME_TAKEN = "marker.frame_taken", "На этом кадре уже стоит маркер.";
    MARKER_NAME_TOO_LONG = "marker.name_too_long", "Имя маркера слишком длинное.";

    // Настройки.
    FRAME_SIZE_ZERO = "settings.frame_size_zero", "Сторона кадра нулевая.";
    FRAME_RATE_ZERO = "settings.frame_rate_zero", "Частота кадров нулевая.";
    AUDIO_FORMAT_ZERO = "settings.audio_format_zero", "Частота звука или число каналов нулевые.";
    SPEED_WRONG = "speed.wrong", "Такой скорости не бывает, или точки кривой не складываются.";

    // Каким стал документ после всего пакета. Остальные его правила зовутся так же, как отказы отдельных команд.
    CLIPS_OUT_OF_ORDER = "track.clips_out_of_order", "Клипы дорожки идут не по времени.";
    MATERIAL_MISSING = "clip.material_missing", "Файла, потока или графики, которые клип показывает, в проекте нет.";
    PATH_AND_AXES = "clip.path_and_axes", "Место клипа ведут сразу путь и отдельные оси.";
    FOLDER_TORN = "effects.folder_torn", "Папка правок разорвана чужой правкой или осталась пустой.";
    TOO_MANY_MARKS = "clip.too_many_marks", "Булавок, зон или сил на клипе больше, чем бывает.";
    TIE_LOST = "clip.tie_lost", "Клип держится за другой, которого рядом нет.";
    TIE_CIRCLE = "clip.tie_circle", "Клипы держатся друг за друга по кругу. Круг бывает и через звук: удар, инструмент на него ответил, а под этот звук движется само тело.";
    OBJECT_LOST = "clip.object_lost", "Клип, маска или линия идут за предметом, которого в проекте нет.";
    TRANSITION_MISPLACED = "transition.misplaced", "Переход стоит не на склейке, длиннее своих клипов или делит склейку с другим.";
    MARKERS_TOGETHER = "marker.same_moment", "Два маркера в одной точке.";
    COMPOUND_EMPTY = "compound.empty", "У графики нет длины или содержимого.";
    LOOK_ASTRAY = "look.astray", "Вид графики помнит клип, которого в ней нет или который стоит уже иначе.";
    NUMBER_TWICE = "object.number_twice", "Одним номером названы двое.";
    NUMBER_NOT_ISSUED = "object.number_not_issued", "Такого номера проект ещё не выдавал.";

    // Ход работы.
    ANSWER_NOT_READY = "answer.not_ready", "Нужное правке ещё не посчитано. Повторить можно, когда расчёт ответит.";
    GESTURE_OPEN = "gesture.open", "Идёт жест: сначала его заканчивают.";
    GESTURE_ABSENT = "gesture.absent", "Показывать пробную правку негде: жест не открыт.";
    NUMBERS_TAKEN = "numbers.taken", "Документ успел измениться: правку надо посчитать заново.";

    // Чтение и пробы.
    TARGET_MISSING = "target.missing", "В этом месте нет объекта, к которому операция относится.";
    READING_UNKNOWN = "reading.unknown", "Такого чтения нет.";
    PAGE_BROKEN = "page.broken", "Продолжение списка не разобралось.";
}
