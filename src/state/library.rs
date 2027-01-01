//! Состояние библиотеки: вкладка, запрос показа и выделение карточек.
//!
//! Здесь живёт то, что выбрал пользователь, и ничего больше: типы вкладок и правила списка
//! принадлежат модулю `library`, документ — контроллеру, а незавершённые импорты — очереди.
//! Это состояние никогда не попадает в документ проекта: вкладка и поиск — свойство окна,
//! а не монтажа.
//!
//! Выделение адресуется [`CardKey`], а не местом в сетке. Это не придирка: карточки приходят
//! из двух источников (документ и очередь импорта) и переставляются сортировкой, поэтому
//! «третий прямоугольник» после смены фильтра указывал бы на другой файл.

// Импортируем типы библиотеки: вкладки, запрос показа и адрес карточки.
use crate::library::ShelvedDrawing;
use crate::library::{
    AudioShelf, CardFilter, CardKey, CardSort, CardView, EffectShelf, LibraryQuery, LibraryTab,
};
use crate::model::project::Material;
use crate::template_shelf::{ShelvedTemplate, Template};
use crate::{model::ids::MediaId, preferences::ProxyWish};
use property::Id;
use std::collections::{BTreeSet, HashMap};

/// Свои шаблоны, какими их видит окно.
#[derive(Debug, Clone, Default)]
pub struct TemplateTiles {
    pub(crate) all: Vec<ShelvedTemplate>,
    /// Почему папку не прочесть.
    pub(crate) unreadable: Option<String>,
}

impl TemplateTiles {
    /// Прочитанный шаблон с этим номером, какого бы издания он ни был.
    pub(crate) fn of_key(&self, key: u64) -> Option<(&ShelvedTemplate, &Template)> {
        self.all.iter().find_map(|shelved| {
            let template = shelved.content.as_ref().ok()?;
            (template.mark.key == key).then_some((shelved, template.as_ref()))
        })
    }
}

// Состояние библиотеки как единая область ответственности.
#[derive(Debug, Clone)]
pub struct LibraryState {
    // Выбранная вкладка верхней полосы библиотеки.
    pub tab: LibraryTab,
    // Запрос показа: поиск, фильтр по типу, порядок и вид списка.
    pub query: LibraryQuery,
    /// Какие плитки вкладки эффектов показаны.
    pub effect_shelf: EffectShelf,
    /// Что показывает вкладка звука.
    pub audio_shelf: AudioShelf,
    /// Показывать ли эффект в просмотре, пока мышь стоит на его плитке.
    pub hover_previews: bool,
    /// Файлы, о копиях которых владелец решил сам.
    pub proxy_wishes: HashMap<MediaId, ProxyWish>,
    /// Избранные эффекты. Эффект, которого в библиотеке сейчас нет, остаётся в списке.
    pub favorites: BTreeSet<Id>,
    /// Графика из файлов, какая сейчас есть в проекте.
    pub drawings: Vec<ShelvedDrawing>,
    pub templates: TemplateTiles,
    // Выбранная карточка: адрес устойчив к смене фильтра и сортировки.
    selected: Option<CardKey>,
    // Буфер адресов карточек: панель пересобирает его каждый кадр, а память берётся один раз.
    //
    // Здесь хранятся именно адреса, а не факты карточек: факты описывают чужое состояние
    // (источник документа или строку очереди импорта), и держать их в состоянии интерфейса
    // значило бы заимствовать владельцев на всё время жизни состояния.
    card_keys: Vec<CardKey>,
}

// Реализация начального состояния библиотеки.
impl Default for LibraryState {
    // Возвращаем спокойные стартовые значения.
    fn default() -> Self {
        // Собираем состояние без выбранной карточки.
        Self {
            // Библиотека открывается вкладкой медиа.
            tab: LibraryTab::Media,
            // Запрос показа ничего не ищет и не фильтрует.
            query: LibraryQuery::default(),
            effect_shelf: EffectShelf::default(),
            audio_shelf: AudioShelf::default(),
            hover_previews: true,
            proxy_wishes: HashMap::new(),
            drawings: Vec::new(),
            templates: TemplateTiles::default(),
            favorites: BTreeSet::new(),
            // Карточка изначально не выбрана.
            selected: None,
            // Буфер адресов пуст: панель заполнит его на первом кадре.
            card_keys: Vec::new(),
        }
    }
}

// Реализация намеренных действий библиотеки.
impl LibraryState {
    // Выбрать вкладку библиотеки.
    //
    // Выделение сбрасывается: набор карточек другой вкладки не содержит прежних адресов,
    // и оставлять выделенным исчезнувший файл нельзя.
    pub fn select_tab(&mut self, tab: LibraryTab) {
        // Запрос искал среди прежних карточек: на другой вкладке он спрятал бы всё.
        if self.tab != tab {
            self.query.search.clear();
        }
        // Записываем новую вкладку в состояние.
        self.tab = tab;
        // Снимаем выделение: карточки другой вкладки — другой набор.
        self.selected = None;
    }

    // Выбрать карточку по её адресу.
    pub(super) fn select_card(&mut self, key: CardKey) {
        // Запоминаем адрес, а не место в списке.
        self.selected = Some(key);
    }

    /// Материал выбранной карточки; у незавершённого импорта его ещё нет.
    pub fn selected_material(&self) -> Option<Material> {
        self.selected?.material()
    }

    // Проверить, выбрана ли карточка с таким адресом.
    pub fn is_card_selected(&self, key: CardKey) -> bool {
        // Сравниваем адреса: смена фильтра не переназначает выделение.
        self.selected == Some(key)
    }

