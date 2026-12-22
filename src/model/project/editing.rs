//! Монтажные команды документа: единственные места, где проект меняется изнутри.
//! Порядок один для всех команд: сначала проверки (существование, блокировка, время,
//! совместимость вида), и только потом запись. Отказ не оставляет частичных изменений.
//! Текстов для пользователя здесь нет: причины отказа типизированы и переводятся в UI.

use crate::model::project::NewTrackPlace;
// Импортируем стиль клипа: правки свойств приходят готовым значением.
use crate::model::clip_style::ClipStyle;
// Импортируем типизированные keyframe-параметры: команды не знают о полях хранения дорожки.
use crate::model::keyframe::{KeyframeInterpolation, KeyframeParameter};
// Импортируем причину отказа модели: добавление источника тоже проверяется.
use crate::model::error::ModelError;
// Импортируем устойчивые идентификаторы документа.
use crate::model::ids::{ClipId, LinkGroupId, MarkerId, MediaId, TrackId};
// Импортируем маркер линейки и его причины отказа.
use crate::model::marker::{Marker, MarkerOpError, normalize_marker_name};
// Импортируем вид материала и описание источника: дорожка принимает только совместимые клипы.
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
// Импортируем настройки проекта: команда может заменить их целиком.
use crate::model::settings::ProjectSettings;
// Импортируем точное время и полуоткрытые интервалы.
use crate::model::time::{Time, TimeRange};

// Импортируем типы владельца документа из родительского модуля.
use super::{
    Clip, ClipContent, ClipEdge, ClipFades, ClipMotion, ClipOpError, ClipSpec, EditOutcome,
    Placement, Project, Speed, Track, TrackKind, TrackState,
};

// Реализация правок клипа: их зовёт только владелец документа.
impl Clip {
    // Меняем скорость, сохраняя диапазон источника.
    // Именно так работает монтаж: точка входа и выход из материала остаются теми же,
    // а длина клипа на таймлайне пересчитывается. `available` — сколько материала есть
    // у источника после точки входа: накопленное округление за его конец не выносится.
    fn set_speed(&mut self, speed: Speed, available: Option<Time>) {
        // Ключи выражены в clip-local времени, поэтому запоминаем прежнюю длительность.
        let old_duration = self.duration();
        // Запоминаем длительность источника до изменения записи.
        let used = self.source_range().duration();
        let source_duration = available.map_or(used, |available| used.min(available));
        // Новая длина на таймлайне: длительность источника, делённая на новую скорость.
        let timeline_duration = Self::length_for(source_duration, speed);
        // Считаем новый конец клипа от прежнего начала с насыщением на границе времени.
        let end = Time::from_ticks(
            self.start()
                .ticks()
                .saturating_add(timeline_duration.ticks()),
        );
        // Записываем скорость и длину вместе: порознь они противоречили бы друг другу.
        self.speed = speed;
        // Диапазон на таймлайне получает вычисленный конец.
        self.timeline = TimeRange::assume(self.timeline.start(), end);
        // Скорость сохраняет source range, но меняет timeline duration. Масштабируем ключи
        // пропорционально, чтобы форма анимации оставалась привязана к прогрессу клипа.
        self.keyframes
            .scale_to_duration(old_duration, self.duration(), &self.style);
    }

    // Заменяем геометрию клипа после обрезки края: диапазон и точка входа меняются вместе.
    pub(super) fn set_geometry(&mut self, timeline: TimeRange, source_start: Time) {
        // Новый диапазон на таймлайне уже проверен вызывающей командой.
        self.timeline = timeline;
        // Точка входа в материал сдвинулась вместе с границей клипа.
        self.source_start = source_start;
    }
}

// Реализация правок дорожки: список клипов держится в порядке времени.
impl Track {
    // Вставляем клип, сохраняя порядок дорожки по времени.
    // Сборка документа из файла пользуется тем же правилом порядка.
    pub(super) fn insert_clip(&mut self, clip: Clip) {
        // Новая запись меняет номера листьев и максимальные концы интервалов.
        self.invalidate_clip_intervals();
        // Ищем первый клип, который начинается позже нового.
        let later = self
            .clips
            .iter()
            .position(|existing| existing.start() > clip.start());
        // Вставляем перед найденным клипом либо в конец дорожки.
        match later {
            // Нашли более поздний клип: встаём перед ним.
            Some(position) => self.clips.insert(position, clip),
            // Все клипы начинаются раньше: новый идёт в конец.
            None => self.clips.push(clip),
        }
    }

    // Находим позицию клипа в списке дорожки.
    fn position_of(&self, clip_id: ClipId) -> Option<usize> {
        // Позиция нужна только для удаления и правок внутри владельца.
        self.clips.iter().position(|clip| clip.id() == clip_id)
    }

    // Забираем клип из дорожки и возвращаем его владельцу документа.
    fn take_clip(&mut self, clip_id: ClipId) -> Option<Clip> {
        // Находим позицию и извлекаем клип, чтобы не работать с двумя заимствованиями.
        let position = self.position_of(clip_id)?;
        self.invalidate_clip_intervals();
        // Возвращаем извлечённый клип: вызывающий код решает, куда его положить.
        Some(self.clips.remove(position))
    }
}

// Реализация монтажных команд владельца документа.
impl Project {
    // Добавляем медиаисточник без файла и отдаём его идентификатор.
    //
    // Короткая форма для того случая, когда источника-файла ещё нет: так собирают материалы
    // наборы данных и тесты. Логика остаётся одна — [`Project::add_source`]: у неё проверки,
    // выдача идентификатора и запись в реестр, а здесь только удобное имя.
    pub fn add_media_source(
        &mut self,
        // Имя источника для библиотеки и подписей.
        name: &str,
        // Вид содержимого: видео или звук.
        kind: MediaKind,
        // Полная длительность источника.
        duration: Time,
    ) -> Result<MediaId, ModelError> {
        // Собираем описание без пути и уходим единственным путём добавления источника.
        self.add_source(MediaSourceSpec::new(
            name,
            MediaStreams::only(kind),
            duration,
        ))
    }

    // Добавляем пустую дорожку и отдаём её идентификатор.
    pub fn add_track(
        &mut self,
        // Тип новой дорожки.
        kind: TrackKind,
        // Подпись дорожки в заголовке.
        name: &str,
    ) -> TrackId {
        // Выдаём идентификатор дорожке.
        let id = self.ids.track();
        // Собираем пустую дорожку.
        let track = Track::new(id, kind, name);
        // Ставим дорожку в конец списка отображения.
        self.tracks.push(track);
        // Возвращаем идентификатор, чтобы дальше ставить на дорожку клипы.
        id
    }

