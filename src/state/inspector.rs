//! Состояние инспектора: выбранные вкладки и подвкладки правой панели.
//! Сами значения параметров хранятся на клипах модели (ClipStyle), здесь только навигация.

// Вкладка правой панели свойств.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем разделы инспектора нейтральными именами.
pub enum InspectorTab {
    // Геометрия клипа: масштаб, позиция, поворот.
    Video,
    // Громкость и затухания.
    Audio,
    // Скорость воспроизведения.
    Speed,
    // Появление и исчезновение.
    Animation,
    // Цветокоррекция.
    Adjustment,
}

// Реализация списка вкладок инспектора.
impl InspectorTab {
    // Возвращаем все вкладки слева направо.
    pub fn all() -> Vec<Self> {
        // Собираем вектор из пяти разделов.
        vec![
            // Раздел видео.
            Self::Video,
            // Раздел аудио.
            Self::Audio,
            // Раздел скорости.
            Self::Speed,
            // Раздел анимации.
            Self::Animation,
            // Раздел цветокоррекции.
            Self::Adjustment,
        ]
    }
    // Подпись вкладки для кнопки верхней полосы.
    pub fn label(&self) -> &'static str {
        // Выбираем строку по варианту.
        match self {
            // Подпись видео.
            Self::Video => "Video",
            // Подпись аудио.
            Self::Audio => "Audio",
            // Подпись скорости.
            Self::Speed => "Speed",
            // Подпись анимации.
            Self::Animation => "Animation",
            // Подпись коррекции.
            Self::Adjustment => "Adjustment",
        }
    }
}

// Подвкладка раздела Видео в инспекторе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем подразделы свойств видео.
pub enum VideoSubtab {
    // Основные параметры: размер и позиция.
    Basic,
    // Вырезание фона.
    Cutout,
    // Маски формы.
    Mask,
    // Улучшение картинки.
    Enhance,
}

// Реализация списка подвкладок видео.
impl VideoSubtab {
    // Возвращаем все подвкладки слева направо.
    pub fn all() -> Vec<Self> {
        // Собираем вектор из четырёх подразделов.
        vec![
            // Основное.
            Self::Basic,
            // Вырезание.
            Self::Cutout,
            // Маска.
            Self::Mask,
            // Улучшение.
            Self::Enhance,
        ]
    }
    // Подпись подвкладки для кнопки переключения.
    pub fn label(&self) -> &'static str {
        // Выбираем строку по варианту.
        match self {
            // Подпись основного.
            Self::Basic => "Basic",
            // Подпись вырезания.
            Self::Cutout => "Cutout",
            // Подпись маски.
            Self::Mask => "Mask",
            // Подпись улучшения.
            Self::Enhance => "Enhance",
        }
    }
}

// Состояние инспектора как единая область ответственности.
#[derive(Debug, Clone)]
// Объявляем публичную структуру состояния инспектора.
pub struct InspectorState {
    // Выбранный раздел правой панели.
    pub tab: InspectorTab,
    // Выбранная подвкладка раздела Видео.
    pub video_subtab: VideoSubtab,
}

// Реализация начального состояния инспектора.
impl Default for InspectorState {
    // Возвращаем спокойные стартовые значения.
    fn default() -> Self {
        // Собираем структуру с нейтральными значениями.
        Self {
            // Инспектор стартует с видео.
            tab: InspectorTab::Video,
            // Подвкладка видео стартует с основного.
            video_subtab: VideoSubtab::Basic,
        }
    }
}

// Реализация намеренных действий инспектора.
impl InspectorState {
    // Выбрать раздел инспектора осмысленным методом.
    pub fn select_tab(&mut self, tab: InspectorTab) {
        // Записываем новую вкладку инспектора.
        self.tab = tab;
    }
    // Выбрать подвкладку видео осмысленным методом.
    pub fn select_video_subtab(&mut self, subtab: VideoSubtab) {
        // Записываем новую подвкладку в состояние.
        self.video_subtab = subtab;
    }
}

// Тесты состояния инспектора: выбор вкладок.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля инспектора.
    use super::*;
    // Проверяем выбор подвкладки видео.
    #[test]
    // Тест подвкладки инспектора.
    fn video_subtab_is_selected() {
        // Создаём состояние по умолчанию.
        let mut state = InspectorState::default();
        // Выбираем подвкладку маски.
        state.select_video_subtab(VideoSubtab::Mask);
        // Утверждаем, что подвкладка запомнилась.
        assert_eq!(state.video_subtab, VideoSubtab::Mask);
    }
    // Проверяем выбор главной вкладки инспектора.
    #[test]
    // Тест главной вкладки инспектора.
    fn inspector_tab_is_selected() {
        // Создаём состояние по умолчанию.
        let mut state = InspectorState::default();
        // Выбираем раздел аудио.
        state.select_tab(InspectorTab::Audio);
        // Утверждаем, что раздел запомнился.
        assert_eq!(state.tab, InspectorTab::Audio);
    }
}
