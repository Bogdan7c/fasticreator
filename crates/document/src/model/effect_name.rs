//! Своё имя правки: «Кожа», «Небо». Без него правка зовётся как её эффект.

/// Длиннее в списке всё равно не видно.
const MAX_LETTERS: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectName(String);

impl EffectName {
    /// Имя новой папки, пока пользователь не назвал её сам.
    pub fn of_new_folder() -> Self {
        Self("Folder".to_owned())
    }

    /// Имя без пробелов по краям и переводов строк. `None` — от набранного ничего не осталось.
    pub fn new(typed: &str) -> Option<Self> {
        let words: Vec<_> = typed.split_whitespace().collect();
        let name: String = words.join(" ").chars().take(MAX_LETTERS).collect();
        (!name.is_empty()).then_some(Self(name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl crate::model::weight::Weight for EffectName {
    fn heap(&self) -> usize {
        self.0.heap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_tidy_line() {
        let name = |typed: &str| EffectName::new(typed).map(|name| name.as_str().to_owned());
        assert_eq!(name("  Skin \n tone "), Some("Skin tone".into()));
        assert_eq!(name(" \n "), None);
        assert_eq!(name(&"я".repeat(200)).unwrap().chars().count(), MAX_LETTERS);
    }
}
