//! Проверка места под правку клипа: влезет ли клип сюда и что делать, если место занято.
//!
//! Команды монтажа (`move_clip`, `trim_clip`) уже проверяют существование объекта, замок
//! дорожки, вид материала и диапазон источника. Но перетаскивание на таймлайне должно знать
//! ответ **до** команды: пока клип тянут, интерфейс обязан показать, куда клип встанет,
//! а не узнать об этом после отпускания кнопки.
//!
//! Дорожки делятся на два вида, и это правило взято у оригинала:
//! - **главная видеодорожка** — базовая: на ней клипы не накладываются друг на друга;
//! - **оверлейные дорожки** (всё остальное) — слои: наложение по времени там разрешено.
//!
//! Если на главной дорожке место занято, клип ищет свободную дорожку того же вида — сначала
//! выше по стеку (так появляются оверлеи в оригинале), затем ниже. Если свободной дорожки нет,
//! план честно сообщает, что нужна новая дорожка; решение о её создании принимает вызывающий
//! код в момент подтверждения жеста, а не посреди перетаскивания.
//!
//! Сосед при этом никогда не сдвигается и не удаляется: без явно выбранного режима
//! overwrite/ripple документ такого не делает (магнит основной дорожки — шаг 11).

// Импортируем клип, дорожку и сам документ: запросы читают их, но не меняют.
use super::{Clip, Project, Track, TrackKind};
// Импортируем край клипа: обрезка бывает только у двух границ.
use super::ClipEdge;
// Импортируем причину отказа команды: план отвечает ею же, чтобы не заводить второй словарь.
use super::ClipOpError;
// Импортируем проверку геометрии края: план обрезки обязан считать её тем же кодом.
use super::editing::{track_accepts_media_kind, trimmed_geometry};
// Импортируем устойчивые идентификаторы: адресация идёт значениями, а не позициями.
use crate::model::ids::{ClipId, TrackId};
// Импортируем вид материала: вставка проверяет, примет ли дорожка такой клип.
use crate::model::media::MediaKind;
// Импортируем точное время и полуоткрытые интервалы.
use crate::model::time::{Time, TimeRange};

// Итог проверки одного места: годно, занято соседом или правка не описывает монтаж.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    // Место свободно: правка пройдёт.
    Free,
    // Место занято другим клипом: кто именно мешает, названо точно.
    Blocked {
        // Клип-сосед, с которым правка пересекается по времени.
        by: ClipId,
    },
    // Правка не описывает монтаж: причина та же, что вернула бы команда.
    Refused(ClipOpError),
}

// Реализация чтения итога: интерфейсу нужен вердикт о месте.
impl Placement {
    // Проверяем, свободно ли место.
    pub fn is_free(self) -> bool {
        // Свободно только одно состояние: остальные два означают отказ.
        matches!(self, Self::Free)
    }
}

// Положение клипа на момент начала жеста: вход плана сдвига.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlannedClip {
    // Клип, который переезжает.
    pub clip: ClipId,
    // Номер дорожки клипа в списке отображения на момент нажатия.
    pub track_index: usize,
    // Начало клипа на таймлайне на момент нажатия.
    pub start: Time,
    /// Длина клипа на момент снимка: по ней видно, сколько уже подрезали за жест.
    pub duration: Time,
}

// Снимаем положения всех клипов документа: вход планов жеста.
//
// Снимок берётся в момент нажатия, а не читается в каждом кадре: живой предпросмотр применяется
// к документу каждый кадр, поэтому «текущее место» накапливало бы сдвиг кадр за кадром.
impl Project {
    // Отдаём положения клипов всех дорожек в порядке отображения.
    pub fn clip_snapshot(&self) -> Vec<PlannedClip> {
        // Собираем положения клипов документа.
        let mut snapshot = Vec::new();
        // Перебираем дорожки в порядке отображения: номер дорожки нужен плану перемещения.
        for (track_index, track) in self.tracks().iter().enumerate() {
            // Перебираем клипы дорожки по времени.
            for clip in track.clips() {
                // Запоминаем клип, его дорожку и начало.
                snapshot.push(PlannedClip {
                    // Клип, чьё положение снимается.
                    clip: clip.id(),
                    // Номер дорожки в списке отображения.
                    track_index,
                    // Начало клипа на таймлайне.
                    start: clip.start(),
                    duration: clip.duration(),
                });
            }
        }
        // Отдаём готовый снимок.
        snapshot
    }
}

