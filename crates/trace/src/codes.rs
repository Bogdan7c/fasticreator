//! Перечисления, которые едут в записи одним байтом, а наружу выходят именем.

/// Перечисление с постоянными именами: порядок строк задаёт байт, имя годится для настроек и выгрузки.
macro_rules! named_codes {
    (
        $(#[$about:meta])*
        pub enum $Kind:ident { $($(#[$note:meta])* $Variant:ident = $name:literal,)+ }
    ) => {
        $(#[$about])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(u8)]
        pub enum $Kind { $($(#[$note])* $Variant,)+ }

        impl $Kind {
            pub const ALL: &'static [Self] = &[$(Self::$Variant,)+];

            /// Постоянное имя для файла настроек и выгрузки. Подпись для человека придумывает окно.
            pub const fn name(self) -> &'static str {
                match self { $(Self::$Variant => $name,)+ }
            }

            pub fn named(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|variant| variant.name() == name)
            }
        }
    };
}
pub(crate) use named_codes;

/// Обратный ход: вариант по его байту. `all` — список вариантов в порядке байтов.
pub(crate) fn by_code<Kind: Copy>(all: &[Kind], code: u8) -> Option<Kind> {
    all.get(usize::from(code)).copied()
}
