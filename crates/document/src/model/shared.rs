//! Общая часть документа: снимки держат её вместе, пока кто-то из них её не изменит.
//!
//! Документ копируют на каждую правку: в историю, в запись, в экспорт. Поэтому клип, дорожка и монтаж лежат
//! под общим указателем. Копия документа стоит нескольких указателей, а правка одного клипа копирует этот
//! клип и списки указателей над ним.
//!
//! Изменить часть можно только через `&mut`: в этот миг она отделяется от соседей. Чтение не отделяет ничего,
//! поэтому перед записью в цикле по всем клипам сначала спрашивают, есть ли что менять.
use super::labour::Witness;
use std::{
    fmt,
    ops::{Deref, DerefMut},
    sync::Arc,
};

/// `N` — заметки о содержимом: то, что один раз посчитали по нему и не хотят считать снова. Запись их стирает,
/// поэтому устареть они не могут. В сравнение и отладочный вид заметки не входят.
pub struct Shared<T, N = ()>(Arc<Part<T, N>>);

struct Part<T, N> {
    value: T,
    notes: N,
    witness: Witness,
}

/// Копируют часть только ради записи, а после неё прежние заметки неверны.
impl<T: Clone, N: Default> Clone for Part<T, N> {
    fn clone(&self) -> Self {
        #[cfg(test)]
        PARTS_COPIED.with(|copied| copied.set(copied.get() + 1));
        Self {
            value: self.value.clone(),
            notes: N::default(),
            witness: self.witness.clone(),
        }
    }
}

#[cfg(test)]
thread_local! {
    static PARTS_COPIED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Сколько частей скопировала работа `work`: по времени лишнее копирование в проверке не поймать.
#[cfg(test)]
pub(crate) fn parts_copied(work: impl FnOnce()) -> usize {
    let before = PARTS_COPIED.with(std::cell::Cell::get);
    work();
    PARTS_COPIED.with(std::cell::Cell::get) - before
}

impl<T, N> Shared<T, N> {
    /// Та ли это самая часть. Не «равна», а одна и та же память: ответ стоит сравнения указателей.
    pub fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn notes(&self) -> &N {
        &self.0.notes
    }
}

impl<T, N: Default> Shared<T, N> {
    pub fn new(value: T) -> Self {
        Self(Arc::new(Part {
            value,
            notes: N::default(),
            witness: Witness,
        }))
    }
}

impl<T: Clone, N: Default> Shared<T, N> {
    /// Содержимое отдельно от соседей. Если их нет, ничего не копируется.
    pub fn into_own(self) -> T {
        Arc::unwrap_or_clone(self.0).value
    }
}

impl<T: PartialEq, N> Shared<T, N> {
    /// Берёт часть соседа, если содержимое одинаковое: правка могла скопировать её и ничего не изменить.
    pub fn rejoin(&mut self, other: &Self) {
        if !self.is_same(other) && **self == **other {
            self.0 = Arc::clone(&other.0);
        }
    }
}

impl<T, N> Clone for Shared<T, N> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T, N> Deref for Shared<T, N> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0.value
    }
}

impl<T: Clone, N: Default> DerefMut for Shared<T, N> {
    fn deref_mut(&mut self) -> &mut T {
        let part = Arc::make_mut(&mut self.0);
        part.notes = N::default();
        &mut part.value
    }
}

impl<T: PartialEq, N> PartialEq for Shared<T, N> {
    fn eq(&self, other: &Self) -> bool {
        self.is_same(other) || **self == **other
    }
}

impl<T: Default, N: Default> Default for Shared<T, N> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T, N: Default> From<T> for Shared<T, N> {
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

/// Отладочный вид такой же, как у самого содержимого: общее оно или нет, видно не должно быть.
impl<T: fmt::Debug, N> fmt::Debug for Shared<T, N> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(formatter)
    }
}

impl<T: essence::Essence, N> essence::Essence for Shared<T, N> {
    fn tell(&self, words: &mut essence::Words<'_>) {
        (**self).tell(words);
    }

    fn is_absent(&self) -> bool {
        (**self).is_absent()
    }
}

/// Делает тип указателем на общую часть: читается он как сама часть, а запись отделяет её от остальных снимков.
macro_rules! points_to_shared {
    ($handle:ident => $part:ty) => {
        impl $handle {
            /// Тот ли это самый экземпляр в памяти. `false` ещё не значит, что содержимое разное.
            pub fn is_same(&self, other: &Self) -> bool {
                self.0.is_same(&other.0)
            }
        }

        impl std::ops::Deref for $handle {
            type Target = $part;

            fn deref(&self) -> &$part {
                &self.0
            }
        }

        impl std::ops::DerefMut for $handle {
            fn deref_mut(&mut self) -> &mut $part {
                &mut self.0
            }
        }

        impl From<$part> for $handle {
            fn from(part: $part) -> Self {
                Self(part.into())
            }
        }

        impl std::fmt::Debug for $handle {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(formatter)
            }
        }
    };
}
pub(crate) use points_to_shared;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    #[test]
    fn writing_parts_the_copies_and_reading_does_not() {
        let one: Shared<Vec<u32>> = vec![1, 2].into();
        let mut two = one.clone();
        assert!(one.is_same(&two) && two.len() == 2);
        two.push(3);
        assert_eq!(
            (one.as_slice(), two.as_slice()),
            (&[1, 2][..], &[1, 2, 3][..])
        );
        assert!(!one.is_same(&two) && one != two);
    }

    #[test]
    fn a_part_changed_back_joins_again() {
        let one: Shared<Vec<u32>> = vec![1].into();
        let mut two = one.clone();
        two.push(2);
        two.rejoin(&one);
        assert!(!two.is_same(&one), "содержимое другое, а часть стала общей");
        two.pop();
        assert!(two == one && !two.is_same(&one));
        two.rejoin(&one);
        assert!(two.is_same(&one));
    }

    /// Заметка живёт ровно столько, сколько содержимое, по которому её сделали.
    #[test]
    fn notes_die_on_writing_and_stay_with_the_others() {
        let one: Shared<Vec<u32>, OnceLock<usize>> = vec![1].into();
        let count =
            |part: &Shared<Vec<u32>, OnceLock<usize>>| *part.notes().get_or_init(|| part.len());
        assert_eq!(count(&one), 1);
        let mut two = one.clone();
        assert_eq!(two.notes().get(), Some(&1));
        two.push(2);
        assert_eq!((count(&one), count(&two)), (1, 2));
        // Без соседей запись идёт на месте, и заметка всё равно стирается.
        two.push(3);
        assert_eq!(count(&two), 3);
    }
}