// Куда клип встанет после сдвига: выход плана.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacedClip {
    // Клип, который переезжает.
    pub clip: ClipId,
    // Дорожка, на которую он встанет.
    pub track: TrackId,
    // Начало клипа на таймлайне после сдвига.
    pub start: Time,
}

// Итог плана перемещения группы клипов.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShiftPlan {
    // Все клипы встают на эти места: предпросмотр рисуется по ним.
    Placed(Vec<PlacedClip>),
    // Место занято: интерфейс показывает конфликт до подтверждения жеста.
    Conflict {
        // Клип, который мешает на главной дорожке.
        by: ClipId,
    },
    // Правка не описывает монтаж: причина та же, что вернула бы команда.
    Refused(ClipOpError),
    // Свободной дорожки нужного вида нет: нужна новая дорожка выше указанной.
    NeedsTrack {
        // Дорожка, над которой встанент новая.
        above: TrackId,
        // Вид новой дорожки: он обязан подойти материалу клипа.
        kind: TrackKind,
    },
}

// Один шаг плана правки: то, что владелец документа выполнит одной командой.
//
// План правки собирается до изменения документа и читается как список намерений: сама правка,
// сдвинутый хвост дорожки, удалённые или обрезанные участники связи. Шаги выполняются одним
// действием, поэтому частично применённого плана не бывает.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditStep {
    // Клип переезжает на дорожку в заданное время.
    Move {
        // Клип, который переезжает.
        clip: ClipId,
        // Дорожка, на которую он встаёт.
        to_track: TrackId,
        // Новое начало клипа на таймлайне.
        start: Time,
    },
    // Край клипа сдвигается обрезкой.
    Trim {
        // Клип, у которого двигают край.
        clip: ClipId,
        // Какой край обрезают.
        edge: ClipEdge,
        // Новая позиция края на таймлайне.
        at: Time,
    },
}

impl EditStep {
    /// Клип, которого касается шаг.
    pub const fn clip(&self) -> ClipId {
        match *self {
            Self::Move { clip, .. } | Self::Trim { clip, .. } => clip,
        }
    }
}

// Итог плана правки, собранного моделью.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditPlan {
    // Правка состоит из этих шагов: они выполняются одним действием.
    Steps(Vec<EditStep>),
    // Место занято: интерфейс показывает конфликт до подтверждения.
    Blocked {
        // Клип, который мешает правке.
        by: ClipId,
    },
    // Правка не описывает монтаж: причина та же, что вернула бы команда.
    Refused(ClipOpError),
}

// Реализация read-only запросов о месте клипа.
impl Project {
    // Отдаём дорожку по устойчивому идентификатору.
    pub fn track(&self, track_id: TrackId) -> Option<&Track> {
        // Ищем дорожку по идентификатору, а не по позиции в списке.
        self.track_slice()
            .iter()
            .find(|track| track.id() == track_id)
    }

    // Отдаём дорожку, которой принадлежит клип.
    pub fn track_of_clip(&self, clip_id: ClipId) -> Option<&Track> {
        // Клип принадлежит ровно одной дорожке: ищем её по наличию клипа.
        self.track_slice()
            .iter()
            .find(|track| track.clip(clip_id).is_some())
    }

    // Отдаём главную видеодорожку: базовый слой, на котором клипы не накладываются.
    //
    // В оригинале оверлеи складываются вверх, а базовая дорожка остаётся внизу. Список дорожек
    // здесь идёт сверху вниз, поэтому главная — последняя видеодорожка списка. Если видеодорожек
    // нет вовсе, понятие не имеет смысла и наложение не ограничивается ни на одной дорожке.
    pub fn main_track(&self) -> Option<TrackId> {
        // Ищем последнюю видеодорожку списка отображения.
        self.track_slice()
            .iter()
            .rev()
            .find(|track| track.kind() == TrackKind::Video)
            .map(Track::id)
    }

