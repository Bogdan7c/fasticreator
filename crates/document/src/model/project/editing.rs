//! Монтажные команды документа: единственные места, где проект меняется изнутри.
//! Порядок один для всех команд: сначала проверки (существование, блокировка, время,
//! совместимость вида), и только потом запись. Отказ не оставляет частичных изменений.
//! Текстов для пользователя здесь нет: причины отказа типизированы и переводятся в UI.

use crate::model::knowledge::Knowledge;
use crate::model::project::NewTrackPlace;
// Импортируем стиль клипа: правки свойств приходят готовым значением.
use crate::model::clip_style::{ClipStyle, StyleEdit};
// Импортируем типизированные keyframe-параметры: команды не знают о полях хранения дорожки.
// Импортируем причину отказа модели: добавление источника тоже проверяется.
use crate::model::error::ModelError;
// Импортируем устойчивые идентификаторы документа.
use crate::model::ids::{ClipId, LinkGroupId, MarkerId, MediaId, TrackId};
// Импортируем маркер линейки и его причины отказа.
use crate::model::marker::{Marker, MarkerOpError, normalize_marker_name};
// Импортируем вид материала и описание источника: дорожка принимает только совместимые клипы.
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
// Импортируем настройки проекта: команда может заменить их целиком.
use crate::model::settings::{ProjectSettings, SettingsEdit};
// Импортируем точное время и полуоткрытые интервалы.
use crate::model::time::{Time, TimeRange};

// Импортируем типы владельца документа из родительского модуля.
use super::ends::start_shift;
use super::{
    Clip, ClipEdge, ClipFades, ClipMotion, ClipOpError, ClipSpec, EditOutcome, Placement, Project,
    SpeedCurve, Track, TrackKind, TrackState,
};

// Реализация правок клипа: их зовёт только владелец документа.
impl Clip {
    // Меняем ход по материалу, сохраняя диапазон источника.
    // Именно так работает монтаж: точка входа и выход из материала остаются теми же,
    // а длина клипа на таймлайне пересчитывается. `available` — сколько материала есть
    // у источника после точки входа: накопленное округление за его конец не выносится.
    // `frame` — длина кадра монтажа: конец, который округления увели с сетки, на неё вернётся.
    fn set_speed(&mut self, speed: SpeedCurve, available: Option<Time>, frame: Time) {
        let before = self.clone();
        // Запоминаем длительность источника до изменения записи.
        let used = self.source_range().duration();
        let source_duration = available.map_or(used, |available| used.min(available));
        // Новая длина на таймлайне: длительность источника, делённая на новую скорость.
        let source_end = Time::from_ticks(
            self.source_start
                .ticks()
                .saturating_add(source_duration.ticks()),
        );
        let exact = speed.length_between(self.source_start, source_end);
        let material_end = available.map(|available| plus(self.source_start, available));
        let fits = |length: Time| {
            material_end.is_none_or(|end| speed.advance(self.source_start, length) <= end)
        };
        let timeline_duration = Some(healed_length(exact, frame))
            .filter(|length| fits(*length))
            .unwrap_or(exact);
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
        // Ключи и маски остаются на своих кадрах, а не на своих секундах.
        self.follow_picture(&before);
    }

    /// Ключи остаются на своих кадрах, а край клипа ушёл с `old_timeline` на `timeline`.
    fn follow_trimmed_edge(
        &mut self,
        edge: ClipEdge,
        old_timeline: TimeRange,
        timeline: TimeRange,
    ) {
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
                    self.keep_animation(removed, old_timeline.duration());
                } else {
                    // Расширение влево добавляет постоянный участок: прежние ключи сдвигаются вправо.
                    let extension = Time::from_ticks(removed.ticks().saturating_neg());
                    self.shift_animation(extension);
                }
            }
            ClipEdge::End => {
                if timeline.duration() < old_timeline.duration() {
                    self.keep_animation(Time::ZERO, timeline.duration());
                }
            }
        }
    }

    // Заменяем геометрию клипа после обрезки края: диапазон и точка входа меняются вместе.
    pub(super) fn set_geometry(&mut self, timeline: TimeRange, source_start: Time) {
        // Новый диапазон на таймлайне уже проверен вызывающей командой.
        self.timeline = timeline;
        // Точка входа в материал сдвинулась вместе с границей клипа.
        self.source_start = source_start;
    }
}

