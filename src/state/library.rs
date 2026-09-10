//! Состояние библиотеки: вкладки, подразделы, выбор карточки, поиск, сетка.
//! Сами типы разделов живут в model::library, выбор пользователя — здесь.

// Импортируем вкладку библиотеки для хранения выбора полосы.
use crate::model::library::LibraryTab;
// Импортируем подраздел библиотеки для левой колонки.
use crate::model::library::LibrarySection;

// Состояние библиотеки как единая область ответственности.
#[derive(Debug, Clone)]
// Объявляем публичную структуру состояния библиотеки.
pub struct LibraryState {
    // Выбранный раздел верхней полосы библиотеки.
    pub tab: LibraryTab,
    // Выбранный подраздел левой колонки библиотеки.
    pub section: LibrarySection,
    // Выбранная карточка библиотеки для рамки, может отсутствовать.
    pub selected_card: Option<usize>,
    // Число колонок сетки миниатюр: 1 или 3.
    pub grid_columns: usize,
    // Строка поиска в библиотеке.
    pub search: String,
}

// Реализация начального состояния библиотеки.
impl Default for LibraryState {
    // Возвращаем спокойные стартовые значения.
    fn default() -> Self {
        // Собираем структуру с нейтральными значениями.
        Self {
            // Стартуем с раздела медиа.
            tab: LibraryTab::Media,
            // Стартуем с локальных файлов.
            section: LibrarySection::Local,
            // Карточка изначально не выбрана.
            selected_card: None,
            // Сетка стартует с трёх колонок.
            grid_columns: 3,
            // Поиск изначально пустой.
            search: String::new(),
        }
    }
}

// Реализация намеренных действий библиотеки.
impl LibraryState {
    // Выбрать раздел библиотеки осмысленным методом.
    pub fn select_tab(&mut self, tab: LibraryTab) {
        // Записываем новую вкладку в состояние.
        self.tab = tab;
        // Сбрасываем выбор карточки, сетка сменилась.
        self.selected_card = None;
    }
    // Выбрать подраздел левой колонки осмысленным методом.
    pub fn select_section(&mut self, section: LibrarySection) {
        // Записываем новый подраздел в состояние.
        self.section = section;
    }
    // Выбрать карточку библиотеки по индексу в сетке.
    pub fn select_card(&mut self, index: usize) {
        // Запоминаем индекс карточки для рамки.
        self.selected_card = Some(index);
    }
    // Проверить, выбрана ли карточка с таким индексом.
    pub fn is_card_selected(&self, index: usize) -> bool {
        // Сравниваем с хранимым индексом.
        self.selected_card == Some(index)
    }
    // Переключить вид сетки между одной и тремя колонками.
    pub fn toggle_grid_view(&mut self) {
        // Меняем три колонки на одну и наоборот.
        self.grid_columns = if self.grid_columns == 1 { 3 } else { 1 };
    }
}

// Тесты состояния библиотеки: выбор и вид сетки.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля библиотеки.
    use super::*;
    // Проверяем выбор подраздела библиотеки.
    #[test]
    // Тест подраздела левой колонки.
    fn library_section_is_selected() {
        // Создаём состояние по умолчанию.
        let mut state = LibraryState::default();
        // Выбираем подраздел полки.
        state.select_section(LibrarySection::Library);
        // Утверждаем, что подраздел запомнился.
        assert_eq!(state.section, LibrarySection::Library);
    }
    // Проверяем выбор карточки библиотеки.
    #[test]
    // Тест рамки выбранной карточки.
    fn library_card_is_selected() {
        // Создаём состояние по умолчанию.
        let mut state = LibraryState::default();
        // Выбираем третью карточку.
        state.select_card(2);
        // Утверждаем, что проверка видит выбор.
        assert!(state.is_card_selected(2));
        // Утверждаем, что соседняя не выбрана.
        assert!(!state.is_card_selected(1));
    }
    // Проверяем переключение вида сетки туда и обратно.
    #[test]
    // Тест тумблера колонок сетки.
    fn grid_view_toggles() {
        // Создаём состояние по умолчанию.
        let mut state = LibraryState::default();
        // Запоминаем стартовое число колонок.
        let was = state.grid_columns;
        // Переключаем один раз.
        state.toggle_grid_view();
        // Утверждаем, что число колонок сменилось.
        assert_ne!(state.grid_columns, was);
        // Переключаем второй раз.
        state.toggle_grid_view();
        // Утверждаем возврат к стартовому значению.
        assert_eq!(state.grid_columns, was);
    }
    // Проверяем сброс выбора карточки при смене вкладки.
    #[test]
    // Тест консистентности выбора карточки.
    fn tab_switch_resets_card_selection() {
        // Создаём состояние и выбираем карточку.
        let mut state = LibraryState::default();
        state.select_card(0);
        // Меняем вкладку.
        state.select_tab(LibraryTab::Audio);
        // Утверждаем, что выбор карточки сброшен.
        assert!(state.selected_card.is_none());
    }
}
