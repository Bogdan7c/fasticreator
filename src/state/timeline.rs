//! Состояние таймлайна: инструмент, зум, флаги режимов и маркеры линейки.
//! Типы инструментов таймлайна живут здесь, рядом со своим состоянием.

// Импортируем точное время документа.
use crate::model::time::Time;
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
    pub markers: Vec<Time>,
}

// Реализация начального состояния таймлайна.
impl Default for TimelineState {
    // Возвращаем спокойные стартовые значения.
    fn default() -> Self {
        // Собираем структуру с нейтральными значениями.
        Self {
            // Стартуем с безопасного инструмента выбора.
            tool: TimelineTool::Select,
            // Зум по умолчанию: два пикселя на секунду; геометрию переделает шаг 09.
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
            markers: Vec::new(),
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
    pub fn fit(&mut self, width: f32, duration: Time) {
        // Отрицательную длительность считаем нулевой, защищая деление.
        let duration = if duration.is_negative() {
            Time::ZERO
        } else {
            duration
        };
        // Переводим длительность в секунды только для пиксельной геометрии.
        let duration_secs = duration.as_secs_f64().max(0.1);
        // Делим ширину на длительность для масштаба.
        let scale = (width / duration_secs as f32).clamp(0.5, 16.0);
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
    // Создать уникальный маркер по времени документа с допуском одного кадра.
    pub fn add_marker(&mut self, position: Time, frame_duration: Time) {
        // Не плодим идентичные маркеры при повторном клике.
        if self.marker_exists(position, frame_duration) {
            return;
        }
        // Сохраняем позицию маркера для отрисовки на линейке.
        self.markers.push(position);
    }
    // Проверить, есть ли маркер в пределах допуска от переданной позиции.
    fn marker_exists(&self, position: Time, frame_duration: Time) -> bool {
        // Сравниваем позиции в тиках документа без потери точности.
        self.markers.iter().any(|marker| {
            // Сравниваем разницу тиков с допуском в тиках одного кадра.
            (marker.ticks() - position.ticks()).abs() < frame_duration.ticks()
        })
    }
}

// Тесты состояния таймлайна: зум, вписывание, маркеры.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    use super::*;
    use crate::model::rational::Rational;
    use crate::model::settings::FrameRate;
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
        state.fit(1200.0, Time::try_from_secs_f64(540.0).unwrap());
        // Утверждаем масштаб около двух пикселей на секунду.
        assert!((state.pixels_per_second - 1200.0 / 540.0).abs() < f32::EPSILON);
    }
    // Проверяем уникальность повторного маркера на той же позиции при разных частотах кадров.
    #[test]
    // Тест дедупликации маркеров.
    fn duplicate_markers_are_ignored() {
        // Создаём состояние по умолчанию.
        let mut state = TimelineState::default();
        // Берём частоту 30 кадров в секунду.
        let fast = FrameRate::whole(30).unwrap();
        // Берём позицию ровно на границе кадра 12 секунд.
        let position = Time::try_from_secs_f64(12.0).unwrap();
        // Дважды ставим маркер на ту же позицию при 30 fps.
        state.add_marker(position, fast.frame_duration());
        // Второй раз сдвигаемся лишь на четверть кадра — это дедуплицируется.
        state.add_marker(
            position
                .checked_add(
                    fast.frame_duration()
                        .multiplied(Rational::new(1, 4).unwrap())
                        .unwrap(),
                )
                .unwrap(),
            fast.frame_duration(),
        );
        // Утверждаем, что сохранился только один маркер при 30 fps.
        assert_eq!(state.markers.len(), 1);
        // Берём частоту 60 кадров в секунду с вдвое меньшим допуском.
        let slow = FrameRate::whole(60).unwrap();
        // Создаём свежее состояние, чтобы не спорить с оставшимся маркером.
        let mut state = TimelineState::default();
        // Ставим первый маркер при 60 fps.
        state.add_marker(position, slow.frame_duration());
        // Шаг четверть кадра при 60 fps меньше допуска 1/60, но больше половины допуска 1/30.
        state.add_marker(
            position
                .checked_add(
                    slow.frame_duration()
                        .multiplied(Rational::new(1, 4).unwrap())
                        .unwrap(),
                )
                .unwrap(),
            slow.frame_duration(),
        );
        // Утверждаем, что допуск зависит от переданного кадра, а не от зашитой 1/30.
        assert_eq!(state.markers.len(), 1);
        // Ставим второй маркер на расстоянии трёх кадров 60 fps.
        state.add_marker(
            position
                .checked_add(
                    slow.frame_duration()
                        .multiplied(Rational::whole(3))
                        .unwrap(),
                )
                .unwrap(),
            slow.frame_duration(),
        );
        // Утверждаем, что заметно разные позиции сохраняются обе.
        assert_eq!(state.markers.len(), 2);
    }
}