    // Проверяем, является ли дорожка главной видеодорожкой.
    pub fn is_main_track(&self, track_id: TrackId) -> bool {
        // Сравниваем с единственной главной дорожкой документа.
        self.main_track() == Some(track_id)
    }

    // Проверяем, встанет ли клип на дорожку в заданное время.
    //
    // Повторяет проверки `move_clip`: план и команда не могут разойтись. Клипы того же жеста
    // (`also_moving`) соседями не считаются — они меняют место вместе.
    pub fn plan_move(
        // Документ: по нему считаются дорожки и соседи.
        &self,
        // Клип, который переезжает.
        clip: ClipId,
        // Дорожка, на которую его ставят.
        to_track: TrackId,
        // Новое начало клипа на таймлайне.
        start: Time,
        // Клипы, которые переезжают тем же жестом и потому соседями не являются.
        also_moving: &[ClipId],
    ) -> Placement {
        // Находим дорожку назначения: её вид и замок проверяются первыми.
        let Some(destination) = self.track(to_track) else {
            // Дорожки нет: правка адресует несуществующий объект.
            return Placement::Refused(ClipOpError::TrackNotFound);
        };
        // Переезжающий клип обязан существовать на своей дорожке.
        let Some(source) = self.track_of_clip(clip) else {
            // Клипа нет: правка адресует несуществующий объект.
            return Placement::Refused(ClipOpError::ClipNotFound);
        };
        // Блокировка исходной дорожки запрещает забирать с неё клипы.
        if source.locked() {
            // Причина отказа та же, что у команды перемещения.
            return Placement::Refused(ClipOpError::TrackLocked);
        }
        // Заблокированную дорожку назначения правки не трогают.
        if destination.locked() {
            // Причина отказа та же, что у команды перемещения.
            return Placement::Refused(ClipOpError::TrackLocked);
        }
        // Документ не знает отрицательного времени.
        if start.is_negative() {
            // Начало левее нуля не описывает монтаж.
            return Placement::Refused(ClipOpError::NegativeTimelineStart);
        }
        // Клип обязан лежать на своей дорожке: читаем его для расчёта будущего места.
        let Some(moved) = source.clip(clip) else {
            // Клип исчез между поиском дорожки и чтением: сообщаем честную причину.
            return Placement::Refused(ClipOpError::ClipNotFound);
        };
        // Вид материала клипа: у текста источника нет, у медиаклипа он обязан существовать.
        let media_kind = match self.media_kind_of(moved) {
            // Вид источника решает, на какую дорожку клип имеет право встать.
            Ok(kind) => kind,
            // Клип ссылается на исчезнувший источник.
            Err(error) => return Placement::Refused(error),
        };
        // Несовместимый вид дорожки отклоняем до проверки места.
        if !track_accepts_media_kind(destination.kind(), media_kind) {
            // Причина отказа та же, что у команды перемещения.
            return Placement::Refused(ClipOpError::TrackKindMismatch);
        }
        // На оверлейных дорожках наложение разрешено: это смысл слоя, а не ошибка.
        if !self.is_main_track(to_track) {
            // Место считается свободным: слои складываются друг на друга.
            return Placement::Free;
        }
        // Геометрия будущего положения: при перемещении длительность клипа сохраняется.
        let target = moved_range(moved, start);
        // На главной дорожке ищем соседа, который уже занимает это место.
        match blocking_neighbour(destination, target, Some(clip), also_moving) {
            // Сосед мешает: называем его точно, чтобы интерфейс объяснил конфликт.
            Some(by) => Placement::Blocked { by },
            // Место свободно: правка пройдёт.
            None => Placement::Free,
        }
    }

