//! Сколько памяти занимает часть документа: по этому числу история решает, сколько состояний держать.
//!
//! Считается то, что часть держит сама: её размер и всё, что она положила в кучу. Код эффектов, таблицы цвета,
//! разобранные формулы и ответы о звуке лежат под собственным общим указателем и копиями правок не множатся,
//! поэтому в вес не входят.
use crate::model::ids::ClipId;
use property::{Form, KnobValue};
use sheets::NumberFormat;
use std::collections::{BTreeMap, BTreeSet};

/// Байты в куче сверх собственного размера значения.
pub(crate) trait Weight {
    fn heap(&self) -> usize;
}

/// Вес значения целиком.
pub(crate) fn whole<T: Weight>(value: &T) -> usize {
    size_of::<T>() + value.heap()
}

impl Weight for String {
    fn heap(&self) -> usize {
        self.capacity()
    }
}

impl<T: Weight> Weight for Option<T> {
    fn heap(&self) -> usize {
        self.as_ref().map_or(0, Weight::heap)
    }
}

impl<T: Weight, const COUNT: usize> Weight for [T; COUNT] {
    fn heap(&self) -> usize {
        self.iter().map(Weight::heap).sum()
    }
}

/// Значение ключа и номер клипа — просто числа.
impl Weight for f32 {
    fn heap(&self) -> usize {
        0
    }
}

/// Как писать числа на диаграмме: знаки и две короткие надписи.
impl Weight for NumberFormat {
    fn heap(&self) -> usize {
        let short = self.short.iter().flat_map(|names| names.0.iter());
        self.before.heap() + self.after.heap() + short.map(String::heap).sum::<usize>()
    }
}

impl Weight for ClipId {
    fn heap(&self) -> usize {
        0
    }
}

impl<T: Weight> Weight for Box<T> {
    fn heap(&self) -> usize {
        whole(&**self)
    }
}

impl<T: Weight> Weight for Vec<T> {
    fn heap(&self) -> usize {
        self.capacity() * size_of::<T>() + self.iter().map(Weight::heap).sum::<usize>()
    }
}

/// Дерево держит пары в узлах: считается место самих пар.
impl<K, V: Weight> Weight for BTreeMap<K, V> {
    fn heap(&self) -> usize {
        self.len() * size_of::<(K, V)>() + self.values().map(Weight::heap).sum::<usize>()
    }
}

/// Имена ручек живут до конца программы и общие у всех.
impl Weight for KnobValue {
    fn heap(&self) -> usize {
        match self {
            Self::Curve(curve) => size_of_val(curve.points()),
            Self::Gradient(gradient) => size_of_val(gradient.stops()),
            Self::Grid(grid) => size_of_val(grid.shifts()),
            Self::Form(Form::Drawn(points)) => size_of_val(&**points),
            Self::Form(Form::Between(passage)) => size_of_val(&**passage),
            Self::Form(Form::Named(_))
            | Self::Number(_)
            | Self::Flag(_)
            | Self::Choice(_)
            | Self::Color(_)
            | Self::Vector2(_)
            | Self::Vector3(_)
            | Self::Vector4(_) => 0,
        }
    }
}

/// Список чисел и номеров: у самих записей в куче ничего нет.
pub(crate) trait PlainList {
    fn room(&self) -> usize;
}

impl<T: Copy> PlainList for Vec<T> {
    fn room(&self) -> usize {
        self.capacity() * size_of::<T>()
    }
}

impl<T: Copy> PlainList for BTreeSet<T> {
    fn room(&self) -> usize {
        self.len() * size_of::<T>()
    }
}

impl<K: Copy, V: Copy> PlainList for BTreeMap<K, V> {
    fn room(&self) -> usize {
        self.len() * size_of::<(K, V)>()
    }
}

/// Пропускает только значения, у которых в куче ничего не бывает.
pub(crate) const fn is_plain<T: Copy>(_: &T) {}

/// Описывает вес структуры по полям: `heap` — поля со своим весом, `lists` — списки чисел, `plain` — просто
/// числа, `shared` — то, что держит общий указатель. Забытое поле не соберётся.
macro_rules! weighs {
    ($type:ty {
        heap: [$($heavy:ident),*],
        lists: [$($list:ident),*],
        plain: [$($plain:ident),*],
        shared: [$($shared:ident),*] $(,)?
    }) => {
        impl crate::model::weight::Weight for $type {
            fn heap(&self) -> usize {
                #[allow(unused_imports)]
                use crate::model::weight::{PlainList, Weight, is_plain};
                let Self { $($heavy,)* $($list,)* $($plain,)* $($shared: _,)* } = self;
                $(is_plain($plain);)*
                0 $(+ Weight::heap($heavy))* $(+ PlainList::room($list))*
            }
        }
    };
}
pub(crate) use weighs;
