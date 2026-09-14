//! Состояние плеера: воспроизведение, плейхед и масштаб холста превью.
//! Часы плеера — служебные и не выходят наружу через pub-поля.

// Импортируем точное время документа.
use crate::model::settings::FrameRate;
// Импортируем тип времени документа.
use crate::model::time::Time;

// Состояние плеера как единая область ответственности.
#[derive(Debug, Clone)]
// Объявляем публичную структуру состояния плеера.
pub struct PlayerState {
    // Идёт ли воспроизведение (пока только крутит плейхед-заглушку).
    pub is_playing: bool,
    // Позиция плейхеда в тиках документа.
    pub playhead: Time,
    // Масштаб холста превью в процентах.
    pub preview_zoom: f32,
    // Время предыдущего кадра egui для расчёта реального шага воспроизведения.
    last_playback_instant: Option<f64>,
}

// Реализация начального состояния плеера.
impl Default for PlayerState {
    // Возвращаем спокойные стартовые значения.
    fn default() -> Self {
        // Собираем структуру с нейтральными значениями.
        Self {
            // Воспроизведение выключено.
            is_playing: false,
            // Плейхед стоит в начале документа: стартовая позиция зависит от проекта.
            playhead: Time::ZERO,
            // Масштаб холста 100 процентов (по размеру).
            preview_zoom: 100.0,
            // До первого запуска времени кадра ещё нет.
            last_playback_instant: None,
        }
    }
}

// Реализация намеренных действий плеера.
impl PlayerState {
    // Переключить воспроизведение и сбросить часы до следующего кадра.
    pub fn toggle_playback(&mut self) {
        // Инвертируем флаг воспроизведения.
        self.is_playing = !self.is_playing;
        // Первый кадр после паузы не должен добавлять время простоя.
        self.last_playback_instant = None;
    }
    // Установить плейхед по времени документа с границами проекта.
    pub fn set_playhead(&mut self, position: Time, duration: Time) {
        // Проект отрицательной длительности не существует: такой конец считаем нулём.
        let end = if duration.is_negative() {
            Time::ZERO
        } else {
            duration
        };
        // Ограничиваем позицию снизу нулём.
        let position = if position.is_negative() {
            Time::ZERO
        } else {
            position
        };
        // Ограничиваем позицию сверху длительностью проекта.
        self.playhead = if position > end { end } else { position };
    }
    // Останавливаем воспроизведение перед скраббингом.
    //
    // Пауза нужна потому, что часы плеера и мышь спорят за одну позицию: пока идёт игра,
    // плейхед уезжает из-под курсора, и перетаскивание превращается в борьбу с воспроизведением.
    pub fn pause_for_scrub(&mut self) {
        // Воспроизведение прекращается.
        self.is_playing = false;
        // Часы сбрасываются: следующий запуск не утащит простой.
        self.last_playback_instant = None;
    }

    // Продвинуть плейхед по абсолютному времени egui и вернуть необходимость перерисовки.
    pub fn tick(&mut self, instant_secs: f64, duration: Time) -> bool {
        // При паузе очищаем часы, чтобы не накопить простой между запусками.
        if !self.is_playing {
            self.last_playback_instant = None;
            return false;
        }
        // Первый кадр только запоминает время, но не скачет вперёд.
        let Some(previous_instant) = self.last_playback_instant else {
            self.last_playback_instant = Some(instant_secs);
            return true;
        };
        // Сохраняем время текущего кадра до раннего выхода на конце медиа.
        self.last_playback_instant = Some(instant_secs);
        // Защищаем состояние от отрицательного шага при смене системных часов.
        let elapsed = (instant_secs - previous_instant).max(0.0);
        // Переводим отрезок времени egui в тики документа; переполнение недостижимо:
        // шаг одного кадра пренебрежимо мал, а при ошибке перевода плейхед не двигается.
        let Ok(step) = Time::try_from_secs_f64(elapsed) else {
            // Недостижимая ошибка перевода: плейхед остаётся на месте, оставляя плеер активным.
            return true;
        };
        // Прибавляем шаг к плейхеду; на границе времени зажимаемся к концу.
        let next = self
            .playhead
            .checked_add(step)
            .unwrap_or(Time::from_ticks(i64::MAX));
        // Конец воспроизведения: отрицательной длительности у документа не бывает.
        let end = if duration.is_negative() {
            Time::ZERO
        } else {
            duration
        };
        // Переводим плейхед на рассчитанную позицию с ограничением длиной медиа.
        self.set_playhead(next, end);
        // Автоматически останавливаемся точно на последнем кадре.
        if self.playhead >= end {
            // Останавливаем воспроизведение на границе.
            self.is_playing = false;
            // Сбрасываем часы, чтобы следующий запуск не утащил простой.
            self.last_playback_instant = None;
            // Дальше двигать нечему: UI не должен запросить следующий кадр.
            return false;
        }
        // Пока плеер активен, UI должен запросить следующий кадр.
        true
    }
    // Перейти на заданное число кадров вперёд или назад с частотой проекта.
    #[allow(dead_code)]
    // Разрешаем неиспользование: покадровые кнопки подключит будущий транспорт.
    pub fn step_frames(&mut self, frame_count: i32, frame_rate: FrameRate, duration: Time) {
        // Считаем шаг как длительность одного кадра по частоте проекта.
        let frame = frame_rate.frame_duration();
        // Разбиваем шаг и направление: отрицательные кадры идут назад.
        let shift = frame
            // Считаем суммарное смещение в тиках одного кадра.
            .ticks()
            // Переполнение недостижимо для человеческих чисел кадров и частот проекта.
            .checked_mul(i64::from(frame_count).abs())
            // Недостижимый перебор тиков укрепляем нулевым смещением.
            .unwrap_or(Time::ZERO.ticks());
        // Складываем или вычитаем смещение в зависимости от направления шага.
        let next = if frame_count >= 0 {
            // Прямой шаг прибавляет тики.
            self.playhead.checked_add(Time::from_ticks(shift))
        } else {
            // Обратный шаг вычитает тики.
            self.playhead.checked_sub(Time::from_ticks(shift))
        };
        // Ставим позицию через единый метод с ограничением границ;
        // переполнение при сложении недостижимо и укрепляем плейхед нулём.
        self.set_playhead(next.unwrap_or(Time::ZERO), duration);
        // Останавливаем воспроизведение: ручной seek имеет приоритет.
        self.is_playing = false;
    }
}

