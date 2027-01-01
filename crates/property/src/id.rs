//! Постоянное имя эффекта, ручки или варианта списка.
use std::collections::HashSet;
use std::fmt;
use std::sync::{Mutex, PoisonError};

/// Имя, на которое ссылаются проект, ключи анимации и программное управление.
///
/// Копируется как число: ручку адресуют и команды правки, и ключи на таймлайне. Для этого текст
/// каждого имени хранится один раз до конца работы программы. Длина имени ограничена, а разных
/// имён столько, сколько ручек в каталоге, поэтому память на них не растёт.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(&'static str);

static KNOWN: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);

impl Id {
    pub const MAX_LENGTH: usize = 64;

    /// Имя из строчных латинских букв, цифр, `-` и `_`, которое начинается с буквы.
    /// `None` — так назвать нельзя.
    pub fn new(name: &str) -> Option<Self> {
        let starts_well = name.starts_with(|first: char| first.is_ascii_lowercase());
        let allowed = |letter: u8| matches!(letter, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_');
        if !starts_well || name.len() > Self::MAX_LENGTH || !name.bytes().all(allowed) {
            return None;
        }
        // Паника соседнего потока не портит набор: он только пополняется целыми именами.
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        let known = known.get_or_insert_default();
        if let Some(existing) = known.get(name) {
            return Some(Self(existing));
        }
        let kept: &'static str = Box::leak(name.to_owned().into_boxed_str());
        known.insert(kept);
        Some(Self(kept))
    }

    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for Id {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Id({})", self.0)
    }
}

impl essence::Essence for Id {
    fn tell(&self, words: &mut essence::Words<'_>) {
        // Имя ручки — латинские буквы, цифры и черта: кавычки ему не нужны.
        words.word(self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_name_is_stored_once() {
        let first = Id::new("streak-length").unwrap();
        let second = Id::new(&String::from("streak-length")).unwrap();
        assert_eq!(first, second);
        assert!(std::ptr::eq(first.as_str(), second.as_str()));
        assert_ne!(first, Id::new("streak_length").unwrap());
    }

    /// Имя становится и ключом в проекте, и именем папки: путей и пробелов в нём быть не может.
    #[test]
    fn names_that_could_break_a_file_are_refused() {
        let long = "a".repeat(Id::MAX_LENGTH + 1);
        for name in [
            "",
            "Radius",
            "1st",
            "-x",
            "../up",
            "a b",
            "длина",
            "a.b",
            &long,
        ] {
            assert_eq!(Id::new(name), None, "{name}");
        }
        assert!(Id::new(&long[1..]).is_some());
    }
}
