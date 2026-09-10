//! Состояние плеера: воспроизведение, плейхед и масштаб холста превью.
//! Часы плеера — служебные и не выходят наружу через pub-поля.

// Состояние плеера как единая область ответственности.
#[derive(Debug, Clone)]
// Объявляем публичную структуру состояния плеера.
pub struct PlayerState {
    // Идёт ли воспроизведение (пока только крутит плейхед-заглушку).
    pub is_playing: bool,
    // Позиция плейхеда в секундах.
    pub playhead_secs: f64,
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
            // Плейхед стоит на той же позиции, что и на референсе.
            playhead_secs: 50.5,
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
    // Установить плейхед в секунды с границами проекта.
    pub fn set_playhead(&mut self, seconds: f64, duration: f64) {
        // Ограничиваем позицию от нуля до длительности проекта.
        self.playhead_secs = seconds.clamp(0.0, duration.max(0.0));
    }
    // Продвинуть плейхед по абсолютному времени egui и вернуть необходимость перерисовки.
    pub fn tick(&mut self, instant_secs: f64, duration: f64) -> bool {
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
        // Переводим плейхед на рассчитанную позицию с ограничением длиной медиа.
        self.set_playhead(self.playhead_secs + elapsed, duration);
        // Автоматически останавливаемся точно на последнем кадре.
        if self.playhead_secs >= duration.max(0.0) {
            self.is_playing = false;
            self.last_playback_instant = None;
            return false;
        }
        // Пока плеер активен, UI должен запросить следующий кадр.
        true
    }
    // Перейти на заданное число кадров вперёд или назад с частотой 30 fps.
    #[allow(dead_code)]
    // Разрешаем неиспользование: покадровые кнопки подключит будущий транспорт.
    pub fn step_frames(&mut self, frame_count: i32, duration: f64) {
        // Один кадр занимает одну тридцатую секунды.
        let step_secs = f64::from(frame_count) / 30.0;
        // Останавливаем воспроизведение: ручной seek имеет приоритет.
        self.is_playing = false;
        // Ставим позицию через единый метод с ограничением границ.
        self.set_playhead(self.playhead_secs + step_secs, duration);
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
    }
    // Проверяем пользовательский путь play, автоматического движения и покадровой паузы.
    #[test]
    fn player_advances_playhead_and_steps_frames() {
        // Создаём состояние на позиции, совпадающей с демонстрационным роликом.
        let mut state = PlayerState::default();
        // Включаем воспроизведение через ту же команду, что использует кнопка Player.
        state.toggle_playback();
        // Первый кадр только запоминает часы UI.
        assert!(state.tick(100.0, 184.0));
        // Второй кадр спустя половину секунды должен продвинуть позицию.
        assert!(state.tick(100.5, 184.0));
        // Утверждаем синхронное продвижение плейхеда на полсекунды.
        assert!((state.playhead_secs - 51.0).abs() < f64::EPSILON);
        // Покадровая команда останавливает playback и делает точный один кадр шага.
        state.step_frames(1, 184.0);
        // Утверждаем остановку по явной ручной команде пользователя.
        assert!(!state.is_playing);
        // Утверждаем позицию на один кадр правее автоматического состояния.
        assert!((state.playhead_secs - (51.0 + 1.0 / 30.0)).abs() < f64::EPSILON);
    }
    // Проверяем установку плейхеда с обрезкой по границам.
    #[test]
    // Тест клика по линейке времени.
    fn playhead_clamps_to_bounds() {
        // Создаём состояние по умолчанию.
        let mut state = PlayerState::default();
        // Ставим плейхед в середину проекта.
        state.set_playhead(30.0, 60.0);
        // Утверждаем точную позицию.
        assert_eq!(state.playhead_secs, 30.0);
        // Ставим плейхед за конец проекта.
        state.set_playhead(999.0, 60.0);
        // Утверждаем обрезку по длительности.
        assert_eq!(state.playhead_secs, 60.0);
        // Ставим плейхед до начала проекта.
        state.set_playhead(-5.0, 60.0);
        // Утверждаем обрезку по нулю.
        assert_eq!(state.playhead_secs, 0.0);
    }
}
