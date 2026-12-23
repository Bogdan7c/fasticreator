//! Что панель знает о стабилизации выделенного клипа.

#[derive(Debug, Clone, Default, PartialEq)]
pub enum SteadyView {
    /// Клип о ней не просил или выделено не одно и то же.
    #[default]
    Absent,
    /// Готовая доля, от нуля до единицы.
    Working(f32),
    Ready {
        /// Во сколько раз приближена картинка.
        zoom: f32,
        /// Удалось ли сделать то, о чём просили.
        is_held: bool,
    },
    Failed(String),
}