    // Отдать буфер адресов карточек.
    //
    // Буфер переиспользуется панелью: список карточек пересобирается каждый кадр, а память
    // под него берётся один раз. Панель забирает его на время кадра и возвращает обратно.
    pub fn card_keys_mut(&mut self) -> &mut Vec<CardKey> {
        // Отдаём буфер без копирования.
        &mut self.card_keys
    }

    // Снять выделение карточки.
    pub fn clear_card(&mut self) {
        // Пустое выделение — обычное состояние библиотеки.
        self.selected = None;
    }

    // Оставить в выделении только живые карточки.
    //
    // Так выделение переживает удаление источника и завершение импорта: адрес пропадает,
    // а не указывает на чужой файл.
    pub fn retain_card(&mut self, keep: impl Fn(CardKey) -> bool) {
        // Разбираем состояние выделения.
        if let Some(key) = self.selected
            && !keep(key)
        {
            // Карточки больше нет: снимаем выделение целиком.
            self.selected = None;
        }
    }

    // Поставить фильтр по типу материала.
    pub fn set_filter(&mut self, filter: CardFilter) {
        // Фильтр сужает список, но выделение адресовано значением и потому остаётся.
        self.query.filter = filter;
    }

    // Поставить порядок карточек.
    pub fn set_sort(&mut self, sort: CardSort) {
        // Порядок меняет места карточек, а не их адреса.
        self.query.sort = sort;
    }

    // Переключить вид списка между сеткой и списком.
    pub fn toggle_view(&mut self) {
        // Вид списка влияет только на отрисовку.
        self.query.view = self.query.view.toggled();
    }

    // Отдать вид списка.
    pub fn view(&self) -> CardView {
        // Вид нужен панели для выбора числа колонок.
        self.query.view
    }

    /// Сужен ли список: пустая вкладка и ничего не нашедший запрос — разные состояния.
    pub fn is_narrowed(&self) -> bool {
        self.is_searching() || (self.tab.mixes_kinds() && self.query.filter != CardFilter::All)
    }

    // Идёт ли поиск по имени.
    pub fn is_searching(&self) -> bool {
        // Пустая строка поиска ничего не ищет.
        self.query.is_searching()
    }
}

// Тесты состояния библиотеки: выделение адресуется значением и переживает смену фильтра.
#[cfg(test)]
mod tests {
    // Импортируем всё из родительского модуля состояния.
    use super::*;
    // Импортируем очередь импорта: идентификатор строки берётся у неё.
    use crate::library::{ImportPurpose, ImportQueue};
    // Импортируем путь материала: очередь принимает файлы.
    use crate::media::MediaPath;
    // Импортируем идентификатор источника: адрес карточки задаётся им.
    use crate::model::ids::MediaId;

    // Проверяем, что смена фильтра и сортировки не переназначает выделение.
    #[test]
    fn selection_survives_filter_and_sort_changes() {
        // Состояние библиотеки и адрес выбранной карточки.
        let mut state = LibraryState::default();
        // Берём адрес карточки источника.
        let key = CardKey::Source(MediaId::from_value(7));
        // Выбираем карточку.
        state.select_card(key);
        // Смена фильтра не трогает выделение.
        state.set_filter(CardFilter::Audio);
        assert!(state.is_card_selected(key));
        // Смена порядка тоже.
        state.set_sort(CardSort::Duration);
        assert!(state.is_card_selected(key));
        // Смена вида списка тоже.
        state.toggle_view();
        assert!(state.is_card_selected(key));
        // Выделена ровно одна карточка: чужой адрес не выделен.
        assert!(!state.is_card_selected(CardKey::Source(MediaId::from_value(8))));
    }

    // Проверяем, что смена вкладки снимает выделение, .
    #[test]
    fn tab_change_clears_the_card() {
        // Состояние библиотеки с выбранной карточкой.
        let mut state = LibraryState::default();
        // Выбираем карточку источника.
        let key = CardKey::Source(MediaId::from_value(3));
        state.select_card(key);
        // Смена вкладки снимает выделение: карточки другой вкладки — другой набор.
        state.select_tab(LibraryTab::Audio);
        assert!(!state.is_card_selected(key));
    }

    // Проверяем, что исчезнувшая карточка не остаётся выделенной.
    #[test]
    fn vanished_card_is_dropped_from_the_selection() {
        // Очередь импорта выдаёт идентификатор строки: значения берутся у владельца, а не сочиняются.
        let mut queue = ImportQueue::default();
        // Ставим в очередь один файл.
        let mut ids = Vec::new();
        queue.enqueue(
            [MediaPath::new("/media/clip.mp4").expect("путь теста не пустой")].iter(),
            ImportPurpose {
                variant: protocol::VariantId::MAIN,
                particles: None,
            },
            |_| false,
            &mut ids,
        );
        // Берём выданный идентификатор строки.
        let id = ids[0];
        // Состояние библиотеки с выбранной карточкой импорта.
        let mut state = LibraryState::default();
        // Выбираем карточку строки незавершённого импорта.
        let key = CardKey::Import(id);
        state.select_card(key);
        // Проверяем набор по живому адресу: строка ещё существует.
        state.retain_card(|key| matches!(key, CardKey::Import(_)));
        assert!(state.is_card_selected(key));
        // Строки больше нет: выделение снимается, а не остаётся на чужом файле.
        state.retain_card(|_| false);
        assert!(!state.is_card_selected(key));
    }

    // Проверяем, что вид списка переключается в обе стороны.
    #[test]
    fn view_toggles_between_grid_and_list() {
        // Новое состояние открывается сеткой.
        let mut state = LibraryState::default();
        assert_eq!(state.view(), CardView::Grid);
        // Первое переключение даёт список.
        state.toggle_view();
        assert_eq!(state.view(), CardView::List);
        // Второе возвращает сетку.
        state.toggle_view();
        assert_eq!(state.view(), CardView::Grid);
    }
}