    // Проверяем, встанет ли новый край клипа на место без конфликта с соседями.
    pub fn plan_trim(
        // Документ: по нему считаются дорожка и соседи.
        &self,
        // Клип, который обрезают.
        clip: ClipId,
        // Какой край клипа двигают.
        edge: ClipEdge,
        // Новая позиция выбранного края на таймлайне.
        at: Time,
        // Клипы, которые меняют место тем же действием и потому соседями не считаются.
        //
        // Так магнит проверяет край: хвост дорожки уедет вместе с ним, и его прежнее место
        // не должно выглядеть помехой. Правка самого клипа соседей не двигает — там список пуст.
        also_moving: &[ClipId],
    ) -> Placement {
        // Находим дорожку клипа: блокировка проверяется до правки.
        let Some(track) = self.track_of_clip(clip) else {
            // Клипа нет: правка адресует несуществующий объект.
            return Placement::Refused(ClipOpError::ClipNotFound);
        };
        // Заблокированную дорожку правки не трогают.
        if track.locked() {
            // Причина отказа та же, что у команды обрезки.
            return Placement::Refused(ClipOpError::TrackLocked);
        }
        // Документ не знает отрицательного времени.
        if at.is_negative() {
            // Граница левее нуля не описывает монтаж.
            return Placement::Refused(ClipOpError::NegativeTimelineStart);
        }
        // Клип обязан лежать на своей дорожке: читаем его для расчёта новой геометрии.
        let Some(trimmed) = track.clip(clip) else {
            // Клип исчез между поиском дорожки и чтением.
            return Placement::Refused(ClipOpError::ClipNotFound);
        };
        // Длительность материала нужна только медиаклипу: у текста источника нет.
        let source_duration = trimmed
            .media_source()
            .and_then(|source_id| self.media_source(source_id))
            .map(|source| source.duration());
        // Считаем геометрию края тем же кодом, что и команда обрезки.
        let timeline = match trimmed_geometry(
            trimmed,
            edge,
            at,
            source_duration,
            self.settings().frame_rate().frame_duration(),
        ) {
            // Геометрия посчитана: дальше проверяем только соседей.
            Ok((timeline, _)) => timeline,
            // Край встал вне клипа или материал этого не позволяет: причина типизирована.
            Err(error) => return Placement::Refused(error),
        };
        // На оверлейных дорожках край заходит на соседа свободно: это слой, а не конфликт.
        if !self.is_main_track(track.id()) {
            // Место считается свободным.
            return Placement::Free;
        }
        // На главной дорожке ищем соседа, который занимает новое место края.
        match blocking_neighbour(track, timeline, Some(clip), also_moving) {
            // Сосед мешает: интерфейс покажет конфликт до подтверждения.
            Some(by) => Placement::Blocked { by },
            // Место свободно: край можно двигать.
            None => Placement::Free,
        }
    }

