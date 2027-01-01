//! Цвета интерфейса. Каждый цвет назван по роли, а не по виду: панель просит «вторичный текст»,
//! и одна и та же строка кода верно рисуется в тёмной и в светлой теме.
//!
//! Сами значения лежат только в [`palettes`]: там две палитры рядом, строка к строке.

pub mod egui_style;
pub mod fonts;
mod palettes;
pub mod shape;

use egui::Color32;
use serde::{Deserialize, Serialize};

/// Картинка рисуется своими цветами. Это не краска, а множитель egui «без подкрашивания».
pub const UNTINTED: Color32 = Color32::WHITE;

/// Какая палитра на экране.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[cfg(test)]
impl ThemeMode {
    pub const ALL: [Self; 2] = [Self::Dark, Self::Light];
}

/// Что выбрал человек. Хранится в настройках окна.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    Dark,
    Light,
    /// Следовать за рабочим столом.
    System,
}

impl ThemeChoice {
    /// Порядок строк в меню.
    pub const ALL: [Self; 3] = [Self::Dark, Self::Light, Self::System];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::System => "System",
        }
    }

    /// Палитра для этого выбора. Пока рабочий стол не ответил, интерфейс тёмный.
    pub fn mode(self, system: Option<egui::Theme>) -> ThemeMode {
        match (self, system) {
            (Self::Light, _) | (Self::System, Some(egui::Theme::Light)) => ThemeMode::Light,
            (Self::Dark, _) | (Self::System, _) => ThemeMode::Dark,
        }
    }
}

/// Цвета условной картинки: небо, солнце и холм.
#[derive(Debug, Clone, Copy)]
pub struct SceneColors {
    pub sky: Color32,
    pub sun: Color32,
    pub hill: Color32,
}

/// Рисунки на плитках эффектов. Они показывают, что эффект делает с цветным кадром,
/// поэтому остаются цветными и одинаковы в обеих темах.
#[derive(Debug, Clone, Copy)]
pub struct SampleArt {
    pub day: SceneColors,
    /// Вторая сцена нужна переходам: видно, что картинка сменяется.
    pub dusk: SceneColors,
    pub warm_filter: Color32,
    /// Линии и подписи поверх рисунка.
    pub ink: Color32,
    pub shade: Color32,
    /// Кадр под образцом титра: на нём видны и светлые, и тёмные буквы.
    pub title: Color32,
    /// Фон под рисунком из файла: на нём видны и белый логотип, и чёрный.
    pub drawing: Color32,
}

/// Все цвета интерфейса.
#[derive(Debug, Clone)]
pub struct AppTheme {
    pub mode: ThemeMode,

    // Поверхности, от дальней к ближней.
    pub window_bg: Color32,
    pub panel_bg: Color32,
    /// Тонкая линия по краю панели.
    pub panel_edge: Color32,
    pub timeline_bg: Color32,
    /// Полоса дорожки под клипами.
    pub lane_bg: Color32,
    /// Место вокруг кадра в просмотре. Нейтральное: цвет рядом искажал бы цвет видео.
    pub stage_bg: Color32,
    pub frame_bg: Color32,
    pub card_bg: Color32,
    /// Подложка миниатюры, пока картинки нет, и поля вокруг вертикального кадра.
    pub media_bg: Color32,
    pub menu_bg: Color32,

    // Текст и значки.
    pub text_primary: Color32,
    pub text_secondary: Color32,
    /// Недоступный контрол виден, но с рабочим его не спутать.
    pub text_disabled: Color32,

    // Единственный цвет интерфейса: Export, плейхед и выделение.
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_pressed: Color32,
    /// Слабая заливка акцентом: выделенный текст, цель броска.
    pub accent_soft: Color32,
    pub on_accent: Color32,
    /// Самая заметная из серых заливок: Import, Play, главный ответ в вопросе.
    pub contrast: Color32,
    pub contrast_hover: Color32,
    pub contrast_pressed: Color32,
    pub on_contrast: Color32,