    // Придумываем имя новой дорожки этого вида.
    //
    // Имя — содержимое документа, поэтому придумывает его модель, а не панель: так у него
    // одно место и один вид («V2», «A3», «T1»). Нумерация продолжает число дорожек того же
    // вида, а не ищет свободный номер: повтор имени безвреден, дорожки адресуются значениями.
    pub fn next_track_name(&self, kind: TrackKind) -> String {
        // У каждого вида дорожек своя буква в подписи.
        let prefix = match kind {
            // Видеодорожки называют V.
            TrackKind::Video => "V",
            // Текстовые дорожки называют T.
            TrackKind::Text => "T",
            // Звуковые дорожки называют A.
            TrackKind::Audio => "A",
        };
        // Считаем, сколько дорожек этого вида уже есть в документе.
        let count = self
            .tracks
            .iter()
            .filter(|track| track.kind() == kind)
            .count();
        // Следующий номер продолжает нумерацию с единицы.
        format!("{prefix}{}", count + 1)
    }

    // Ставим клип на новую дорожку нужного вида над указанной дорожкой.
    //
    // Так работает перескок клипа, которому не хватило места на главной дорожке: дорожка
    // и переезд — одна правка, поэтому в истории остаётся одна запись. Готовый переезд
    // отменяется как единое целое, и пустой дорожки после отмены не остаётся.
    pub fn move_clip_to_new_track(
        &mut self,
        // Клип, который переезжает.
        clip: ClipId,
        // Новое начало клипа на таймлайне.
        start: Time,
        // Дорожка, над которой встанет новая.
        place: NewTrackPlace,
    ) -> Result<TrackId, ClipOpError> {
        // Клип обязан существовать, а его дорожка — не быть заблокированной.
        let source = self.track_of_clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        // Заблокированную дорожку правки не трогают.
        if source.locked() {
            return Err(ClipOpError::TrackLocked);
        }
        // Вид новой дорожки задаёт материал клипа: текст живёт на текстовой дорожке.
        let kind = match self.media_kind_of(source.clip(clip).ok_or(ClipOpError::ClipNotFound)?) {
            // Видео и звук требуют дорожку своего вида.
            Ok(Some(kind)) => super::placement::track_kind_for(kind),
            // Текстовый клип требует текстовую дорожку.
            Ok(None) => TrackKind::Text,
            // Клип ссылается на исчезнувший источник.
            Err(error) => return Err(error),
        };
        // Якорная дорожка обязана существовать: над ней встанет новая.
        let position = self.new_track_index(place)?;
        // Имя новой дорожки придумывает модель: это содержимое документа.
        let name = self.next_track_name(kind);
        // Выдаём идентификатор новой дорожке.
        let track_id = self.ids.track();
        // Собираем дорожку и вставляем её прямо над якорной.
        self.tracks
            .insert(position, Track::new(track_id, kind, &name));
        // Переезд идёт обычной командой: проверки у него те же, что и у любого перемещения.
        match self.move_clip(clip, track_id, start) {
            // Переезд состоялся: дорожка остаётся в документе.
            Ok(_) => Ok(track_id),
            // Переезд не состоялся: убираем созданную дорожку, чтобы не оставлять мусор.
            Err(error) => {
                // Удаляем дорожку по идентификатору: она пуста, клипов в ней нет.
                self.tracks.retain(|track| track.id() != track_id);
                // Отдаём причину отказа как есть.
                Err(error)
            }
        }
    }

    // Добавляем клип на дорожку и отдаём его идентификатор.
    pub fn add_clip(
        &mut self,
        // Дорожка, на которую встаёт клип.
        track_id: TrackId,
        // Описание нового клипа.
        spec: ClipSpec,
    ) -> Result<ClipId, ClipOpError> {
        // Собираем клип до изменения документа: отказ не оставит частичных правок.
        let clip = Clip::from_spec(self.ids.clip(), spec);
        // Единый internal путь вставки сохраняет одинаковые проверки и для обычного клипа,
        // и для полной копии, которую подготовил модельный clipboard.
        self.insert_prepared_clip(track_id, clip)
    }

    /// Вставляет уже собранный клип, сохраняя его style, keyframes и effects.
    ///
    /// Метод намеренно виден только соседним модулям документа: UI не получает право собирать
    /// или менять внутренности `Clip`, а clipboard переиспользует все обычные проверки трека.
    pub(super) fn insert_prepared_clip(
        &mut self,
        track_id: TrackId,
        mut clip: Clip,
    ) -> Result<ClipId, ClipOpError> {
        // Неподвижная картинка — всегда стоп-кадр: её клип тянется на любую длину.
        let is_still = clip
            .media_source()
            .and_then(|source| self.media_source(source))
            .is_some_and(crate::model::media::MediaSource::is_still);
        if is_still {
            clip.motion = ClipMotion::Hold;
            clip.source_start = Time::ZERO;
        }
        // Проверяем содержимое: ссылку на источник и доступный диапазон материала.
        self.validate_clip_content(&clip)?;
        // Узнаём вид материала клипа: он обязан подойти виду дорожки.
        let media_kind = self.media_kind_of(&clip)?;
        // Находим дорожку, иначе сообщаем точную причину отказа.
        let Some(track) = self.track_mut(track_id) else {
            return Err(ClipOpError::TrackNotFound);
        };
        // Не даём менять клипы на заблокированной дорожке.
        if track.locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Дорожка обязана принимать материал такого вида.
        if !track_accepts_media_kind(track.kind(), media_kind) {
            return Err(ClipOpError::TrackKindMismatch);
        }
        // Запоминаем идентификатор до передачи клипа дорожке.
        let clip_id = clip.id();
        // Вставляем клип с сохранением порядка дорожки по времени.
        track.insert_clip(clip);
        // Возвращаем идентификатор, чтобы интерфейс выделил новый клип.
        Ok(clip_id)
    }

    // Проверяем, встанет ли клип по описанию на дорожку.
    //
    // Единый ответ для предпросмотра переноса и команды вставки: `Placement::Blocked` значит,
    // что на главной дорожке место занято, а на оверлейной наложение разрешено. Проверка
    // переиспользует [`Project::plan_insert`], поэтому панель и владелец документа не расходятся.
    pub fn plan_spec_insert(
        &self,
        // Дорожка, на которую хотят поставить клип.
        track: TrackId,
        // Описание клипа: содержимое задаёт вид материала.
        spec: &ClipSpec,
    ) -> Result<Placement, ClipOpError> {
        // Вид материала решает, примет ли клип эта дорожка.
        let media = self.media_kind_for_spec(spec)?;
        // Место проверяется тем же правилом, что и перемещение клипа.
        if spec.is_adjustment() && self.is_main_track(track) {
            return Ok(Placement::Refused(ClipOpError::LayerOnMainTrack));
        }
        Ok(self.plan_insert(
            track,
            media,
            spec.timeline.start(),
            spec.timeline.duration(),
        ))
    }