    // Проверяем, встанет ли **новый** клип на дорожку в заданное время.
    //
    // `plan_move` отвечает за клип, который уже лежит в документе, поэтому для карточки
    // библиотеки он не годится: у нового клипа нет ни идентификатора, ни прежнего места.
    // Проверки те же, что у `add_clip`: дорожка, её замок, вид материала, время и занятость
    // главной дорожки. Так предпросмотр переноса и команда вставки не могут разойтись.
    pub fn plan_insert(
        // Документ: по нему считаются дорожка и её соседи.
        &self,
        // Дорожка, на которую хотят поставить новый клип.
        track: TrackId,
        // Вид материала нового клипа: `None` — у клипа нет источника (текст).
        media: Option<MediaKind>,
        // Начало нового клипа на таймлайне.
        at: Time,
        // Длительность нового клипа на таймлайне.
        duration: Time,
    ) -> Placement {
        // Дорожка обязана существовать.
        let Some(destination) = self.track(track) else {
            // Дорожки нет: вставка адресует несуществующий объект.
            return Placement::Refused(ClipOpError::TrackNotFound);
        };
        // Заблокированную дорожку правки не трогают.
        if destination.locked() {
            // Причина отказа та же, что у команды вставки.
            return Placement::Refused(ClipOpError::TrackLocked);
        }
        // Документ не знает отрицательного времени.
        if at.is_negative() {
            // Начало левее нуля не описывает монтаж.
            return Placement::Refused(ClipOpError::NegativeTimelineStart);
        }
        // Клип без длительности не содержит материала: такой вставки не бывает.
        if duration.ticks() <= 0 {
            // Причина та же, что у клипа, который просит больше материала, чем есть.
            return Placement::Refused(ClipOpError::SourceRangeExceedsMedia);
        }
        // Несовместимый вид дорожки отклоняем до проверки места.
        if !track_accepts_media_kind(destination.kind(), media) {
            // Причина отказа та же, что у команды вставки.
            return Placement::Refused(ClipOpError::TrackKindMismatch);
        }
        // На оверлейных дорожках наложение разрешено: это смысл слоя, а не ошибка.
        if !self.is_main_track(track) {
            // Место считается свободным: слои складываются друг на друга.
            return Placement::Free;
        }
        // Будущее положение нового клипа: длительность известна из описания.
        let end = Time::from_ticks(at.ticks().saturating_add(duration.ticks()));
        // Полуоткрытый интервал нового клипа.
        let target = TimeRange::assume(at, end);
        // На главной дорожке ищем соседа, который уже занимает это место.
        match blocking_neighbour(destination, target, None, &[]) {
            // Сосед мешает: интерфейс покажет конфликт до подтверждения.
            Some(by) => Placement::Blocked { by },
            // Место свободно: вставка пройдёт.
            None => Placement::Free,
        }
    }

    // Планируем перемещение группы клипов с общим сдвигом по времени и по дорожкам.
    //
    // Порядок разбора: сначала проверяем запрошенное положение. Если на главной дорожке место
    // занято, клипы ищут свободную дорожку того же вида — сначала выше по стеку, затем ниже:
    // так в оригинале появляются оверлеи. Свободной дорожки нет — план сообщает, что нужна новая.
    pub fn plan_shift(
        // Документ: по нему считаются дорожки и соседи.
        &self,
        // Положения переезжающих клипов на момент начала жеста.
        moving: &[PlannedClip],
        // Клип под указателем: по строкам едут только клипы его рода, картинка или звук.
        primary: ClipId,
        // Сдвиг группы по времени.
        time_shift: Time,
        // Сдвиг по дорожкам: отрицательный означает выше по стеку.
        track_delta: i64,
    ) -> ShiftPlan {
        // Без участников планировать нечего: пустой жест не описывает перемещение.
        if moving.is_empty() {
            // Причина та же, что вернула бы команда несуществующего клипа.
            return ShiftPlan::Refused(ClipOpError::ClipNotFound);
        }
        // Считаем положение группы при сдвиге по времени.
        let targets = match self.resolve_time(moving, time_shift) {
            // Время посчитано: дальше проверяются дорожки.
            Ok(targets) => targets,
            // Правка не описывает монтаж: дальше искать нечего.
            Err(error) => return ShiftPlan::Refused(error),
        };
        // Сначала пробуем положение, которое выбрал пользователь.
        match self.place_at_delta(moving, &targets, track_delta, primary) {
            // Запрошенное положение годится: клипы встают туда, куда их вели.
            Ok(placed) => ShiftPlan::Placed(placed),
            // Положение занято: ищем свободную дорожку тем же сдвигом группы.
            Err(first) => self
                .place_nearby(moving, &targets, track_delta, primary)
                // Свободного места не нашлось: отказ объясняет, чего именно не хватает.
                .unwrap_or_else(|| self.verdict_without_room(moving, primary, first)),
        }
    }

