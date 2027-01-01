//! Слова, из которых складывают отпечаток.
//!
//! По отпечатку узнают посчитанное раньше: он стоит в имени файла, и файл этот живёт у человека годами. Поэтому складывают его не из отладочного вида. Тот меняется от любого нового поля, от
//! переименованного слова и от новой версии компилятора, и тогда у всех людей всё считалось бы заново. Здесь каждый тип называет свои поля сам ([`essence!`]): одни попадают в отпечаток, про
//! остальные сказано, почему они на расчёт не влияют. Новое поле без такого решения не соберётся.
//!
//! Чего у предмета нет, о том молчат: пустой список и `None` слов не дают. Поэтому новая ручка, которая у прежних монтажей не тронута, их отпечатка не меняет, — если в модели она `Option` или
//! список.
mod mark;
mod standard;
mod words;

pub use mark::Mark;
pub use words::Words;

/// Умеет назвать в отпечатке всё, от чего зависит расчёт.
pub trait Essence {
    fn tell(&self, words: &mut Words<'_>);

    /// Сказать нечего: о таком поле молчат.
    fn is_absent(&self) -> bool {
        false
    }
}

/// Слова одной строкой. Для отпечатка их собирать незачем: [`Words`] отдаёт их по мере того, как они появляются.
pub fn text_of(told: &(impl Essence + ?Sized)) -> String {
    let mut text = String::new();
    told.tell(&mut Words::new(&mut |word| text.push_str(word)));
    text
}

/// Называет поля типа. Пишут это рядом с самим типом: там видно всё, что в нём есть.
///
/// ```
/// struct Ball {
///     size: f32,
///     name: String,
/// }
///
/// essence::essence! {
///     struct Ball { size }
///     apart { name: "подпись падения не меняет" }
/// }
///
/// let ball = Ball { size: 2.0, name: "Мяч".into() };
/// assert_eq!(essence::text_of(&ball), "{size:2}");
/// ```
///
/// Забытое поле — ошибка сборки:
///
/// ```compile_fail
/// struct Ball {
///     size: f32,
///     name: String,
/// }
///
/// essence::essence! {
///     struct Ball { size }
/// }
/// ```
///
/// Обёртка вокруг одного значения говорит за него, а у перечисления называют все варианты:
///
/// ```
/// struct Number(u64);
/// essence::essence! { struct Number(number) }
///
/// enum Figure {
///     Circle,
///     Star { points: u32 },
///     Path(Vec<f32>),
/// }
/// essence::essence! { enum Figure { Circle, Star { points }, Path(points) } }
///
/// assert_eq!(essence::text_of(&Number(7)), "7");
/// assert_eq!(essence::text_of(&Figure::Star { points: 5 }), "Star{points:5}");
/// assert_eq!(essence::text_of(&Figure::Path(vec![1.5])), "Path([1.5])");
/// ```
#[macro_export]
macro_rules! essence {
    (
        struct $name:ident $(<$($kind:ident $(: $bound:ident)?),+>)? { $($field:ident),* $(,)? }
        $(apart { $($left:ident: $why:literal),* $(,)? })?
    ) => {
        impl $(<$($kind: $crate::Essence $(+ $bound)?),+>)? $crate::Essence for $name $(<$($kind),+>)? {
            fn tell(&self, words: &mut $crate::Words<'_>) {
                // Без `..`: о новом поле надо решить, влияет ли оно.
                let Self { $($field,)* $($($left: _,)*)? } = self;
                words.open();
                $(words.field(stringify!($field), $field);)*
                words.close();
            }
        }
    };
    (struct $name:ident($value:ident)) => {
        impl $crate::Essence for $name {
            fn tell(&self, words: &mut $crate::Words<'_>) {
                let Self($value) = self;
                $crate::Essence::tell($value, words);
            }

            fn is_absent(&self) -> bool {
                let Self($value) = self;
                $crate::Essence::is_absent($value)
            }
        }
    };
    (enum $name:ident { $($variant:ident $(($($part:ident),* $(,)?))? $({ $($field:ident),* $(,)? })?),* $(,)? }) => {
        impl $crate::Essence for $name {
            fn tell(&self, words: &mut $crate::Words<'_>) {
                match self {
                    $(Self::$variant $(($($part),*))? $({ $($field),* })? => {
                        words.word(stringify!($variant));
                        $(
                            words.start_parts();
                            $(words.part($part);)*
                            words.end_parts();
                        )?
                        $(
                            words.open();
                            $(words.field(stringify!($field), $field);)*
                            words.close();
                        )?
                    })*
                }
            }
        }
    };
}