    // Ставим клип по описанию с проверкой места — так вставляет клип интерфейс.
    //
    // Отличие от [`Project::add_clip`] только одно: пересечение на главной дорожке отклоняется.
    // Разделение намеренное: `add_clip` собирает документ (наборы, файл проекта, тесты правил),
    // а здесь идёт пользовательская правка, где наложение на главной дорожке — ошибка, а не слой.
    // Предпросмотр переноса считает место тем же `plan_spec_insert`, поэтому зелёная плашка
    // не может пообещать то, что команда отклонит.
    pub fn insert_clip_checked(
        &mut self,
        // Дорожка, на которую встаёт клип.
        track: TrackId,
        // Описание нового клипа.
        spec: ClipSpec,
    ) -> Result<ClipId, ClipOpError> {
        // Спрашиваем место до всякой записи: отказ не оставит частичных изменений.
        match self.plan_spec_insert(track, &spec)? {
            // Место свободно: клип можно класть.
            Placement::Free => {}
            // Место занято: называем мешающий клип, а не пишем «не вышло».
            Placement::Blocked { by } => return Err(ClipOpError::SpotTaken { by }),
            // Правка не описывает монтаж: причина та же, что вернула бы проверка места.
            Placement::Refused(error) => return Err(error),
        }
        // Дальше вставка идёт обычным путём владельца документа.
        self.add_clip(track, spec)
    }

    // Узнаём вид материала по описанию клипа.
    pub(super) fn media_kind_for_spec(
        &self,
        spec: &ClipSpec,
    ) -> Result<Option<MediaKind>, ClipOpError> {
        // Разбираем содержимое описания: у текста источника нет.
        match &spec.content {
            // Медиаклип ссылается на источник: вид задаёт выбранный поток.
            ClipContent::Media(media) => {
                // Источник обязан существовать: иначе клип ссылался бы в пустоту.
                let source = self
                    .media_source(*media)
                    .ok_or(ClipOpError::MediaSourceNotFound)?;
                // Выбранный поток обязан быть у источника: у звукового файла нет кадров,
                // и клип не может взять у него видео.
                if !source.streams().has(spec.stream()) {
                    return Err(ClipOpError::StreamNotInSource);
                }
                // Отдаём вид материала клипа: им проверяется дорожка.
                Ok(Some(spec.stream()))
            }
            // Текстовый клип материала не имеет.
            ClipContent::Adjustment => Ok(Some(spec.stream())),
            ClipContent::Text { .. } => Ok(None),
        }
    }