    // Контролы.
    pub surface_raised: Color32,
    pub surface_hover: Color32,
    pub surface_pressed: Color32,
    pub surface_selected: Color32,
    pub border_control: Color32,
    pub focus_ring: Color32,
    pub field_bg: Color32,
    pub field_border: Color32,
    pub switch_on: Color32,
    pub switch_off: Color32,
    pub switch_knob_on: Color32,
    pub switch_knob_off: Color32,
    pub slider_track: Color32,
    pub slider_fill: Color32,
    pub slider_knob: Color32,

    // Таймлайн.
    pub clip_video: Color32,
    pub clip_audio: Color32,
    pub clip_text: Color32,
    pub clip_shape: Color32,
    /// Слой эффектов.
    pub clip_layer: Color32,
    /// Картинка составного клипа.
    pub clip_compound: Color32,
    pub clip_label: Color32,
    pub clip_meta: Color32,
    pub clip_missing: Color32,
    pub clip_waveform: Color32,
    /// Полупрозрачная пелена выключенного клипа.
    pub clip_veil: Color32,
    pub fade_shade: Color32,
    /// Линия скорости и ручки на ней. Под линией клип затемнён, поэтому она светлая в любой теме.
    pub speed_line: Color32,
    pub speed_shade: Color32,
    pub fade_line: Color32,
    pub lock_hatch: Color32,
    pub transition_fill: Color32,
    pub marker: Color32,

    // Поверх чужого содержимого: подписи на кадре, на миниатюре, затемнение под диалогом.
    pub overlay_bg: Color32,
    pub overlay_text: Color32,
    pub backdrop: Color32,
    pub popup_shadow: Color32,

    // Сигналы. Кроме акцента только они и бывают цветными.
    /// Ошибка или правка, которая задевает соседа.
    pub conflict: Color32,
    pub level_normal: Color32,
    pub level_loud: Color32,

    // Цветовые приборы. Их плашка тёмная в обеих темах: на белом следа не видно.
    pub scope_bg: Color32,
    pub scope_grid: Color32,
    pub scope_text: Color32,
    pub scope_red: Color32,
    pub scope_green: Color32,
    pub scope_blue: Color32,
    /// Пунктир «до правки».
    pub scope_before: Color32,

    pub sample: SampleArt,
}

impl AppTheme {
    pub const fn of(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => palettes::DARK,
            ThemeMode::Light => palettes::LIGHT,
        }
    }
}

