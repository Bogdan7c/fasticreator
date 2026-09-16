//! Корневое UI-состояние: тонкий агрегат над подсостояниями зон окна.
//! Тонкий агрегат: подбор клипа, имя проекта, уведомления и ссылки на зоны.

// Импортируем подсостояния зон окна.
use super::{
    canvas::CanvasState, library::LibraryState, player::PlayerState, timeline::TimelineState,
};
// Импортируем набор выделенных клипов: выделение — состояние интерфейса, а не документа.
use super::selection::ClipSelection;
// Импортируем состояние работы с маркерами линейки.
use super::marker::MarkerState;
// Импортируем точное время документа.
use crate::model::time::Time;
// Импортируем устойчивый идентификатор клипа.
use crate::model::ids::ClipId;
// Маршрутизатор document shortcuts хранит только последнюю активную область, не layout и не ввод.

/// Зона, которая последней получила document-фокус указателем.
///
/// Состояние принадлежит UI, а не маршрутизатору: маршрутизатор лишь читает его, чтобы
/// опасный shortcut не угадал объект в другой области окна.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorInputZone {
    /// Нет активной рабочей зоны: монтажная клавиша не выбирает цель сама.
    #[default]
    None,
    /// Таймлайн: selection, Delete, Split, Copy/Paste и zoom относятся к нему.
    Timeline,
    /// Preview: transport и покадровый шаг доступны без выбора клипа.
    Preview,
}

// Корневое состояние интерфейса.
#[derive(Debug, Clone, Default)]
// Объявляем публичную структуру корневого состояния.
pub struct UiState {
    // Состояние библиотеки ассетов.
    pub library: LibraryState,
    // Состояние нижнего таймлайна.
    pub timeline: TimelineState,
    // Состояние плеера и превью.
    pub player: PlayerState,
    // Режим и временные данные editor-overlay поверх preview.
    pub canvas: CanvasState,
    // Выделенные клипы: порядок выделения и главный клип для инспектора.
    // Поле закрыто: набор меняют только методы этого типа, иначе порядок и главный клип разъедутся.
    selection: ClipSelection,
    // Выбранный маркер линейки и активное перетаскивание маркера.
    pub marker: MarkerState,
    // Название проекта из верхнего бара.
    pub project_name: String,
    // Последнее объяснение команды монтажа для видимого UI-отклика.
    pub last_notice: Option<String>,
    // Последняя зона, в которой пользователь работал с документом указателем.
    input_zone: EditorInputZone,
    // Открыта ли справка горячих клавиш: это временное окно, не часть проекта.
    shortcuts_open: bool,
}

// Реализация начального состояния для первого кадра.
impl UiState {
    // Заменить имя проекта: так шапка показывает открытый файл, а не прежнее название.
    pub fn set_project_name(&mut self, name: impl Into<String>) {
        // Сохраняем готовую строку имени проекта.
        self.project_name = name.into();
    }

    // Пометить рабочую зону после прямого действия указателем.
    pub fn activate_input_zone(&mut self, zone: EditorInputZone) {
        self.input_zone = zone;
    }

    // Отдать активную зону маршрутизатору клавиатуры без доступа к внутреннему полю.
    pub const fn input_zone(&self) -> EditorInputZone {
        self.input_zone
    }

    // Открыть или закрыть справку shortcut-ов через явный API состояния окна.
    pub fn set_shortcuts_open(&mut self, open: bool) {
        self.shortcuts_open = open;
    }

    // Проверить, перекрывает ли справка документный ввод.
    pub const fn shortcuts_open(&self) -> bool {
        self.shortcuts_open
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
    // Выделить клип по устойчивому идентификатору документа: одиночное выделение.
    pub fn select_clip(&mut self, clip_id: ClipId) {
        // Одиночное выделение заменяет прежний набор и делает клип главным.
        self.selection.select_only(clip_id);
    }
    // Снять выделение со всех клипов.
    pub fn clear_selection(&mut self) {
        // Пустой набор означает «ничего не выделено».
        self.selection.clear();
    }
    // Проверить, выделен ли конкретный клип.
    pub fn is_clip_selected(&self, clip_id: ClipId) -> bool {
        // Ищем клип в наборе выделения.
        self.selection.contains(clip_id)
    }
    // Отдать набор выделения на чтение: панели показывают выделенные клипы.
    pub fn selection(&self) -> &ClipSelection {
        // Возвращаем набор без изменяемого доступа.
        &self.selection
    }
    // Отдать главный выделенный клип: его свойства показывает инспектор.
    pub fn primary_clip(&self) -> Option<ClipId> {
        // Главный клип — последний выделенный.
        self.selection.primary()
    }
    // Переключить выделение клипа: выделен — снять, не выделен — добавить.
    pub fn toggle_clip_selection(&mut self, clip_id: ClipId) {
        // Переключение сохраняет порядок остальных клипов.
        self.selection.toggle(clip_id);
    }
    // Заменить или дополнить выделение набором клипов: так работает рамка выделения.
    pub fn set_selection(&mut self, clips: &[ClipId], additive: bool) {
        // Режим добавления приходит от модификатора клавиатуры.
        self.selection.set_all(clips, additive);
    }
    // Оставить в выделении только клипы, которые ещё есть в документе.
    pub fn retain_selection(&mut self, keep: impl Fn(ClipId) -> bool) {
        // Проверку задаёт вызывающий код: он знает содержимое документа.
        self.selection.retain(keep);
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