/// Каждая смена скорости округляет длину вниз. Без этого «ускорил и вернул» оставляло бы клип
/// на пару тиков короче целого числа кадров, и всё, что правее, сходило бы с сетки.
fn healed_length(length: Time, frame: Time) -> Time {
    let healed = on_frame_grid(length, frame);
    if healed > Time::ZERO { healed } else { length }
}

/// Ближайшая граница кадра, если время отошло от неё только из-за округления; иначе оно само.
pub(super) fn on_frame_grid(time: Time, frame: Time) -> Time {
    /// Меньше двух миллионных секунды: столько съедает округление, но не рука.
    const SLACK: i64 = 64;
    let frames = (time.ticks() + frame.ticks() / 2).div_euclid(frame.ticks());
    let whole = Time::from_ticks(frames * frame.ticks());
    if (whole.ticks() - time.ticks()).abs() <= SLACK {
        whole
    } else {
        time
    }
}

fn plus(time: Time, by: Time) -> Time {
    Time::from_ticks(time.ticks().saturating_add(by.ticks()))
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
    pub(crate) fn add_media_source(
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
    pub(crate) fn add_track(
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
        self.tracks_mut().push(track);
        // Возвращаем идентификатор, чтобы дальше ставить на дорожку клипы.
        id
    }

    // Придумываем имя новой дорожки этого вида.
    //
    // Имя — содержимое документа, поэтому придумывает его модель, а не панель: так у него
    // одно место и один вид («V2», «A3», «T1»). Нумерация продолжает число дорожек того же
    // вида, а не ищет свободный номер: повтор имени безвреден, дорожки адресуются значениями.
    pub fn next_track_name(&self, kind: TrackKind) -> String {
        // Считаем, сколько дорожек этого вида уже есть в документе.
        let count = self
            .tracks()
            .iter()
            .filter(|track| track.kind() == kind)
            .count();
        // Следующий номер продолжает нумерацию с единицы.
        let number = u32::try_from(count).unwrap_or(u32::MAX).saturating_add(1);
        super::track_cleanup::automatic_name(kind, number)
    }

    // Ставим клип на новую дорожку нужного вида над указанной дорожкой.
    //
    // Так работает перескок клипа, которому не хватило места на главной дорожке: дорожка
    // и переезд — одна правка, поэтому в истории остаётся одна запись. Готовый переезд
    // отменяется как единое целое, и пустой дорожки после отмены не остаётся.
    pub(crate) fn move_clip_to_new_track(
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
        let moved = source.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        let kind = self.seating_of(moved)?.home();
        // Якорная дорожка обязана существовать: над ней встанет новая.
        let position = self.new_track_index(place)?;
        // Имя новой дорожки придумывает модель: это содержимое документа.
        let name = self.next_track_name(kind);
        // Выдаём идентификатор новой дорожке.
        let track_id = self.ids.track();
        // Собираем дорожку и вставляем её прямо над якорной.
        self.tracks_mut()
            .insert(position, Track::new(track_id, kind, &name));
        // Переезд идёт обычной командой: проверки у него те же, что и у любого перемещения.
        match self.move_clip(clip, track_id, start) {
            // Переезд состоялся: дорожка остаётся в документе.
            Ok(_) => Ok(track_id),
            // Переезд не состоялся: убираем созданную дорожку, чтобы не оставлять мусор.
            Err(error) => {
                // Удаляем дорожку по идентификатору: она пуста, клипов в ней нет.
                self.tracks_mut().retain(|track| track.id() != track_id);
                // Отдаём причину отказа как есть.
                Err(error)
            }
        }
    }

    // Добавляем клип на дорожку и отдаём его идентификатор.
    pub(crate) fn add_clip(
        &mut self,
        // Дорожка, на которую встаёт клип.
        track_id: TrackId,
        // Описание нового клипа.
        spec: ClipSpec,
    ) -> Result<ClipId, ClipOpError> {
        // Собираем клип до изменения документа: отказ не оставит частичных правок.
        let mut clip = Clip::from_spec(&mut self.ids, spec);
        self.dress_new_clip(&mut clip);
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
        let seating = self.seating_of(&clip)?;
        // Находим дорожку, иначе сообщаем точную причину отказа.
        let Some(track) = self.track_mut(track_id) else {
            return Err(ClipOpError::TrackNotFound);
        };
        // Не даём менять клипы на заблокированной дорожке.
        if track.locked {
            return Err(ClipOpError::TrackLocked);
        }
        if !seating.accepts(track.kind()) {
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
        let seating = self.seating_of_spec(spec)?;
        // Место проверяется тем же правилом, что и перемещение клипа.
        if spec.is_adjustment() && self.is_main_track(track) {
            return Ok(Placement::Refused(ClipOpError::LayerOnMainTrack));
        }
        Ok(self.plan_insert(
            track,
            seating,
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
    pub(crate) fn insert_clip_checked(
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

    // Удаляем клип по идентификатору и возвращаем его вызывающему коду.
    pub(crate) fn delete_clip(
        &mut self,
        clip_id: ClipId,
        knowledge: &Knowledge,
    ) -> Result<Clip, ClipOpError> {
        // Находим дорожку, которой принадлежит клип.
        let Some(track_index) = self.track_index_of_clip(clip_id) else {
            return Err(ClipOpError::ClipNotFound);
        };
        // Не даём изменить содержимое заблокированной дорожки.
        if self.tracks()[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        self.release_children_of(&[clip_id], knowledge);
        // Забираем клип у дорожки: владелец вернул себе право распорядиться им.
        let removed = self.tracks_mut()[track_index]
            .take_clip(clip_id)
            // Клип исчез между проверкой и извлечением: сообщаем честную причину.
            .ok_or(ClipOpError::ClipNotFound)?;
        // Переход хранит обе стороны boundary по ID: после удаления клипа dangling ссылка
        // не остаётся ни в документе, ни в сохранённом файле.
        self.remove_transitions_for_clip(clip_id);
        Ok(removed)
    }

    // Разрезаем клип в позиции `at` и отдаём идентификатор правой части.
    pub(crate) fn split_clip(&mut self, clip_id: ClipId, at: Time) -> Result<ClipId, ClipOpError> {
        // Находим дорожку, которой принадлежит клип.
        let Some(track_index) = self.track_index_of_clip(clip_id) else {
            return Err(ClipOpError::ClipNotFound);
        };
        // Не даём резать клипы на заблокированной дорожке.
        if self.tracks()[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Находим позицию клипа внутри дорожки.
        let Some(position) = self.tracks()[track_index].position_of(clip_id) else {
            return Err(ClipOpError::ClipNotFound);
        };
        // Читаем исходный клип, чтобы построить обе части.
        let original = self.tracks()[track_index].clips[position].clone();
        // Точка разреза обязана лежать строго внутри: обе части должны остаться непустыми.
        if !original.timeline().contains(at) || at == original.start() {
            return Err(ClipOpError::SplitPointOutsideClip);
        }
        // Граница переводится в clip-local шкалу до изменения диапазонов обеих частей.
        let local_at = Time::from_ticks(at.ticks().saturating_sub(original.start().ticks()));
        // Правая часть копирует содержимое, скорость и внешний вид исходного клипа.
        let mut right = original.clone();
        // Идентификатор новой части выдаём заново: это отдельный клип, а не копия.
        right.id = self.ids.clip();
        // Эффекты адресуются своими номерами: общий номер у двух клипов испортил бы файл проекта.
        right.effects = original.effects.with_fresh_ids(&mut self.ids);
        right.masks = original.masks.with_fresh_ids(&mut self.ids);
        right.silhouette = original.silhouette.with_fresh_ids(&mut self.ids);
        right.motions = original.motions.with_fresh_ids(&mut self.ids);
        // Связь остаётся у левой части: две части одной дорожки в одной группе недопустимы.
        // Новую связь правым половинам выдаёт `split_clips`.
        right.link = None;
        // Правая часть занимает время от точки разреза до прежнего конца.
        right.timeline = TimeRange::assume(at, original.end());
        // Вход в источник продолжается там, где остановилась левая часть.
        right.source_start = original.source_start_of(right.start(), right.end());
        right.fades = ClipFades::new(Time::ZERO, original.fades().fade_out());
        let left_timeline = TimeRange::assume(original.start(), at);
        let left_source_start =
            original.source_start_of(left_timeline.start(), left_timeline.end());
        let left_fades = ClipFades::new(original.fades().fade_in(), Time::ZERO);
        // Каждая часть забирает свой кусок анимации: в кадре разреза ничего не прыгает.
        right.keep_animation(local_at, original.duration());
        // Левая часть заканчивается ровно в точке разреза.
        let left = &mut self.tracks_mut()[track_index].clips[position];
        left.set_geometry(left_timeline, left_source_start);
        left.fades = left_fades;
        left.keep_animation(Time::ZERO, local_at);
        left.motions.divide(&mut right.motions, local_at);
        if let Some(physics) = &mut right.physics {
            physics.go_on_from(local_at);
        }
        left.divide_ends(&mut right);
        // Запоминаем идентификатор правой части до вставки в список.
        let right_id = right.id();
        // Между частями могут начинаться другие клипы оверлея: вставка сохраняет
        // порядок начал и одновременно сбрасывает индекс изменённой дорожки.
        self.tracks_mut()[track_index].insert_clip(right);
        self.share_leading(clip_id, right_id);
        self.share_outside(clip_id, right_id);
        self.share_children(clip_id, right_id);
        self.share_mattes(clip_id, right_id);
        self.share_beside(clip_id, right_id);
        // Переход стоял на правом краю, а этот край теперь у новой части.
        self.hand_over_end(clip_id, right_id);
        // Переход длиннее укороченной части существовать не может.
        self.remove_invalid_transitions();
        // Возвращаем идентификатор, чтобы интерфейс выделил новую часть.
        Ok(right_id)
    }

    // Перемещаем клип на другую дорожку и/или другое время.
    // Длительность клипа сохраняется: меняются только дорожка и начало на таймлайне.
    pub(crate) fn move_clip(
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
        if self.tracks()[from_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Документ не знает отрицательного времени.
        if start.is_negative() {
            return Err(ClipOpError::NegativeTimelineStart);
        }
        // Дорожка назначения обязана существовать.
        let to_index = self
            .tracks()
            .iter()
            .position(|track| track.id() == to_track)
            .ok_or(ClipOpError::TrackNotFound)?;
        // Блокировка дорожки назначения запрещает класть на неё клипы.
        if self.tracks()[to_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Вид материала клипа обязан подойти дорожке назначения.
        let clip = self.tracks()[from_index]
            .clip(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        // Несовместимый вид дорожки отклоняем до любых правок.
        if !self
            .seating_of(clip)?
            .accepts(self.tracks()[to_index].kind())
        {
            return Err(ClipOpError::TrackKindMismatch);
        }
        // Переезд в ту же точку той же дорожки ничего не меняет.
        let timeline = clip.timeline();
        if to_track == self.tracks()[from_index].id() && start == timeline.start() {
            return Ok(EditOutcome::Unchanged);
        }
        // Собираем новый диапазон: длительность клипа сохраняется.
        let moved = TimeRange::assume(
            start,
            Time::from_ticks(start.ticks().saturating_add(timeline.duration().ticks())),
        );
        // Забираем клип у исходной дорожки.
        let mut clip = self.tracks_mut()[from_index]
            .take_clip(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        // Переносим границы клипа в новое место времени.
        clip.set_geometry(moved, clip.source_start());
        // Кладём клип на дорожку назначения с сохранением порядка по времени.
        self.tracks_mut()[to_index].insert_clip(clip);
        // Переезд может разорвать исходную boundary или перенести клип на другую дорожку.
        self.remove_invalid_transitions();
        // Переезд состоялся.
        Ok(EditOutcome::Changed)
    }

    // Обрезаем край клипа: левая граница меняет точку входа в материал, правая — длительность.
    pub(crate) fn trim_clip(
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
        if self.tracks()[track_index].locked {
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
            let source_duration = self.material_length(clip);
            // Считаем проверенную геометрию края.
            (
                trimmed_geometry(
                    clip,
                    edge,
                    at,
                    source_duration,
                    self.settings.frame_rate().frame_duration(),
                    self.trimmed_content(clip),
                )?,
                clip.timeline(),
            )
        };
        let clip = self.clip(clip_id).ok_or(ClipOpError::ClipNotFound)?;
        let ends = self.kept_ends(clip);
        let content = self.trimmed_content(clip);
        // Геометрия посчитана и проверена: можно писать в документ.
        let track = &mut self.tracks_mut()[track_index];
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
        if let Some(ends) = ends {
            let by = start_shift(edge, old_timeline.start(), timeline.start());
            clip.set_geometry(timeline, source_start);
            clip.stretch_between_ends(ends, old_timeline.duration());
            clip.shift_words(by);
        } else {
            clip.follow_trimmed_edge(edge, old_timeline, timeline);
            clip.set_geometry(timeline, source_start);
        }
        // На оверлее левый край может пересечь начала соседей. Список и индекс
        // должны отражать новые интервалы до любого следующего чтения.
        track.reorder_after_clip_geometry_change();
        if content == TrimmedContent::Stretches {
            self.fit_content(clip_id);
        }
        // После trim прежняя соседняя граница может исчезнуть или стать короче transition.
        self.remove_invalid_transitions();
        // Край действительно сдвинулся.
        Ok(EditOutcome::Changed)
    }

    // Меняем скорость клипа по устойчивому идентификатору.
    pub(crate) fn set_clip_speed(
        &mut self,
        clip_id: ClipId,
        speed: SpeedCurve,
    ) -> Result<EditOutcome, ClipOpError> {
        // Находим дорожку клипа: на заблокированной дорожке правки запрещены.
        let track_index = self
            .track_index_of_clip(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        // Инспектор не обходит замок дорожки.
        if self.tracks()[track_index].locked {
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
        let track = &mut self.tracks_mut()[track_index];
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
        let material = clip.source_range();
        let shortened = speed.length_between(material.start(), material.end());
        if shortened < frame && shortened < clip.duration() {
            return Err(ClipOpError::TooShortForSpeed);
        }
        // Меняем скорость: диапазон источника сохраняется, длина пересчитывается.
        clip.set_speed(speed, available, frame);
        // Скорость меняет конец интервала, хотя начало остаётся на месте.
        track.invalidate_clip_intervals();
        // Новая длительность может лишить transition запаса материала, поэтому сразу проверяем её.
        self.remove_invalid_transitions();
        // Скорость действительно изменилась.
        Ok(EditOutcome::Changed)
    }

    /// Меняет названные свойства вида. Остальные остаются такими, какие у клипа сейчас.
    pub(crate) fn edit_clip_style(
        &mut self,
        clip: ClipId,
        edits: &[StyleEdit],
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let known = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        let style = known.style.with_edits(edits);
        let style = style.map_err(ClipOpError::Keyframe)?;
        self.set_clip_style(clip, style, knowledge)
    }

    // Заменяем внешний вид клипа целиком: так его описывает сцена, собранная из текста.
    pub(crate) fn set_clip_style(
        &mut self,
        clip_id: ClipId,
        style: ClipStyle,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        // Клип в ряду двигают вдоль ряда: меняется просвет, а не место.
        let gap = self.gap_after(clip_id, &style, knowledge);
        // Находим дорожку клипа: на заблокированной дорожке свойства не меняются.
        let track_index = self
            .track_index_of_clip(clip_id)
            .ok_or(ClipOpError::ClipNotFound)?;
        // Проверка блокировки стоит до записи: замок дорожки нельзя обойти из панели.
        if self.tracks()[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Находим клип внутри его дорожки.
        let track = &mut self.tracks_mut()[track_index];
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
        clip.keep_gap(gap);
        // Свойства действительно изменились.
        Ok(EditOutcome::Changed)
    }

    // Меняем состояние дорожки: видимость, блокировку или звук.
    pub(crate) fn set_track_state(
        &mut self,
        track_id: TrackId,
        state: TrackState,
    ) -> Result<EditOutcome, ClipOpError> {
        // Находим дорожку по устойчивому идентификатору.
        let Some(track) = self.track_mut(track_id) else {
            return Err(ClipOpError::TrackNotFound);
        };
        // Громкость есть только у звука: у картинки её некому услышать.
        let is_sound_state = matches!(
            state,
            TrackState::Solo(_)
                | TrackState::Volume(_)
                | TrackState::Balance(_)
                | TrackState::Role(_)
                | TrackState::Ducking(_)
        );
        if is_sound_state && track.kind != TrackKind::Audio {
            return Err(ClipOpError::TrackKindMismatch);
        }
        let changed = match state {
            // Глаз в заголовке управляет видимостью дорожки.
            TrackState::Visibility(visible) => replace(&mut track.visible, visible),
            // Замок в заголовке управляет правками клипов.
            TrackState::Lock(locked) => replace(&mut track.locked, locked),
            // Динамик управляет звуком дорожки.
            TrackState::Muted(muted) => replace(&mut track.muted, muted),
            TrackState::Solo(solo) => replace(&mut track.mix.solo, solo),
            TrackState::Volume(volume) => replace(&mut track.mix.volume, volume),
            TrackState::Balance(balance) => replace(&mut track.mix.balance, balance),
            TrackState::Role(role) => replace(&mut track.mix.role, role),
            TrackState::Ducking(ducking) => replace(&mut track.mix.ducking, ducking),
        };
        // Повторное нажатие той же кнопки документ не меняет.
        Ok(changed)
    }

    /// Меняет названные настройки проекта. Остальные остаются такими, какие в документе сейчас.
    pub(crate) fn edit_settings(
        &mut self,
        edits: &[SettingsEdit],
    ) -> Result<EditOutcome, ModelError> {
        let edited = edits
            .iter()
            .try_fold(self.settings, |settings, edit| settings.with_edit(*edit));
        Ok(self.set_settings(edited?))
    }

    // Заменяем настройки проекта: размер кадра, частоту кадров и параметры звука.
    pub(crate) fn set_settings(&mut self, settings: ProjectSettings) -> EditOutcome {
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
    pub(crate) fn add_marker(&mut self, at: Time) -> Result<MarkerId, MarkerOpError> {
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
        self.markers_mut().insert(position, marker);
        // Возвращаем идентификатор нового маркера.
        Ok(marker_id)
    }

    // Сдвигаем маркер на другое время.
    pub(crate) fn move_marker(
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
        if self.markers()[position].at() == at {
            return Ok(EditOutcome::Unchanged);
        }
        // В целевом кадре уже стоит другой маркер: сдвиг отклоняем.
        if self.marker_frame_taken(at, Some(marker_id)) {
            return Err(MarkerOpError::DuplicateInFrame);
        }
        // Забираем маркер из списка, чтобы переставить его в новый порядок времени.
        let mut marker = self.markers_mut().remove(position);
        // Переносим маркер в новое время.
        marker.move_to(at);
        // Находим новое место в порядке времени.
        let target = self.marker_position(at);
        // Возвращаем маркер на линейку по новому месту.
        self.markers_mut().insert(target, marker);
        // Маркер действительно сдвинулся.
        Ok(EditOutcome::Changed)
    }

    // Удаляем маркер и возвращаем его вызывающему коду.
    pub(crate) fn delete_marker(&mut self, marker_id: MarkerId) -> Result<Marker, MarkerOpError> {
        // Находим маркер по устойчивому идентификатору.
        let position = self.marker_position_of(marker_id)?;
        // Забираем маркер с линейки.
        Ok(self.markers_mut().remove(position))
    }

    // Ставим маркеру подпись: имя нужно для различения заметок на длинной линейке.
    //
    // Пустая строка стирает подпись — это осмысленное действие, а не ошибка.
    // Слишком длинное имя отклоняется: показать обрезанное значило бы подменить ввод молча.
    pub(crate) fn rename_marker(
        &mut self,
        marker_id: MarkerId,
        name: &str,
    ) -> Result<EditOutcome, MarkerOpError> {
        // Приводим подпись к тому виду, который хранит документ.
        let normalized = normalize_marker_name(name)?;
        // Находим маркер по устойчивому идентификатору.
        let position = self.marker_position_of(marker_id)?;
        // Повторение той же подписи не создаёт записи истории.
        if self.markers()[position].name() == normalized.as_deref() {
            return Ok(EditOutcome::Unchanged);
        }
        // Записываем нормализованную подпись.
        self.markers_mut()[position].set_name(normalized);
        // Подпись действительно изменилась.
        Ok(EditOutcome::Changed)
    }

    // Связываем клипы в одну группу и отдаём её метку.
    //
    // Связь ставится явно по идентификаторам и никогда не выводится из соседства на таймлайне:
    // два клипа на соседних дорожках не становятся связанными оттого, что лежат рядом.
    // Повторный вызов на той же группе ничего не меняет: история не получает пустой записи.
    pub(crate) fn link_clips(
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
                .tracks()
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
    pub(crate) fn unlink_clips(&mut self, clips: &[ClipId]) -> Result<EditOutcome, ClipOpError> {
        // Признак настоящей правки: повторное снятие связи историю не трогает.
        let mut changed = false;
        // Перебираем клипы, у которых снимается связь.
        for clip_id in clips {
            // Клип обязан лежать на дорожке документа.
            let Some(track) = self
                .tracks()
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

    // Находим индекс дорожки, которой принадлежит клип.
    fn track_index_of_clip(&self, clip_id: ClipId) -> Option<usize> {
        // Дорожка нужна, чтобы проверить блокировку и изменить список клипов.
        self.tracks()
            .iter()
            .position(|track| track.clip(clip_id).is_some())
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
        // Составной клип может оказаться короче клипа, который его показывает: содержимое
        // укоротили уже после обрезки. Недостающее время пустое, и это не ошибка.
        if let Some(compound) = clip.compound() {
            return self.ensure_compound_fits(compound);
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
        self.markers()
            .iter()
            .position(|marker| marker.id() == marker_id)
            .ok_or(MarkerOpError::MarkerNotFound)
    }

    // Находим место маркера в порядке времени.
    pub(super) fn marker_position(&self, at: Time) -> usize {
        // Встаём перед первым маркером, который стоит позже нового.
        self.markers()
            .iter()
            .position(|existing| existing.at() > at)
            // Если таких нет, маркер идёт в конец линейки.
            .unwrap_or(self.markers().len())
    }

    // Проверяем, занят ли кадр проекта другим маркером.
    pub(super) fn marker_frame_taken(&self, at: Time, except: Option<MarkerId>) -> bool {
        // Допуск совпадения равен одному кадру проекта: ближе маркеры неразличимы.
        let frame_duration = self.settings.frame_rate().frame_duration();
        // Ищем маркер в том же кадре, пропуская сам сдвигаемый маркер.
        self.markers().iter().any(|marker| {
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
/// Что происходит с содержимым, когда у клипа двигают край.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TrimmedContent {
    /// Край открывает или прячет кусок материала.
    IsCut,
    /// Содержимое растянется вместе с клипом: материал не кончится ни с какой стороны.
    Stretches,
}

pub(super) fn trimmed_geometry(
    clip: &Clip,
    edge: ClipEdge,
    at: Time,
    source_duration: Option<Time>,
    frame: Time,
    content: TrimmedContent,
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
    if !clip.has_material() || content == TrimmedContent::Stretches {
        return Ok((timeline, clip.source_start()));
    }
    let source_start = clip.source_start_of(timeline.start(), timeline.end());
    if source_start.is_negative() {
        return Err(ClipOpError::NegativeSourceStart);
    }
    let source_end = clip.source_after(source_start, timeline.duration());
    if let Some(duration) = source_duration {
        // Обрезка не расширяет клип за материал, но и прежнее округление ей не помеха.
        let mut limit = duration.max(clip.source_range().end());
        if !clip.speed().is_normal() {
            limit = Time::from_ticks(limit.ticks().saturating_add(1));
        }
        if source_end > limit {
            return Err(ClipOpError::SourceRangeExceedsMedia);
        }
    }
    Ok((timeline, source_start))
}

/// Записывает значение и отвечает, стало ли оно другим.
fn replace<T: PartialEq>(current: &mut T, wanted: T) -> EditOutcome {
    if *current == wanted {
        return EditOutcome::Unchanged;
    }
    *current = wanted;
    EditOutcome::Changed
}
