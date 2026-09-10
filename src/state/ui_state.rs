//! Корневое UI-состояние: тонкий агрегат над подсостояниями зон окна.
//! Тонкий агрегат: подбор клипа, имя проекта, уведомления и ссылки на зоны.

// Импортируем подсостояния зон окна.
use super::{
    inspector::InspectorState, library::LibraryState, player::PlayerState, timeline::TimelineState,
};
// Импортируем устойчивый идентификатор клипа.
use crate::model::ids::ClipId;
// Импортируем точное время документа.
use crate::model::time::Time;

// Корневое состояние интерфейса.
#[derive(Debug, Clone, Default)]
// Объявляем публичную структуру корневого состояния.
pub struct UiState {
    // Состояние библиотеки ассетов.
    pub library: LibraryState,
    // Состояние правой панели свойств.
    pub inspector: InspectorState,
    // Состояние нижнего таймлайна.
    pub timeline: TimelineState,
    // Состояние плеера и превью.
    pub player: PlayerState,
    // Выделенный клип по устойчивому идентификатору документа.
    pub selected_clip: Option<ClipId>,
    // Название проекта из верхнего бара.
    pub project_name: String,
    // Последнее объяснение команды монтажа для видимого UI-отклика.
    pub last_notice: Option<String>,
}

// Реализация начального состояния для первого кадра.
impl UiState {
    // Заменить имя проекта: так шапка показывает открытый файл, а не прежнее название.
    pub fn set_project_name(&mut self, name: impl Into<String>) {
        // Сохраняем готовую строку имени проекта.
        self.project_name = name.into();
    }

    // Создать состояние и задать имя проекта данным заголовком.
    pub fn with_project_name(project_name: String) -> Self {
        // Собираем обычное состояние со всеми корректными значениями зон.
        let mut state = Self::default();
        // Заменяем только заданное при создании имя проекта.
        state.project_name = project_name;
        // Возвращаем согласованное состояние интерфейса.
        state
    }
    // Выделить клип по устойчивому идентификатору документа.
    pub fn select_clip(&mut self, clip_id: ClipId) {
        // Запоминаем идентификатор клипа как выделение.
        self.selected_clip = Some(clip_id);
    }
    // Снять выделение с клипа.
    pub fn clear_selection(&mut self) {
        // Убираем выделение полностью.
        self.selected_clip = None;
    }
    // Проверить, выделен ли конкретный клип.
    pub fn is_clip_selected(&self, clip_id: ClipId) -> bool {
        // Сравниваем с хранимым идентификатором.
        self.selected_clip == Some(clip_id)
    }
    // Сохранить короткое понятное сообщение после успешной или отклонённой команды.
    pub fn notify(&mut self, text: impl Into<String>) {
        // Заменяем прошлое сообщение актуальным результатом последнего действия.
        self.last_notice = Some(text.into());
    }
    // Продвинуть плейхед плеера и вернуть необходимость перерисовки.
    pub fn tick_playback(&mut self, instant_secs: f64, duration: Time) -> bool {
        // Делегируем тик подсостоянию плеера.
        self.player.tick(instant_secs, duration)
    }
    // Переключить воспроизведение плеера.
    pub fn toggle_playback(&mut self) {
        // Делегируем переключение подсостоянию плеера.
        self.player.toggle_playback();
    }
}

// Тесты корневого состояния: выделение и сохранение имени.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем счётчик идентификаторов документа.
    use crate::model::ids::IdAllocator;
    // Импортируем всё из родительского модуля состояния.
    use super::*;
    // Проверяем выделение и снятие выделения клипа.
    #[test]
    // Тест выделения клипа.
    fn clip_selection_works() {
        // Создаём состояние по умолчанию.
        let mut state = UiState::default();
        // Заводим счётчик идентификаторов документа.
        let mut ids = IdAllocator::default();
        // Выдаём два разных идентификатора клипов.
        let first = ids.clip();
        let second = ids.clip();
        // Выделяем первый клип.
        state.select_clip(first);
        // Утверждаем, что метод проверки видит выделение.
        assert!(state.is_clip_selected(first));
        // Утверждаем, что второй клип выделением не является.
        assert!(!state.is_clip_selected(second));
        // Переключаем выделение на второй клип по идентификатору.
        state.select_clip(second);
        // Утверждаем, что выделение переехало на второй клип.
        assert!(state.is_clip_selected(second));
        // Утверждаем, что первый клип больше не выделен.
        assert!(!state.is_clip_selected(first));
        // Снимаем выделение.
        state.clear_selection();
        // Утверждаем, что выделение пропало.
        assert!(!state.is_clip_selected(first));
    }
    // Проверяем, что имя проекта переживает создание состояния.
    #[test]
    // Тест начального имени проекта.
    fn project_name_is_kept() {
        // Создаём состояние с заданным именем проекта.
        let state = UiState::with_project_name("My Project".to_string());
        // Утверждаем, что имя сохранилось.
        assert_eq!(state.project_name, "My Project");
        // Утверждаем, что подсостояния собраны по умолчанию.
        assert!(!state.player.is_playing);
        assert!(state.timeline.snapping);
    }
}
