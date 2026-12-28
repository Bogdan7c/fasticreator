//! Сколько памяти занимает часть документа: по этому числу история решает, сколько состояний держать.
//!
//! Считается то, что часть держит сама: её размер и всё, что она положила в кучу. Таблицы цвета, клетки поправленных
//! масок, найденные ведущие и контуры рисунков лежат под собственным указателем: копия правки держит ту же таблицу, а не
//! вторую такую же. Поэтому их называют отдельно ([`SharedPart`]), и каждую история считает один раз.
//!
//! Не посчитан только код эффектов: он один на всю программу. Разобранная формула не больше своего текста.
use crate::model::ids::ClipId;
use property::{Form, KnobValue};
use sheets::NumberFormat;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::Arc,
};

/// Байты в куче сверх собственного размера значения.
pub(crate) trait Weight {
    fn heap(&self) -> usize;

    /// Называет то, что лежит под общими указателями: в [`Self::heap`] оно не входит.
    fn note_shared(&self, _found: &mut Vec<SharedPart>) {}
}

/// Часть, которую держат вместе и соседние снимки, и клипы одного документа. Узнают её по адресу: пока её держит хоть одно
/// состояние истории, другой с таким адресом не появится.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SharedPart {
    pub(crate) address: usize,
    pub(crate) bytes: usize,
}

impl SharedPart {
    pub(crate) fn new<T: ?Sized>(part: &T, bytes: usize) -> Self {
        Self {
            address: std::ptr::from_ref(part).addr(),
            bytes,
        }
    }
}

/// Что снимок держит сам, не деля с соседним.
#[derive(Debug, Clone, Default)]
pub(crate) struct Own {
    pub(crate) bytes: usize,
    /// Каждая названа один раз.
    pub(crate) parts: Vec<SharedPart>,
}

impl Own {
    /// Сколько это весит вместе с тем, что лежит под общими указателями.
    pub(crate) fn whole(&self) -> usize {
        let parts = self.parts.iter().map(|part| part.bytes);
        self.bytes + parts.sum::<usize>()
    }
}

/// Общие части разных клипов двух снимков. Клип отделился от соседа, а таблица цвета у них чаще всего одна.
#[derive(Default)]
pub(crate) struct PartsApart {
    own: Vec<SharedPart>,
    known: Vec<SharedPart>,
}

impl PartsApart {
    pub(crate) fn compare<T: Weight>(&mut self, own: &T, known: Option<&T>) {
        own.note_shared(&mut self.own);
        if let Some(known) = known {
            known.note_shared(&mut self.known);
        }
    }

    /// Части, которых у соседа нет. Скопировать таблицу могли и с другого его клипа, поэтому последнее слово за
    /// `everywhere` — всеми частями соседа. Спрашивают их, только когда есть о чём.
    pub(crate) fn finish(
        mut self,
        everywhere: impl FnOnce() -> Vec<SharedPart>,
    ) -> Vec<SharedPart> {
        self.own.sort_unstable();
        self.own.dedup();
        let without = |own: &mut Vec<SharedPart>, known: Vec<SharedPart>| {
            let known: HashSet<usize> = known.into_iter().map(|part| part.address).collect();
            own.retain(|part| !known.contains(&part.address));
        };
        without(&mut self.own, self.known);
        if !self.own.is_empty() {
            without(&mut self.own, everywhere());
        }
        self.own
    }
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

    fn note_shared(&self, found: &mut Vec<SharedPart>) {
        self.iter().for_each(|one| one.note_shared(found));
    }
}

impl<T: Weight, const COUNT: usize> Weight for [T; COUNT] {
    fn heap(&self) -> usize {
        self.iter().map(Weight::heap).sum()
    }

    fn note_shared(&self, found: &mut Vec<SharedPart>) {
        self.iter().for_each(|one| one.note_shared(found));
    }
}

/// Сам указатель в куче ничего не держит: всё, что под ним, — общая часть.
impl<T: Weight> Weight for Arc<T> {
    fn heap(&self) -> usize {
        0
    }

    fn note_shared(&self, found: &mut Vec<SharedPart>) {
        found.push(SharedPart::new(&**self, whole(&**self)));
        (**self).note_shared(found);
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

    fn note_shared(&self, found: &mut Vec<SharedPart>) {
        (**self).note_shared(found);
    }
}

impl<T: Weight> Weight for Vec<T> {
    fn heap(&self) -> usize {
        self.capacity() * size_of::<T>() + self.iter().map(Weight::heap).sum::<usize>()
    }

    fn note_shared(&self, found: &mut Vec<SharedPart>) {
        self.iter().for_each(|one| one.note_shared(found));
    }
}

/// Дерево держит пары в узлах: считается место самих пар.
impl<K, V: Weight> Weight for BTreeMap<K, V> {
    fn heap(&self) -> usize {
        self.len() * size_of::<(K, V)>() + self.values().map(Weight::heap).sum::<usize>()
    }

    fn note_shared(&self, found: &mut Vec<SharedPart>) {
        self.values().for_each(|one| one.note_shared(found));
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
/// числа, `shared` — то, что считают в другом месте или не считают вовсе. Забытое поле не соберётся.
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

            fn note_shared(&self, _found: &mut Vec<crate::model::weight::SharedPart>) {
                $(crate::model::weight::Weight::note_shared(&self.$heavy, _found);)*
            }
        }
    };
}
pub(crate) use weighs;
