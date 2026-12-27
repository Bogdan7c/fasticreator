//! Личность проекта: чем один проект отличается от другого, даже если содержимое у них одно.
//!
//! Она лежит рядом с документом, а не внутри: отмена её не возвращает, и на сравнение документов она не влияет.
use std::fmt;

/// Случайное число, которого нет больше ни у одного проекта.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProjectId(u128);

impl ProjectId {
    pub const fn from_random(bits: u128) -> Self {
        Self(bits)
    }

    /// Читает запись из файла проекта. `None` — это не она.
    pub fn parse(text: &str) -> Option<Self> {
        let id = Self(u128::from_str_radix(text, 16).ok()?);
        // Другая запись того же числа — чужая: двух имён у проекта быть не должно.
        (id.to_string() == text).then_some(id)
    }
}

impl fmt::Display for ProjectId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:032x}", self.0)
    }
}

impl fmt::Debug for ProjectId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "ProjectId({self})")
    }
}

/// Кто этот проект и от кого он отделился.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectIdentity {
    pub id: ProjectId,
    /// Проект, копией которого этот был записан.
    pub copied_from: Option<ProjectId>,
}

impl ProjectIdentity {
    pub const fn new(id: ProjectId) -> Self {
        Self {
            id,
            copied_from: None,
        }
    }

    /// Личность независимой копии.
    #[must_use]
    pub const fn copied_as(self, id: ProjectId) -> Self {
        Self {
            id,
            copied_from: Some(self.id),
        }
    }
}

/// Порт: откуда берутся личности. Документ о случайности и часах не знает.
pub trait IdentitySource: fmt::Debug + Send + Sync {
    /// Личность, которой ещё никому не давали.
    fn fresh(&self) -> ProjectId;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identity_is_written_one_way_only() {
        let id = ProjectId::from_random(0xab);
        let text = id.to_string();
        assert_eq!(text.len(), 32);
        assert_eq!(ProjectId::parse(&text), Some(id));
        for stranger in ["ab", "", "not a number", &text.to_uppercase()] {
            assert_eq!(ProjectId::parse(stranger), None, "{stranger}");
        }
    }
}