    // Ищем положение группы на соседних дорожках: сначала выше по стеку, затем ниже.
    //
    // Возвращаем `None`, если ни одна дорожка не подошла: тогда вызывающий код объясняет отказ.
    fn place_nearby(
        // Документ: по нему считаются дорожки и соседи.
        &self,
        // Положения переезжающих клипов на момент начала жеста.
        moving: &[PlannedClip],
        // Начала клипов после сдвига по времени.
        targets: &[Time],
        // Сдвиг группы по дорожкам, который выбрал пользователь.
        track_delta: i64,
        // Клип под указателем: по строкам едут только клипы его рода.
        primary: ClipId,
    ) -> Option<ShiftPlan> {
        // Перебираем расстояния до соседних дорожек.
        for distance in 1..=self.track_slice().len() {
            // Расстояние считается в номерах дорожек.
            let Ok(distance) = i64::try_from(distance) else {
                // Список дорожек длиннее i64 не бывает: дальше искать негде.
                break;
            };
            // Ближайшая дорожка: выше по стеку важнее, потому что оверлеи растут вверх.
            for alternative in [
                track_delta.checked_sub(distance),
                track_delta.checked_add(distance),
            ] {
                // Пробуем только существующий сдвиг.
                let Some(delta) = alternative else {
                    // Такого сдвига не существует.
                    continue;
                };
                // Положение группы на этой дорожке годится: отвечаем им.
                if let Ok(placed) = self.place_at_delta(moving, targets, delta, primary) {
                    // Нашлось свободное место: клипы встанут туда.
                    return Some(ShiftPlan::Placed(placed));
                }
            }
        }
        // Свободного места нет: решение принимает вызывающий код.
        None
    }

    // Проверяем положение группы при конкретном сдвиге по дорожкам.
    //
    // Возвращаем либо готовые места, либо первый отказ. Этот же отказ сообщается вызывающему коду,
    // если свободного места так и не нашлось: он объясняет, чего именно не хватает.
    fn place_at_delta(
        // Документ: по нему считаются дорожки и соседи.
        &self,
        // Положения переезжающих клипов на момент начала жеста.
        moving: &[PlannedClip],
        // Начала клипов после сдвига по времени.
        targets: &[Time],
        // Сдвиг группы по дорожкам.
        track_delta: i64,
        // Клип под указателем: по строкам едут только клипы его рода.
        primary: ClipId,
    ) -> Result<Vec<PlacedClip>, Placement> {
        // Идентификаторы переезжающих клипов: они не считаются соседями друг другу.
        let group: Vec<ClipId> = moving.iter().map(|entry| entry.clip).collect();
        // Связанный звук остаётся на своей строке, когда картинку ведут выше, и наоборот.
        let primary_kind = self.track_of_clip(primary).map(|track| track.kind());
        // Собираем места для каждого клипа группы.
        let mut placed = Vec::with_capacity(moving.len());
        // Перебираем клипы вместе с их новым временем.
        for (entry, start) in moving.iter().zip(targets) {
            // Номер дорожки после сдвига группы.
            let follows = self
                .track_of_clip(entry.clip)
                .zip(primary_kind)
                .is_some_and(|(track, kind)| {
                    (track.kind() == TrackKind::Audio) == (kind == TrackKind::Audio)
                });
            let delta = if follows { track_delta } else { 0 };
            let Some(index) = shifted_index(entry.track_index, delta) else {
                // Дорожка за пределами списка: клип не может уехать в несуществующую дорожку.
                return Err(Placement::Refused(ClipOpError::TrackNotFound));
            };
            // Читаем дорожку-цель по её номеру в списке.
            let Some(track) = self.track_slice().get(index) else {
                // Дорожки с таким номером нет.
                return Err(Placement::Refused(ClipOpError::TrackNotFound));
            };
            // Проверяем место этого клипа теми же правилами, что и одиночное перемещение.
            let verdict = self.plan_move(entry.clip, track.id(), *start, &group);
            // Место не подошло: дальше проверять нечего.
            if !verdict.is_free() {
                // Отдаём первый же отказ: он и объяснит пользователю причину.
                return Err(verdict);
            }
            // Запоминаем место клипа для предпросмотра.
            placed.push(PlacedClip {
                // Клип, который переезжает.
                clip: entry.clip,
                // Дорожка, на которую он встанет.
                track: track.id(),
                // Время начала после сдвига.
                start: *start,
            });
        }
        // Все клипы встают на свои места.
        Ok(placed)
    }

