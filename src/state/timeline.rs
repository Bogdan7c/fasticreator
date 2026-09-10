//! Состояние таймлайна: инструмент, зум, флаги режимов и маркеры линейки.
//! Типы инструментов таймлайна живут здесь, рядом со своим состоянием.

// Инструмент, которым пользователь действует на клипах таймлайна.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем инструменты нейтральными именами.
pub enum TimelineTool {
    // Обычный выбор и снятие выбора с клипа.
    Select,
    // Разрез активного клипа в позиции плейхеда.
    Split,
}

// Состояние таймлайна как единая область ответственности.
#[derive(Debug, Clone)]
// Объявляем публичную структуру состояния таймлайна.
pub struct TimelineState {
    // Активный инструмент таймлайна.
    pub tool: TimelineTool,
    // Пикселей на секунду на таймлайне (зум дорожек).
    pub pixels_per_second: f32,
    // Прилипание клипов к плейхеду и границам.
    pub snapping: bool,
    // Редактирование связанных дорожек.
    pub linked_tracks: bool,
    // Магнит основной дорожки.
    pub main_magnet: bool,
    // Ось предпросмотра на таймлайне.
    pub preview_axis: bool,
    // Маркеры, явно созданные пользователем на линейке.
    pub markers_secs: Vec<f64>,
}

// Реализация начального состояния таймлайна.
impl Default for TimelineState {
    // Возвращаем спокойные стартовые значения.
    fn default() -> Self {
        // Собираем структуру с нейтральными значениями.
        Self {
            // Стартуем с безопасного инструмента выбора.
            tool: TimelineTool::Select,
            // Зум таймлайна показывает около девяти минут на ширине окна.
            pixels_per_second: 2.0,
            // Магнит активен по умолчанию, как в desktop-редакторах.
            snapping: true,
            // Связанные дорожки включены по умолчанию.
            linked_tracks: true,
            // Магнит основной дорожки активен.
            main_magnet: true,
            // Ось предпросмотра включена.
            preview_axis: true,
            // Маркеров в новом проекте нет.
            markers_secs: Vec::new(),
        }
    }
}

// Реализация намеренных действий таймлайна.
impl TimelineState {
    // Установить активный инструмент таймлайна.
    pub fn select_tool(&mut self, tool: TimelineTool) {
        // Сохраняем инструмент до следующей команды пользователя.
        self.tool = tool;
    }
    // Приблизить таймлайн, увеличив пиксели на секунду.
    pub fn zoom_in(&mut self) {
        // Умножаем зум на 1.2 с верхним пределом рабочего диапазона.
        self.pixels_per_second = (self.pixels_per_second * 1.2).min(16.0);
    }
    // Отдалить таймлайн, уменьшив пиксели на секунду.
    pub fn zoom_out(&mut self) {
        // Делим зум на 1.2 с нижним пределом рабочего диапазона.
        self.pixels_per_second = (self.pixels_per_second / 1.2).max(0.5);
    }
    // Вписать весь проект в доступную ширину дорожек.
    pub fn fit(&mut self, width: f32, duration: f64) {
        // Делим ширину на длительность для масштаба.
        let scale = (width / duration.max(0.1) as f32).clamp(0.5, 16.0);
        // Записываем масштаб с теми же пределами, что у зума.
        self.pixels_per_second = scale;
    }
    // Переключить привязку клипов к важным позициям таймлайна.
    pub fn toggle_snapping(&mut self) {
        // Инвертируем только флаг, которым владеет UI.
        self.snapping = !self.snapping;
    }
    // Переключить режим редактирования связанных дорожек.
    pub fn toggle_linked_tracks(&mut self) {
        // Инвертируем флаг связанных дорожек.
        self.linked_tracks = !self.linked_tracks;
    }
    // Переключить магнит основной дорожки.
    pub fn toggle_main_magnet(&mut self) {
        // Инвертируем флаг магнита.
        self.main_magnet = !self.main_magnet;
    }
    // Переключить ось предпросмотра.
    pub fn toggle_preview_axis(&mut self) {
        // Инвертируем флаг оси.
        self.preview_axis = !self.preview_axis;
    }
    // Создать уникальный маркер на текущей позиции плейхеда.
    pub fn add_marker(&mut self, playhead_secs: f64) {
        // Не плодим идентичные маркеры при повторном клике.
        if self.marker_exists(playhead_secs) {
            return;
        }
        // Сохраняем позицию маркера для отрисовки на линейке.
        self.markers_secs.push(playhead_secs);
    }
    // Проверить, есть ли маркер в пределах одного кадра от переданной позиции.
    fn marker_exists(&self, position_secs: f64) -> bool {
        // Ищем маркер в пределах одного кадра при частоте 30 fps.
        self.markers_secs
            .iter()
            .any(|marker| (marker - position_secs).abs() < 1.0 / 30.0)
    }
}

// Тесты состояния таймлайна: зум, вписывание, маркеры.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля таймлайна.
    use super::*;
    // Проверяем границы зума таймлайна.
    #[test]
    // Тест пределов приближения.
    fn zoom_stays_within_limits() {
        // Создаём состояние по умолчанию.
        let mut state = TimelineState::default();
        // Приближаем много раз подряд.
        for _ in 0..50 {
            // Каждый шаг увеличивает зум.
            state.zoom_in();
        }
        // Утверждаем верхний предел 16.
        assert!(state.pixels_per_second <= 16.0);
        // Отдаляем много раз подряд.
        for _ in 0..100 {
            // Каждый шаг уменьшает зум.
            state.zoom_out();
        }
        // Утверждаем нижний предел 0.5.
        assert!(state.pixels_per_second >= 0.5);
    }
    // Проверяем вписывание проекта в ширину.
    #[test]
    // Тест кнопки вписывания таймлайна.
    fn timeline_fits_width() {
        // Создаём состояние по умолчанию.
        let mut state = TimelineState::default();
        // Вписываем девятиминутный рабочий диапазон в 1200 пикселей.
        state.fit(1200.0, 540.0);
        // Утверждаем масштаб около двух пикселей на секунду.
        assert!((state.pixels_per_second - 1200.0 / 540.0).abs() < f32::EPSILON);
    }
    // Проверяем уникальность повторного маркера на той же позиции.
    #[test]
    // Тест дедупликации маркеров.
    fn duplicate_markers_are_ignored() {
        // Создаём состояние по умолчанию.
        let mut state = TimelineState::default();
        // Дважды ставим маркер на одну позицию.
        state.add_marker(12.0);
        state.add_marker(12.0);
        // Утверждаем, что сохранился только один.
        assert_eq!(state.markers_secs.len(), 1);
    }
}