    // Удаляем клип по идентификатору и возвращаем его вызывающему коду.
    pub fn delete_clip(&mut self, clip_id: ClipId) -> Result<Clip, ClipOpError> {
        // Находим дорожку, которой принадлежит клип.
        let Some(track_index) = self.track_index_of_clip(clip_id) else {
            return Err(ClipOpError::ClipNotFound);
        };
        // Не даём изменить содержимое заблокированной дорожки.
        if self.tracks[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Забираем клип у дорожки: владелец вернул себе право распорядиться им.
        let removed = self.tracks[track_index]
            .take_clip(clip_id)
            // Клип исчез между проверкой и извлечением: сообщаем честную причину.
            .ok_or(ClipOpError::ClipNotFound)?;
        // Переход хранит обе стороны boundary по ID: после удаления клипа dangling ссылка
        // не остаётся ни в документе, ни в сохранённом файле.
        self.remove_transitions_for_clip(clip_id);
        Ok(removed)
    }

    // Разрезаем клип в позиции `at` и отдаём идентификатор правой части.
    pub fn split_clip(&mut self, clip_id: ClipId, at: Time) -> Result<ClipId, ClipOpError> {
        // Находим дорожку, которой принадлежит клип.
        let Some(track_index) = self.track_index_of_clip(clip_id) else {
            return Err(ClipOpError::ClipNotFound);
        };
        // Не даём резать клипы на заблокированной дорожке.
        if self.tracks[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Находим позицию клипа внутри дорожки.
        let Some(position) = self.tracks[track_index].position_of(clip_id) else {
            return Err(ClipOpError::ClipNotFound);
        };
        // Читаем исходный клип, чтобы построить обе части.
        let original = &self.tracks[track_index].clips[position];
        // Точка разреза обязана лежать строго внутри: обе части должны остаться непустыми.
        if !original.timeline().contains(at) || at == original.start() {
            return Err(ClipOpError::SplitPointOutsideClip);
        }
        // Граница переводится в clip-local шкалу до изменения диапазонов обеих частей.
        let local_at = Time::from_ticks(at.ticks().saturating_sub(original.start().ticks()));
        // Обе части получают boundary value, поэтому в кадре разреза нет визуального скачка.
        let (left_keyframes, right_keyframes) =
            original
                .keyframes
                .split_at(local_at, original.duration(), &original.style);
        // Правая часть копирует содержимое, скорость и внешний вид исходного клипа.
        let mut right = original.clone();
        // Идентификатор новой части выдаём заново: это отдельный клип, а не копия.
        right.id = self.ids.clip();
        // Эффекты адресуются своими номерами: общий номер у двух клипов испортил бы файл проекта.
        right.effects = original.effects.with_fresh_ids(&mut self.ids);
        // Связь остаётся у левой части: две части одной дорожки в одной группе недопустимы.
        // Новую связь правым половинам выдаёт `split_clips`.
        right.link = None;
        // Правая часть занимает время от точки разреза до прежнего конца.
        right.timeline = TimeRange::assume(at, original.end());
        // Вход в источник продолжается там, где остановилась левая часть.
        right.source_start = original.source_start_of(right.timeline);
        right.fades = ClipFades::new(Time::ZERO, original.fades().fade_out());
        let left_timeline = TimeRange::assume(original.start(), at);
        let left_source_start = original.source_start_of(left_timeline);
        let left_fades = ClipFades::new(original.fades().fade_in(), Time::ZERO);
        // Правая часть начинает локальную шкалу с нуля и уже содержит сохранённый boundary key.
        right.keyframes = right_keyframes;
        // Левая часть заканчивается ровно в точке разреза.
        let left = &mut self.tracks[track_index].clips[position];
        left.set_geometry(left_timeline, left_source_start);
        left.fades = left_fades;
        left.keyframes = left_keyframes;
        // Запоминаем идентификатор правой части до вставки в список.
        let right_id = right.id();
        // Между частями могут начинаться другие клипы оверлея: вставка сохраняет
        // порядок начал и одновременно сбрасывает индекс изменённой дорожки.
        self.tracks[track_index].insert_clip(right);
        // Переход стоял на правом краю, а этот край теперь у новой части.
        for transition in &mut self.transitions {
            if transition.outgoing() == clip_id {
                transition.set_outgoing(right_id);
            }
        }
        // Переход длиннее укороченной части существовать не может.
        self.remove_invalid_transitions();
        // Возвращаем идентификатор, чтобы интерфейс выделил новую часть.
        Ok(right_id)
    }

    // Перемещаем клип на другую дорожку и/или другое время.
    // Длительность клипа сохраняется: меняются только дорожка и начало на таймлайне.
    pub fn move_clip(
        &mut self,
        // Клип, который переезжает.
        clip_id: ClipId,
        // Дорожка назначения: может быть той же самой.
        to_track: TrackId,
        // Новое начало клипа на таймлайне.
        start: Time,
    ) -> Result<EditOutcome, ClipOpError> {
        // Клип обязан существовать, а его текущая дорожка — не быть заблокированной.
        let from_index = self
            .track_index_of_clip(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        // Блокировка исходной дорожки запрещает забирать с неё клипы.
        if self.tracks[from_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Документ не знает отрицательного времени.
        if start.is_negative() {
            return Err(ClipOpError::NegativeTimelineStart);
        }
        // Дорожка назначения обязана существовать.
        let to_index = self
            .tracks
            .iter()
            .position(|track| track.id() == to_track)
            .ok_or(ClipOpError::TrackNotFound)?;
        // Блокировка дорожки назначения запрещает класть на неё клипы.
        if self.tracks[to_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Вид материала клипа обязан подойти дорожке назначения.
        let clip = self.tracks[from_index]
            .clip(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        // Читаем вид материала до изменений: проверка отказа не должна ничего трогать.
        let media_kind = self.media_kind_of(clip)?;
        // Несовместимый вид дорожки отклоняем до любых правок.
        if !track_accepts_media_kind(self.tracks[to_index].kind(), media_kind) {
            return Err(ClipOpError::TrackKindMismatch);
        }
        // Переезд в ту же точку той же дорожки ничего не меняет.
        let timeline = clip.timeline();
        if to_track == self.tracks[from_index].id() && start == timeline.start() {
            return Ok(EditOutcome::Unchanged);
        }
        // Собираем новый диапазон: длительность клипа сохраняется.
        let moved = TimeRange::assume(
            start,
            Time::from_ticks(start.ticks().saturating_add(timeline.duration().ticks())),
        );
        // Забираем клип у исходной дорожки.
        let mut clip = self.tracks[from_index]
            .take_clip(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        // Переносим границы клипа в новое место времени.
        clip.set_geometry(moved, clip.source_start());
        // Кладём клип на дорожку назначения с сохранением порядка по времени.
        self.tracks[to_index].insert_clip(clip);
        // Переезд может разорвать исходную boundary или перенести клип на другую дорожку.
        self.remove_invalid_transitions();
        // Переезд состоялся.
        Ok(EditOutcome::Changed)
    }

    // Обрезаем край клипа: левая граница меняет точку входа в материал, правая — длительность.
    pub fn trim_clip(
        &mut self,
        // Клип, у которого двигают край.
        clip_id: ClipId,
        // Какой край клипа обрезают.
        edge: ClipEdge,
        // Новая позиция выбранного края на таймлайне.
        at: Time,
    ) -> Result<EditOutcome, ClipOpError> {
        // Находим дорожку клипа: блокировка проверяется до правки.
        let track_index = self
            .track_index_of_clip(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        // Заблокированную дорожку правки не трогают.
        if self.tracks[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Документ не знает отрицательного времени.
        if at.is_negative() {
            return Err(ClipOpError::NegativeTimelineStart);
        }
        // Считаем новую геометрию по текущему состоянию клипа, не меняя документ.
        let ((timeline, source_start), old_timeline) = {
            // Читаем клип и его материал до записи: все проверки идут до изменений.
            let clip = self.clip(clip_id).ok_or(ClipOpError::ClipNotFound)?;
            // Длительность материала нужна только медиаклипу: у текста источника нет.
            let source_duration = clip
                .media_source()
                .and_then(|source_id| self.media_source(source_id))
                .map(|source| source.duration());
            // Считаем проверенную геометрию края.
            (
                trimmed_geometry(
                    clip,
                    edge,
                    at,
                    source_duration,
                    self.settings.frame_rate().frame_duration(),
                )?,
                clip.timeline(),
            )
        };
        // Геометрия посчитана и проверена: можно писать в документ.
        let track = &mut self.tracks[track_index];
        // Позиция клипа в дорожке нужна для записи.
        let position = track
            .position_of(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        // Читаем клип для записи новой геометрии.
        let clip = &mut track.clips[position];
        // Сравниваем новую геометрию с текущей: повторная команда даёт no-op.
        if clip.timeline() == timeline && clip.source_start() == source_start {
            return Ok(EditOutcome::Unchanged);
        }
        // Локальные ключи следуют за видимой частью clip-local шкалы. При left-trim
        // новый ноль получает наблюдаемое значение старой границы; при right-trim
        // сохраняется значение нового конца, а ключи дальше него исчезают.
        match edge {
            ClipEdge::Start => {
                let removed = Time::from_ticks(
                    timeline
                        .start()
                        .ticks()
                        .saturating_sub(old_timeline.start().ticks()),
                );
                if removed >= Time::ZERO {
                    clip.keyframes
                        .trim_start(removed, old_timeline.duration(), &clip.style);
                } else {
                    // Расширение влево добавляет постоянный участок: прежние ключи сдвигаются вправо.
                    let extension = Time::from_ticks(removed.ticks().saturating_neg());
                    clip.keyframes.shift_right(extension);
                }
            }
            ClipEdge::End => {
                if timeline.duration() < old_timeline.duration() {
                    clip.keyframes.trim_end(timeline.duration(), &clip.style);
                }
            }
        }
        // Записываем новую геометрию края.
        clip.set_geometry(timeline, source_start);
        // На оверлее левый край может пересечь начала соседей. Список и индекс
        // должны отражать новые интервалы до любого следующего чтения.
        track.reorder_after_clip_geometry_change();
        // После trim прежняя соседняя граница может исчезнуть или стать короче transition.
        self.remove_invalid_transitions();
        // Край действительно сдвинулся.
        Ok(EditOutcome::Changed)
    }

    // Меняем скорость клипа по устойчивому идентификатору.
    pub fn set_clip_speed(
        &mut self,
        clip_id: ClipId,
        speed: Speed,
    ) -> Result<EditOutcome, ClipOpError> {
        // Находим дорожку клипа: на заблокированной дорожке правки запрещены.
        let track_index = self
            .track_index_of_clip(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        // Инспектор не обходит замок дорожки.
        if self.tracks[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        let frame = self.settings.frame_rate().frame_duration();
        let current = self.clip(clip_id).ok_or(ClipOpError::ClipNotFound)?;
        let available = current
            .media_source()
            .and_then(|source| self.media_source(source))
            .map(|source| {
                let entry = current.source_range().start().ticks();
                Time::from_ticks(source.duration().ticks().saturating_sub(entry))
            });
        // Находим клип внутри его дорожки.
        let track = &mut self.tracks[track_index];
        // Позиция клипа нужна для записи.
        let position = track
            .position_of(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        // Читаем клип для изменения.
        let clip = &mut track.clips[position];
        // Та же скорость не меняет документ и не тратит ревизию.
        // Стоп-кадру скорость не нужна: время в нём стоит.
        if clip.speed == speed || clip.motion() == ClipMotion::Hold {
            return Ok(EditOutcome::Unchanged);
        }
        // Клип короче кадра не показал бы ни одной картинки.
        let shortened = Clip::length_for(clip.source_range().duration(), speed);
        if shortened < frame && shortened < clip.duration() {
            return Err(ClipOpError::TooShortForSpeed);
        }
        // Меняем скорость: диапазон источника сохраняется, длина пересчитывается.
        clip.set_speed(speed, available);
        // Скорость меняет конец интервала, хотя начало остаётся на месте.
        track.invalidate_clip_intervals();
        // Новая длительность может лишить transition запаса материала, поэтому сразу проверяем её.
        self.remove_invalid_transitions();
        // Скорость действительно изменилась.
        Ok(EditOutcome::Changed)
    }

    // Заменяем собственный текст текстового клипа по устойчивому идентификатору.
    //
    // Текст — содержимое документа, а не временная строка панели. Поэтому проверка замка и
    // принадлежности текстовому клипу живёт у модели, как и у остальных правок клипа.
    pub fn set_clip_text(
        &mut self,
        clip_id: ClipId,
        text: String,
    ) -> Result<EditOutcome, ClipOpError> {
        // Находим дорожку до обращения к клипу: блокировка проверяется до любой записи.
        let track_index = self
            .track_index_of_clip(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        // Инспектор и будущие команды не могут обойти замок дорожки.
        if self.tracks[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Находим сам клип в найденной дорожке.
        let track = &mut self.tracks[track_index];
        let position = track
            .position_of(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        let clip = &mut track.clips[position];
        // Медиа-клип не превращается в текстовый неявно: это другая монтажная операция.
        let ClipContent::Text { text: current } = &mut clip.content else {
            return Err(ClipOpError::TextContentExpected);
        };
        // Повтор уже сохранённого текста не меняет ревизию и не создаёт undo-запись.
        if *current == text {
            return Ok(EditOutcome::Unchanged);
        }
        // Заменяем только текст, не затрагивая стиль, скорость или геометрию клипа.
        *current = text;
        Ok(EditOutcome::Changed)
    }

    // Заменяем внешний вид клипа целиком: инспектор правит свойства одним значением.
    pub fn set_clip_style(
        &mut self,
        clip_id: ClipId,
        style: ClipStyle,
    ) -> Result<EditOutcome, ClipOpError> {
        // Находим дорожку клипа: на заблокированной дорожке свойства не меняются.
        let track_index = self
            .track_index_of_clip(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        // Проверка блокировки стоит до записи: замок дорожки нельзя обойти из панели.
        if self.tracks[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Находим клип внутри его дорожки.
        let track = &mut self.tracks[track_index];
        // Позиция клипа нужна для записи.
        let position = track
            .position_of(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        // Читаем клип для изменения.
        let clip = &mut track.clips[position];
        // Тот же стиль не меняет документ: слайдер, стоящий на месте, не создаёт историю.
        if clip.style == style {
            return Ok(EditOutcome::Unchanged);
        }
        // Записываем новый внешний вид целиком.
        clip.style = style;
        // Свойства действительно изменились.
        Ok(EditOutcome::Changed)
    }

    // Добавляем или обновляем ключ одного параметра в clip-local позиции.
    pub fn set_clip_keyframe(
        &mut self,
        clip_id: ClipId,
        parameter: KeyframeParameter,
        at: Time,
        value: f32,
    ) -> Result<EditOutcome, ClipOpError> {
        let track_index = self
            .track_index_of_clip(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        if self.tracks[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        let clip = self.clip_mut(clip_id).ok_or(ClipOpError::ClipNotFound)?;
        if at.is_negative() {
            return Err(ClipOpError::Keyframe(
                crate::model::keyframe::KeyframeError::NegativeTime,
            ));
        }
        if at > clip.duration() {
            return Err(ClipOpError::Keyframe(
                crate::model::keyframe::KeyframeError::OutsideClip,
            ));
        }
        if !value.is_finite() {
            return Err(ClipOpError::Keyframe(
                crate::model::keyframe::KeyframeError::NotFiniteValue,
            ));
        }
        let before = clip.keyframes.clone();
        clip.keyframes
            .upsert(parameter, at, value)
            .map_err(ClipOpError::Keyframe)?;
        Ok(if before == clip.keyframes {
            EditOutcome::Unchanged
        } else {
            EditOutcome::Changed
        })
    }

    // Удаляем ключ, оставляя постоянный style и соседние дорожки нетронутыми.
    pub fn delete_clip_keyframe(
        &mut self,
        clip_id: ClipId,
        parameter: KeyframeParameter,
        at: Time,
    ) -> Result<EditOutcome, ClipOpError> {
        let track_index = self
            .track_index_of_clip(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        if self.tracks[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        let clip = self.clip_mut(clip_id).ok_or(ClipOpError::ClipNotFound)?;
        clip.keyframes
            .remove(parameter, at)
            .map_err(ClipOpError::Keyframe)?;
        Ok(EditOutcome::Changed)
    }

    // Перемещаем ключ внутри дорожки; коллизия отказывается, а не стирает существующий ключ.
    pub fn move_clip_keyframe(
        &mut self,
        clip_id: ClipId,
        parameter: KeyframeParameter,
        from: Time,
        to: Time,
    ) -> Result<EditOutcome, ClipOpError> {
        let track_index = self
            .track_index_of_clip(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        if self.tracks[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        let clip = self.clip_mut(clip_id).ok_or(ClipOpError::ClipNotFound)?;
        if to > clip.duration() {
            return Err(ClipOpError::Keyframe(
                crate::model::keyframe::KeyframeError::OutsideClip,
            ));
        }
        clip.keyframes
            .move_key(parameter, from, to)
            .map_err(ClipOpError::Keyframe)?;
        Ok(EditOutcome::Changed)
    }

    // Меняем hold/linear выбранной дорожки без затрагивания ключей других параметров.
    pub fn set_clip_keyframe_interpolation(
        &mut self,
        clip_id: ClipId,
        parameter: KeyframeParameter,
        interpolation: KeyframeInterpolation,
    ) -> Result<EditOutcome, ClipOpError> {
        let track_index = self
            .track_index_of_clip(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        if self.tracks[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        let clip = self.clip_mut(clip_id).ok_or(ClipOpError::ClipNotFound)?;
        let previous = clip.keyframes.track(parameter).interpolation();
        clip.keyframes.set_interpolation(parameter, interpolation);
        Ok(if previous == interpolation {
            EditOutcome::Unchanged
        } else {
            EditOutcome::Changed
        })
    }

    // Меняем состояние дорожки: видимость, блокировку или звук.
    pub fn set_track_state(
        &mut self,
        track_id: TrackId,
        state: TrackState,
    ) -> Result<EditOutcome, ClipOpError> {
        // Находим дорожку по устойчивому идентификатору.
        let Some(track) = self.track_mut(track_id) else {
            return Err(ClipOpError::TrackNotFound);
        };
        // Выбираем поле, которым управляет состояние, и целевое значение.
        let (current, target) = match state {
            // Глаз в заголовке управляет видимостью дорожки.
            TrackState::Visibility(visible) => (&mut track.visible, visible),
            // Замок в заголовке управляет правками клипов.
            TrackState::Lock(locked) => (&mut track.locked, locked),
            // Динамик управляет звуком дорожки.
            TrackState::Muted(muted) => (&mut track.muted, muted),
        };
        // Повторное нажатие той же кнопки документ не меняет.
        if *current == target {
            return Ok(EditOutcome::Unchanged);
        }
        // Записываем новое состояние флага.
        *current = target;
        // Состояние дорожки действительно изменилось.
        Ok(EditOutcome::Changed)
    }

    // Заменяем настройки проекта: размер кадра, частоту кадров и параметры звука.
    pub fn set_settings(&mut self, settings: ProjectSettings) -> EditOutcome {
        // Настройки приходят уже проверенными: конструкторы не пускают вырожденные значения.
        if self.settings == settings {
            return EditOutcome::Unchanged;
        }
        // Записываем новые настройки документа.
        self.settings = settings;
        // Настройки действительно изменились.
        EditOutcome::Changed
    }

    // Ставим маркер на линейке и отдаём его идентификатор.
    pub fn add_marker(&mut self, at: Time) -> Result<MarkerId, MarkerOpError> {
        // Линейка не знает отрицательного времени.
        if at.is_negative() {
            return Err(MarkerOpError::NegativeTime);
        }
        // В одном кадре проекта уже стоит маркер: второй был бы неразличим на линейке.
        if self.marker_frame_taken(at, None) {
            return Err(MarkerOpError::DuplicateInFrame);
        }
        // Выдаём маркеру устойчивый идентификатор.
        let marker = Marker::new(self.ids.marker(), at);
        // Запоминаем идентификатор до вставки в список.
        let marker_id = marker.id();
        // Ставим маркер в порядок времени, чтобы линейка читала их по возрастанию.
        let position = self.marker_position(at);
        // Вставляем маркер на найденное место.
        self.markers.insert(position, marker);
        // Возвращаем идентификатор нового маркера.
        Ok(marker_id)
    }

    // Сдвигаем маркер на другое время.
    pub fn move_marker(
        &mut self,
        marker_id: MarkerId,
        at: Time,
    ) -> Result<EditOutcome, MarkerOpError> {
        // Линейка не знает отрицательного времени.
        if at.is_negative() {
            return Err(MarkerOpError::NegativeTime);
        }
        // Находим маркер по устойчивому идентификатору.
        let position = self.marker_position_of(marker_id)?;
        // Маркер уже стоит в этой точке: документ не меняется.
        if self.markers[position].at() == at {
            return Ok(EditOutcome::Unchanged);
        }
        // В целевом кадре уже стоит другой маркер: сдвиг отклоняем.
        if self.marker_frame_taken(at, Some(marker_id)) {
            return Err(MarkerOpError::DuplicateInFrame);
        }
        // Забираем маркер из списка, чтобы переставить его в новый порядок времени.
        let mut marker = self.markers.remove(position);
        // Переносим маркер в новое время.
        marker.move_to(at);
        // Находим новое место в порядке времени.
        let target = self.marker_position(at);
        // Возвращаем маркер на линейку по новому месту.
        self.markers.insert(target, marker);
        // Маркер действительно сдвинулся.
        Ok(EditOutcome::Changed)
    }

    // Удаляем маркер и возвращаем его вызывающему коду.
    pub fn delete_marker(&mut self, marker_id: MarkerId) -> Result<Marker, MarkerOpError> {
        // Находим маркер по устойчивому идентификатору.
        let position = self.marker_position_of(marker_id)?;
        // Забираем маркер с линейки.
        Ok(self.markers.remove(position))
    }

    // Ставим маркеру подпись: имя нужно для различения заметок на длинной линейке.
    //
    // Пустая строка стирает подпись — это осмысленное действие, а не ошибка.
    // Слишком длинное имя отклоняется: показать обрезанное значило бы подменить ввод молча.
    pub fn rename_marker(
        &mut self,
        marker_id: MarkerId,
        name: &str,
    ) -> Result<EditOutcome, MarkerOpError> {
        // Приводим подпись к тому виду, который хранит документ.
        let normalized = normalize_marker_name(name)?;
        // Находим маркер по устойчивому идентификатору.
        let position = self.marker_position_of(marker_id)?;
        // Повторение той же подписи не создаёт записи истории.
        if self.markers[position].name() == normalized.as_deref() {
            return Ok(EditOutcome::Unchanged);
        }
        // Записываем нормализованную подпись.
        self.markers[position].set_name(normalized);
        // Подпись действительно изменилась.
        Ok(EditOutcome::Changed)
    }

    // Связываем клипы в одну группу и отдаём её метку.
    //
    // Связь ставится явно по идентификаторам и никогда не выводится из соседства на таймлайне:
    // два клипа на соседних дорожках не становятся связанными оттого, что лежат рядом.
    // Повторный вызов на той же группе ничего не меняет: история не получает пустой записи.
    pub fn link_clips(
        &mut self,
        clips: &[ClipId],
    ) -> Result<(LinkGroupId, EditOutcome), ClipOpError> {
        // Собираем список без повторов: один и тот же клип дважды не описывает связь.
        let mut unique: Vec<ClipId> = Vec::with_capacity(clips.len());
        // Перебираем запрошенные клипы в порядке вызова.
        for clip in clips {
            // Повтор того же клипа ничего не добавляет.
            if !unique.contains(clip) {
                // Запоминаем новую цель связи.
                unique.push(*clip);
            }
        }
        // Связь существует между экземплярами материала: одного клипа для неё мало.
        if unique.len() < 2 {
            return Err(ClipOpError::LinkNeedsTwoClips);
        }
        // Проверяем каждый клип: он обязан существовать, а его дорожка — быть свободной.
        let mut existing_group: Option<LinkGroupId> = None;
        // Дорожки участников: связь соединяет клипы разных дорожек, а не соседей по одной.
        let mut tracks: Vec<TrackId> = Vec::with_capacity(unique.len());
        // Признак «все уже в одной группе» нужен, чтобы не менять документ зря.
        let mut already_linked = true;
        // Перебираем клипы будущей группы.
        for clip_id in &unique {
            // Клип обязан лежать на дорожке документа.
            let Some(track) = self
                .tracks
                .iter()
                .find(|track| track.clip(*clip_id).is_some())
            else {
                // Клипа нет: команда адресует несуществующий объект.
                return Err(ClipOpError::ClipNotFound);
            };
            // Заблокированную дорожку команды связи не трогают, как и любые другие правки.
            if track.locked() {
                return Err(ClipOpError::TrackLocked);
            }
            // Двое связанных клипов обязаны лежать на разных дорожках: пара видео и звука
            // живёт на разных полосах, а связь внутри одной дорожки мешала бы сдвигу группы.
            if tracks.contains(&track.id()) {
                return Err(ClipOpError::LinkSameTrack);
            }
            // Запоминаем дорожку участника.
            tracks.push(track.id());
            // Читаем текущую метку клипа.
            let link = track.clip(*clip_id).and_then(Clip::link);
            // Первый клип задаёт группу, с которой сверяются остальные.
            match existing_group {
                // Сверяем метку с уже выбранной группой.
                Some(group) if link != Some(group) => {
                    // Клипы из разных групп объединяются: документ изменится.
                    already_linked = false;
                }
                // Метку запоминаем только у первого клипа.
                None => {
                    // Первый клип задаёт метку; дальше сюда попадают только после клипа без связи.
                    already_linked &= unique.first() == Some(clip_id);
                    existing_group = link;
                }
                // Метка совпала: ничего не меняем.
                Some(_) => {}
            }
        }
        // Все клипы уже образуют одну группу: выдавать новую метку незачем.
        if already_linked && let Some(group) = existing_group {
            // Документ остаётся как был.
            return Ok((group, EditOutcome::Unchanged));
        }
        // Выдаём свежую метку группы: объединение двух групп тоже связь, а не слияние меток.
        let group = self.ids.group();
        // Расставляем метку всем участникам связи.
        for clip_id in &unique {
            // Ищем клип для изменения среди всех дорожек.
            if let Some(clip) = self.clip_mut(*clip_id) {
                // Запоминаем метку группы.
                clip.set_link(Some(group));
            }
        }
        // Связь поставлена.
        Ok((group, EditOutcome::Changed))
    }

    // Снимаем связь с указанных клипов.
    //
    // Отвязываем именно перечисленные клипы: остальные участники группы сохраняют метку
    // и продолжают двигаться вместе.
    pub fn unlink_clips(&mut self, clips: &[ClipId]) -> Result<EditOutcome, ClipOpError> {
        // Признак настоящей правки: повторное снятие связи историю не трогает.
        let mut changed = false;
        // Перебираем клипы, у которых снимается связь.
        for clip_id in clips {
            // Клип обязан лежать на дорожке документа.
            let Some(track) = self
                .tracks
                .iter()
                .find(|track| track.clip(*clip_id).is_some())
            else {
                // Клипа нет: команда адресует несуществующий объект.
                return Err(ClipOpError::ClipNotFound);
            };
            // Заблокированную дорожку команды связи не трогают.
            if track.locked() {
                return Err(ClipOpError::TrackLocked);
            }
            // Снимаем метку только там, где она есть.
            if track.clip(*clip_id).and_then(Clip::link).is_some() {
                // Правка действительно меняет документ.
                changed = true;
            }
        }
        // Документ меняется только при настоящем снятии связи.
        if !changed {
            // Ничего не изменилось.
            return Ok(EditOutcome::Unchanged);
        }
        // Снимаем метку у всех перечисленных клипов.
        for clip_id in clips {
            // Ищем клип для изменения среди всех дорожек.
            if let Some(clip) = self.clip_mut(*clip_id) {
                // Клип становится независимым.
                clip.set_link(None);
            }
        }
        // Связь снята.
        Ok(EditOutcome::Changed)
    }

    // Находим клип по идентификатору для изменения.
    //
    // Меняемые правки идут через владельца документа: снаружи изменяемого доступа к клипу нет.
    fn clip_mut(&mut self, clip_id: ClipId) -> Option<&mut Clip> {
        // Ищем клип по всем дорожкам документа.
        self.tracks
            .iter_mut()
            .find_map(|track| track.clips.iter_mut().find(|clip| clip.id() == clip_id))
    }

    // Находим дорожку по идентификатору для изменения.
    fn track_mut(&mut self, track_id: TrackId) -> Option<&mut Track> {
        // Ищем дорожку по идентификатору, а не по позиции в списке.
        self.tracks.iter_mut().find(|track| track.id() == track_id)
    }
    // Находим индекс дорожки, которой принадлежит клип.
    fn track_index_of_clip(&self, clip_id: ClipId) -> Option<usize> {
        // Дорожка нужна, чтобы проверить блокировку и изменить список клипов.
        self.tracks
            .iter()
            .position(|track| track.clip(clip_id).is_some())
    }

    // Определяем вид материала клипа: у текста материала нет.
    // Проверка открыта подмодулю сборки документа: файл проекта проходит те же правила.
    pub(super) fn media_kind_of(&self, clip: &Clip) -> Result<Option<MediaKind>, ClipOpError> {
        // Текстовый клип не ссылается на источник.
        // Слой живёт на дорожке того, что он меняет.
        if clip.is_adjustment() {
            return Ok(Some(clip.stream()));
        }
        let Some(source_id) = clip.media_source() else {
            return Ok(None);
        };
        // Медиаклип обязан ссылаться на существующий источник.
        let source = self
            .media_source(source_id)
            .ok_or(ClipOpError::MediaSourceNotFound)?;
        // Вид материала клипа — выбранный поток, а не основной вид источника:
        // у файла с кадрами и звуком клип может брать либо одно, либо другое.
        let stream = clip.stream();
        // Поток обязан существовать в источнике: иначе клип ссылался бы в пустоту.
        if !source.streams().has(stream) {
            return Err(ClipOpError::StreamNotInSource);
        }
        // Поток определяет, на какую дорожку клип имеет право встать.
        Ok(Some(stream))
    }

    // Проверяем содержимое клипа до вставки в документ.
    // Тот же свод правил применяется к клипам, прочитанным из файла проекта.
    pub(super) fn validate_clip_content(&self, clip: &Clip) -> Result<(), ClipOpError> {
        // Отрицательная точка входа не описывает материал.
        if clip.source_start().is_negative() {
            return Err(ClipOpError::NegativeSourceStart);
        }
        // Начало клипа на таймлайне тоже не может быть отрицательным.
        if clip.start().is_negative() {
            return Err(ClipOpError::NegativeTimelineStart);
        }
        // Текстовый клип не ссылается на источник: проверять больше нечего.
        let Some(source_id) = clip.media_source() else {
            return Ok(());
        };
        // Клип на отсутствующий источник не должен попадать в документ.
        let Some(source) = self.media_source(source_id) else {
            return Err(ClipOpError::MediaSourceNotFound);
        };
        // Клип обязан брать поток, который есть в источнике: ссылка на чужой поток —
        // та же оборванная ссылка, что и отсутствующий источник.
        if !source.streams().has(clip.stream()) {
            return Err(ClipOpError::StreamNotInSource);
        }
        // Клип не может забрать из источника больше, чем в нём есть.
        if !clip.fits_material(source.duration()) {
            return Err(ClipOpError::SourceRangeExceedsMedia);
        }
        // Все проверки пройдены.
        Ok(())
    }

    // Находим позицию маркера в списке по идентификатору.
    fn marker_position_of(&self, marker_id: MarkerId) -> Result<usize, MarkerOpError> {
        // Маркер обязан быть на линейке, иначе команда адресует несуществующий объект.
        self.markers
            .iter()
            .position(|marker| marker.id() == marker_id)
            .ok_or(MarkerOpError::MarkerNotFound)
    }

    // Находим место маркера в порядке времени.
    pub(super) fn marker_position(&self, at: Time) -> usize {
        // Встаём перед первым маркером, который стоит позже нового.
        self.markers
            .iter()
            .position(|existing| existing.at() > at)
            // Если таких нет, маркер идёт в конец линейки.
            .unwrap_or(self.markers.len())
    }

    // Проверяем, занят ли кадр проекта другим маркером.
    pub(super) fn marker_frame_taken(&self, at: Time, except: Option<MarkerId>) -> bool {
        // Допуск совпадения равен одному кадру проекта: ближе маркеры неразличимы.
        let frame_duration = self.settings.frame_rate().frame_duration();
        // Ищем маркер в том же кадре, пропуская сам сдвигаемый маркер.
        self.markers.iter().any(|marker| {
            // Сдвигаемый маркер сам себе не мешает.
            Some(marker.id()) != except
                // Расстояние по тикам меньше кадра означает тот же кадр линейки.
                && (marker.at().ticks() - at.ticks()).abs() < frame_duration.ticks()
        })
    }
}

/// Новые границы клипа на монтаже и начало его материала после обрезки края.
///
/// Стоп-кадр материала не расходует, поэтому растягивается на любую длину.
pub(super) fn trimmed_geometry(
    clip: &Clip,
    edge: ClipEdge,
    at: Time,
    source_duration: Option<Time>,
    frame: Time,
) -> Result<(TimeRange, Time), ClipOpError> {
    let (start, end) = match edge {
        ClipEdge::Start => (at, clip.end()),
        ClipEdge::End => (clip.start(), at),
    };
    if start >= end {
        return Err(ClipOpError::TrimPointOutsideClip);
    }
    let timeline = TimeRange::assume(start, end);
    // Обрезок короче кадра не виден ни на экране, ни на дорожке, но остаётся в монтаже.
    if timeline.duration() < frame && timeline.duration() < clip.duration() {
        return Err(ClipOpError::TrimPointOutsideClip);
    }
    // У титра нет материала: растягивать его можно в обе стороны без ограничений.
    if clip.media_source().is_none() {
        return Ok((timeline, clip.source_start()));
    }
    let source_start = clip.source_start_of(timeline);
    if source_start.is_negative() {
        return Err(ClipOpError::NegativeSourceStart);
    }
    let consumed = clip.consumed(timeline.duration());
    let source_end = source_start.ticks().saturating_add(consumed.ticks());
    if let Some(duration) = source_duration {
        // Обрезка не расширяет клип за материал, но и прежнее округление ей не помеха.
        let mut limit = duration.max(clip.source_range().end());
        if clip.speed() != Speed::NORMAL {
            limit = Time::from_ticks(limit.ticks().saturating_add(1));
        }
        if source_end > limit.ticks() {
            return Err(ClipOpError::SourceRangeExceedsMedia);
        }
    }
    Ok((timeline, source_start))
}

// Проверяем, принимает ли дорожка материал этого вида.
// Текст живёт только на текстовых дорожках, видео и звук — на своих.
// Правило общее для команд монтажа и сборки документа из файла.
pub(super) fn track_accepts_media_kind(track: TrackKind, media: Option<MediaKind>) -> bool {
    // Сопоставляем вид дорожки виду материала.
    match (track, media) {
        // Видеодорожка принимает видеоматериал.
        (TrackKind::Video, Some(MediaKind::Video)) => true,
        // Аудиодорожка принимает звуковой материал.
        (TrackKind::Audio, Some(MediaKind::Audio)) => true,
        // Текстовая дорожка принимает клипы без источника.
        (TrackKind::Text, None) => true,
        // Остальные сочетания не описывают монтаж.
        _ => false,
    }
}