    /// Ставит группу ровно на `track_delta` строк в сторону, не подыскивая других дорожек.
    pub(super) fn place_exactly(
        &self,
        moving: &[PlannedClip],
        primary: ClipId,
        time_shift: Time,
        track_delta: i64,
    ) -> Option<Vec<PlacedClip>> {
        let targets = self.resolve_time(moving, time_shift).ok()?;
        self.place_at_delta(moving, &targets, track_delta, primary)
            .ok()
    }

    /// Едет ли клип один, если не считать связанных с ним.
    pub fn moves_alone(&self, moving: &[PlannedClip], primary: ClipId) -> bool {
        let partners = self.linked_partners(primary);
        moving
            .iter()
            .all(|entry| entry.clip == primary || partners.contains(&entry.clip))
    }

    // Объясняем, почему группа не поместилась ни на одну дорожку.
    fn verdict_without_room(
        &self,
        moving: &[PlannedClip],
        primary: ClipId,
        verdict: Placement,
    ) -> ShiftPlan {
        // Разбираем первый отказ: не всякий отказ лечится новой дорожкой.
        match verdict {
            // Место занято соседом на главной дорожке: возможно, нужна новая дорожка.
            Placement::Blocked { by } => {
                // Новая дорожка описывает одиночный клип со своей связью: группу так не расставить,
                // потому что взаимные смещения клипов по дорожкам должны сохраниться.
                if !self.moves_alone(moving, primary) {
                    // Группе не хватило свободных дорожек: интерфейс объяснит это словами.
                    return ShiftPlan::Conflict { by };
                }
                // Вид новой дорожки обязан подойти материалу клипа.
                let Some(clip) = self.clip(primary) else {
                    // Клип исчез из документа: сообщаем честную причину.
                    return ShiftPlan::Refused(ClipOpError::ClipNotFound);
                };
                // Переводим вид материала в вид дорожки: текст живёт на текстовой дорожке.
                let kind = match self.media_kind_of(clip) {
                    // Видео и звук требуют дорожку своего вида.
                    Ok(Some(kind)) => track_kind_for(kind),
                    // Текстовый клип требует текстовую дорожку.
                    Ok(None) => TrackKind::Text,
                    // Клип ссылается на исчезнувший источник.
                    Err(error) => return ShiftPlan::Refused(error),
                };
                // Новая дорожка встанет над той, где клипы столкнулись.
                let Some(above) = self.neighbour_track(verdict) else {
                    // Соседа не нашли: без якоря новую дорожку не поставить.
                    return ShiftPlan::Conflict { by };
                };
                // Тянут звук, а место занято у его картинки: новая звуковая дорожка не поможет.
                let blocked_kind = self.track(above).map(Track::kind);
                if (blocked_kind == Some(TrackKind::Audio)) != (kind == TrackKind::Audio) {
                    return ShiftPlan::Conflict { by };
                }
                // Просим вызывающий код создать дорожку при подтверждении жеста.
                ShiftPlan::NeedsTrack { above, kind }
            }
            // Любой другой отказ новой дорожкой не лечится.
            other => ShiftPlan::Refused(match other {
                // Причина отказа переносится как есть.
                Placement::Refused(error) => error,
                // Ветка недостижима: занятое место разобрано выше.
                Placement::Free | Placement::Blocked { .. } => ClipOpError::ClipNotFound,
            }),
        }
    }

    // Отдаём дорожку, на которой лежит клип-сосед.
    fn neighbour_track(&self, verdict: Placement) -> Option<TrackId> {
        // Разбираем вердикт: дорожка есть только у занятого места.
        match verdict {
            // Ищем дорожку мешающего клипа.
            Placement::Blocked { by } => self.track_of_clip(by).map(Track::id),
            // Остальные вердикты дорожку не называют.
            _ => None,
        }
    }