impl Default for AppTheme {
    fn default() -> Self {
        Self::of(ThemeMode::Dark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Яркость по WCAG.
    fn luminance(color: Color32) -> f32 {
        let [r, g, b, _] = egui::Rgba::from(color).to_array();
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
        a.max(b) / a.min(b)
    }

    /// Подпись должна читаться на своей поверхности. 4,5 — принятый порог для мелкого текста.
    #[test]
    fn text_is_readable_in_both_themes() {
        for mode in ThemeMode::ALL {
            let t = AppTheme::of(mode);
            for (name, text, surface) in [
                ("текст на панели", t.text_primary, t.panel_bg),
                ("текст на карточке", t.text_primary, t.card_bg),
                ("вторичный на панели", t.text_secondary, t.panel_bg),
                ("вторичный на окне", t.text_secondary, t.window_bg),
                ("вторичный в меню", t.text_secondary, t.menu_bg),
                ("выбранный контрол", t.text_primary, t.surface_selected),
                ("текст в поле", t.text_primary, t.field_bg),
                ("на акценте", t.on_accent, t.accent),
                ("на акценте под курсором", t.on_accent, t.accent_hover),
                ("на контрастной кнопке", t.on_contrast, t.contrast_pressed),
                ("имя видео", t.clip_label, t.clip_video),
                ("имя звука", t.clip_label, t.clip_audio),
                ("имя титра", t.clip_label, t.clip_text),
                ("имя фигуры", t.clip_label, t.clip_shape),
                ("длина фигуры", t.clip_meta, t.clip_shape),
                ("имя слоя", t.clip_label, t.clip_layer),
                ("длина слоя", t.clip_meta, t.clip_layer),
                ("длина видео", t.clip_meta, t.clip_video),
                ("длина титра", t.clip_meta, t.clip_text),
                ("нет файла", t.clip_label, t.clip_missing),
                ("ошибка", t.conflict, t.panel_bg),
            ] {
                let value = contrast(text, surface);
                assert!(value >= 4.5, "{mode:?}, {name}: {value:.2}");
            }
            // Линиям и заливкам хватает трёх: их не читают, а замечают.
            for (name, mark, surface) in [
                ("плейхед", t.accent, t.lane_bg),
                ("выделение на видео", t.accent, t.lane_bg),
                ("включённый тумблер", t.switch_on, t.panel_bg),
                ("бегунок", t.slider_knob, t.panel_bg),
                ("волна", t.clip_waveform, t.clip_audio),
                ("маркер", t.marker, t.timeline_bg),
            ] {
                let value = contrast(mark, surface);
                assert!(value >= 3.0, "{mode:?}, {name}: {value:.2}");
            }
        }
    }

    /// Монохром — это не только название: поверхности и текст без заметного оттенка.
    #[test]
    fn interface_is_monochrome_except_the_accent() {
        for mode in ThemeMode::ALL {
            let t = AppTheme::of(mode);
            for color in [
                t.window_bg,
                t.panel_bg,
                t.panel_edge,
                t.lane_bg,
                t.stage_bg,
                t.card_bg,
                t.menu_bg,
                t.text_primary,
                t.text_secondary,
                t.text_disabled,
                t.surface_raised,
                t.surface_hover,
                t.surface_pressed,
                t.surface_selected,
                t.field_bg,
                t.switch_on,
                t.switch_off,
                t.slider_track,
                t.slider_fill,
                t.slider_knob,
                t.marker,
            ] {
                let [r, g, b, _] = color.to_array();
                let spread = r.max(g).max(b) - r.min(g).min(b);
                assert!(spread <= 10, "{mode:?}: {color:?}");
            }
        }
    }

    /// Цвет, записанный мимо палитры, не переключится вместе с темой.
    #[test]
    fn colors_are_written_only_in_the_palettes() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut folders = vec![root.join("src"), root.join("crates/fasticreator-ui/src")];
        let mut stray = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if path.is_dir() {
                    // Тестам числа можно, а палитры — единственное законное место.
                    if name != "theme" && !name.ends_with("tests") {
                        folders.push(path);
                    }
                } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let code = text.split("#[cfg(test)]\nmod tests").next().unwrap();
                    stray.extend(
                        written_colors(code).map(|color| format!("{}: {color}", path.display())),
                    );
                }
            }
        }
        assert!(stray.is_empty(), "{stray:#?}");
    }

    /// Цвета-числа и названные цвета egui; цвет, посчитанный из переменных, сюда не входит.
    fn written_colors(code: &str) -> impl Iterator<Item = &str> {
        code.split("Color32::").skip(1).filter_map(|rest| {
            let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_')?;
            let (name, arguments) = rest.split_at(end);
            let literal = arguments
                .strip_prefix('(')
                .is_some_and(|inside| inside.trim_start().starts_with(|c: char| c.is_numeric()));
            let constant = name.chars().all(|c| c.is_uppercase() || c == '_');
            // `PLACEHOLDER` — не цвет, а пометка «назовут при рисовании»: надпись только меряют.
            let named = constant && !["TRANSPARENT", "PLACEHOLDER"].contains(&name);
            ((name.starts_with("from_") && literal) || named).then_some(name)
        })
    }

    #[test]
    fn system_choice_follows_the_desktop() {
        use egui::Theme;
        assert_eq!(
            ThemeChoice::System.mode(Some(Theme::Light)),
            ThemeMode::Light
        );
        assert_eq!(ThemeChoice::System.mode(Some(Theme::Dark)), ThemeMode::Dark);
        assert_eq!(ThemeChoice::System.mode(None), ThemeMode::Dark);
        // Явный выбор сильнее рабочего стола.
        assert_eq!(ThemeChoice::Dark.mode(Some(Theme::Light)), ThemeMode::Dark);
        assert_eq!(ThemeChoice::Light.mode(Some(Theme::Dark)), ThemeMode::Light);
    }
}