// Тесты плеера: воспроизведение, продвижение, границы.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля плеера.
    use super::*;
    // Проверяем переключение воспроизведения туда и обратно.
    #[test]
    // Тест тумблера воспроизведения.
    fn playback_toggles() {
        // Создаём состояние по умолчанию.
        let mut state = PlayerState::default();
        // Запоминаем стартовый флаг.
        let was = state.is_playing;
        // Переключаем один раз.
        state.toggle_playback();
        // Утверждаем, что флаг инвертировался.
        assert_eq!(state.is_playing, !was);
        // Утверждаем, что стартовая позиция не зависит от проекта.
        assert_eq!(state.playhead, Time::ZERO);
    }
    // Проверяем пользовательский путь play, автоматического движения и покадровой паузы.
    #[test]
    fn player_advances_playhead_and_steps_frames() {
        // Готовим длительность медиа в тиках документа.
        let duration = Time::try_from_secs_f64(184.0).unwrap();
        // Частота проекта для покадровых шагов.
        let frame_rate = FrameRate::whole(30).unwrap();
        // Создаём состояние по умолчанию.
        let mut state = PlayerState::default();
        // Ставим плейхед на стартовую позицию клика по линейке.
        state.set_playhead(Time::try_from_secs_f64(50.5).unwrap(), duration);
        // Включаем воспроизведение через ту же команду, что использует кнопка Player.
        state.toggle_playback();
        // Первый кадр только запоминает часы UI.
        assert!(state.tick(100.0, duration));
        // Второй кадр спустя полсекунды должен продвинуть позицию.
        assert!(state.tick(100.5, duration));
        // Утверждаем синхронное продвижение плейхеда на полсекунды.
        assert_eq!(state.playhead, Time::try_from_secs_f64(51.0).unwrap());
        // Покадровая команда останавливает playback и делает ровно один кадр шага.
        state.step_frames(1, frame_rate, duration);
        // Утверждаем остановку по явной ручной команде пользователя.
        assert!(!state.is_playing);
        // Утверждаем позицию на кадр правее автоматического состояния.
        assert_eq!(
            state.playhead,
            Time::try_from_secs_f64(51.0)
                .unwrap()
                .checked_add(frame_rate.frame_duration())
                .unwrap()
        );
    }
    // Проверяем установку плейхеда с обрезкой по границам.
    #[test]
    // Тест клика по линейке времени.
    fn playhead_clamps_to_bounds() {
        // Готовим длительность медиа в тиках документа.
        let duration = Time::try_from_secs_f64(60.0).unwrap();
        // Создаём состояние по умолчанию.
        let mut state = PlayerState::default();
        // Ставим плейхед в середину проекта.
        state.set_playhead(Time::try_from_secs_f64(30.0).unwrap(), duration);
        // Утверждаем точную позицию.
        assert_eq!(state.playhead, Time::try_from_secs_f64(30.0).unwrap());
        // Ставим плейхед за конец проекта.
        state.set_playhead(Time::try_from_secs_f64(999.0).unwrap(), duration);
        // Утверждаем обрезку по длительности.
        assert_eq!(state.playhead, duration);
        // Ставим плейхед до начала проекта.
        state.set_playhead(Time::try_from_secs_f64(-5.0).unwrap(), duration);
        // Утверждаем обрезку по нулю.
        assert_eq!(state.playhead, Time::ZERO);
    }
}