    // Считаем начала клипов после сдвига по времени.
    fn resolve_time(
        &self,
        moving: &[PlannedClip],
        time_shift: Time,
    ) -> Result<Vec<Time>, ClipOpError> {
        // Собираем новое начало каждого клипа.
        let mut targets = Vec::with_capacity(moving.len());
        // Перебираем клипы жеста.
        for entry in moving {
            // Клип обязан существовать: иначе сдвиг адресует несуществующий объект.
            if self.clip(entry.clip).is_none() {
                // Клипа нет в документе.
                return Err(ClipOpError::ClipNotFound);
            }
            // Новое начало считается от сохранённого с насыщением на границе i64.
            let start = Time::from_ticks(entry.start.ticks().saturating_add(time_shift.ticks()));
            // Клип не может уехать левее начала документа: это та же причина, что у команды.
            if start.is_negative() {
                // Сдвиг выводит клип за начало проекта.
                return Err(ClipOpError::NegativeTimelineStart);
            }
            // Запоминаем посчитанное начало.
            targets.push(start);
        }
        // Все начала посчитаны.
        Ok(targets)
    }

    // Отдаём список дорожек документа.
    //
    // Отдельный метод нужен потому, что проверки места живут в этом модуле, а `tracks()`
    // объявлен в родительском: так вызовы читаются одинаково и не путаются с полями.
    fn track_slice(&self) -> &[Track] {
        // Возвращаем дорожки в порядке отображения.
        self.tracks()
    }
}

// Считаем номер дорожки после сдвига группы.
fn shifted_index(index: usize, delta: i64) -> Option<usize> {
    // Складываем номер дорожки со сдвигом без переполнения.
    let shifted = i64::try_from(index).ok()?.checked_add(delta)?;
    // Отрицательный номер дорожки не существует.
    usize::try_from(shifted).ok()
}

// Переводим вид материала в вид дорожки, которая его принимает.
pub(super) fn track_kind_for(kind: MediaKind) -> TrackKind {
    // Видеоматериал живёт на видеодорожке, звук — на звуковой.
    match kind {
        MediaKind::Video => TrackKind::Video,
        MediaKind::Audio => TrackKind::Audio,
    }
}

// Считаем будущее положение клипа при перемещении: длительность сохраняется.
fn moved_range(
    // Клип, который переезжает.
    clip: &Clip,
    // Новое начало клипа на таймлайне.
    start: Time,
) -> TimeRange {
    // Конец считается от нового начала с насыщением на границе диапазона i64.
    let end = Time::from_ticks(
        start
            .ticks()
            .saturating_add(clip.timeline().duration().ticks()),
    );
    // Обе границы уже проверены вызывающим кодом: диапазон строится без второй проверки.
    TimeRange::assume(start, end)
}

// Ищем клип дорожки, который пересекается с будущим положением правки.
//
// Переезжающий клип сам себе не мешает, а клипы того же жеста меняют место вместе с ним,
// поэтому соседями считаются только те клипы, которые остаются на месте.
fn blocking_neighbour(
    // Дорожка, на которой проверяется место.
    track: &Track,
    // Будущее положение правки на таймлайне.
    target: TimeRange,
    // Клип, который меняет место и потому соседом не является; `None` — правка создаёт новый клип.
    moved: Option<ClipId>,
    // Клипы, которые меняют место тем же жестом.
    also_moving: &[ClipId],
) -> Option<ClipId> {
    // Перебираем клипы дорожки в порядке времени.
    track
        .clips()
        .iter()
        .filter(|neighbour| Some(neighbour.id()) != moved)
        // Клипы того же жеста переезжают вместе и местом не мешают.
        .filter(|neighbour| !also_moving.contains(&neighbour.id()))
        // Пересечение полуоткрытых интервалов и есть конфликт размещения.
        .find(|neighbour| neighbour.timeline().intersects(target))
        // Отдаём идентификатор мешающего клипа для объяснения пользователю.
        .map(Clip::id)
}
