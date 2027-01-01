//! Слова стандартных типов.
use crate::{Essence, Words};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::Arc,
};

macro_rules! numbers {
    ($($number:ty),*) => {
        $(impl Essence for $number {
            fn tell(&self, words: &mut Words<'_>) {
                words.plain(self);
            }
        })*
    };
}
numbers!(i8, i16, i32, i64, u8, u16, u32, u64, usize, f32, f64);

impl Essence for bool {
    fn tell(&self, words: &mut Words<'_>) {
        words.word(if *self { "yes" } else { "no" });
    }
}

impl Essence for str {
    fn tell(&self, words: &mut Words<'_>) {
        words.text(self);
    }
}

impl Essence for String {
    fn tell(&self, words: &mut Words<'_>) {
        words.text(self);
    }
}

/// Указатель говорит за то, на что указывает.
macro_rules! pointers {
    ($($pointer:ty),*) => {
        $(impl<T: Essence + ?Sized> Essence for $pointer {
            fn tell(&self, words: &mut Words<'_>) {
                (**self).tell(words);
            }

            fn is_absent(&self) -> bool {
                (**self).is_absent()
            }
        })*
    };
}
pointers!(&T, Box<T>, Arc<T>);

impl<T: Essence> Essence for Option<T> {
    fn tell(&self, words: &mut Words<'_>) {
        match self {
            Some(value) => value.tell(words),
            None => words.word("-"),
        }
    }

    fn is_absent(&self) -> bool {
        self.is_none()
    }
}

impl<T: Essence> Essence for [T] {
    fn tell(&self, words: &mut Words<'_>) {
        words.list(self);
    }

    fn is_absent(&self) -> bool {
        self.is_empty()
    }
}

impl<T: Essence, const N: usize> Essence for [T; N] {
    fn tell(&self, words: &mut Words<'_>) {
        words.list(self);
    }
}

impl<T: Essence> Essence for Vec<T> {
    fn tell(&self, words: &mut Words<'_>) {
        words.list(self);
    }

    fn is_absent(&self) -> bool {
        self.is_empty()
    }
}

impl<T: Essence> Essence for BTreeSet<T> {
    fn tell(&self, words: &mut Words<'_>) {
        words.list(self);
    }

    fn is_absent(&self) -> bool {
        self.is_empty()
    }
}

impl<K: Essence, V: Essence> Essence for BTreeMap<K, V> {
    fn tell(&self, words: &mut Words<'_>) {
        words.map(self);
    }

    fn is_absent(&self) -> bool {
        self.is_empty()
    }
}

impl<T: Essence> Essence for Range<T> {
    fn tell(&self, words: &mut Words<'_>) {
        self.start.tell(words);
        words.word("..");
        self.end.tell(words);
    }
}

impl<One: Essence, Two: Essence> Essence for (One, Two) {
    fn tell(&self, words: &mut Words<'_>) {
        words.start_parts();
        words.part(&self.0);
        words.part(&self.1);
        words.end_parts();
    }
}

#[cfg(test)]
mod tests {
    use crate::text_of;
    use std::collections::BTreeMap;

    struct Box3 {
        size: [f32; 3],
        label: Option<String>,
        inside: Vec<Self>,
        weight: f64,
    }
    crate::essence! { struct Box3 { size, label, inside, weight } }

    fn plain(weight: f64) -> Box3 {
        Box3 {
            size: [1.0, 0.5, -0.0],
            label: None,
            inside: Vec::new(),
            weight,
        }
    }

    /// Чего нет, о том молчат: новое пустое поле прежнего отпечатка не меняет.
    #[test]
    fn what_is_absent_is_not_told() {
        assert_eq!(text_of(&plain(2.0)), "{size:[1,0.5,-0],weight:2}");
        let full = Box3 {
            label: Some("a".to_owned()),
            inside: vec![plain(0.1), plain(3.0)],
            ..plain(1.0)
        };
        let words = "{size:[1,0.5,-0],label:\"a\",inside:[{size:[1,0.5,-0],weight:0.1},{size:[1,0.5,-0],weight:3}],weight:1}";
        assert_eq!(text_of(&full), words);
    }

    /// В списке место значит само по себе, и пустое там тоже названо.
    #[test]
    fn an_empty_place_in_a_list_is_told() {
        let list: [Option<u32>; 3] = [None, Some(4), None];
        assert_eq!(text_of(&list), "[-,4,-]");
        let map = BTreeMap::from([(1_u32, None), (2, Some(vec![5_u8]))]);
        assert_eq!(text_of(&map), "[1=-,2=[5]]");
        assert_eq!(text_of(&(3_u8..7, true)), "(3..7,yes)");
    }

    /// Человек может назвать титр как угодно, и за слова отпечатка это не сойдёт.
    #[test]
    fn a_text_never_passes_for_words() {
        let sly = ["a\",b:\"c".to_owned()];
        let plain = ["a".to_owned(), "b:c".to_owned()];
        assert_eq!(text_of(&sly), r#"["a\",b:\"c"]"#);
        assert_ne!(text_of(&sly), text_of(&plain));
        assert_eq!(text_of(r#"\\"#), r#""\\\\""#);
        assert_eq!(text_of(""), r#""""#);
    }

    /// Число читается обратно до последнего знака.
    #[test]
    fn a_number_is_told_to_its_last_digit() {
        for number in [0.1_f32, 1.0 / 3.0, 1e-7, 16_777_216.0, -2.5e10] {
            let told: f32 = text_of(&number).parse().unwrap();
            assert_eq!(told.to_bits(), number.to_bits());
        }
    }
}
