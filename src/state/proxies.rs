//! Что окно показывает о лёгких копиях.

/// Сколько кусков копий готово из тех, что нужны монтажу.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProxyProgress {
    pub ready: usize,
    pub whole: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProxiesView {
    /// `None` — всё готово или копии не нужны.
    pub progress: Option<ProxyProgress>,
    /// Кадр на экране облегчён.
    pub is_rough: bool,
}
