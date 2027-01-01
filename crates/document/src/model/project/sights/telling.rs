//! Отладочный вид взгляда.
//!
//! По нему узнают, что монтаж стал другим: зовут файлы посчитанной физики и сверяют картинку со звуком. Ветки взгляда сходятся, и длинная цепочка,
//! напечатанная по каждой дороге, росла бы лавиной, а вызовом в вызове кончила бы стек.
use super::{ClipSights, Stage};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    fmt,
    sync::Arc,
};

/// Сколько раз печатать клип, за который держатся многие.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeats {
    /// Один: дальше вместо него стоит номер. Для отпечатков, которые живут, пока работает программа.
    Numbered,
    /// Целиком всюду, где он встретился. Этими словами зовут файлы посчитанной физики, лежащие рядом с проектами, и у обычного проекта они обязаны
    /// оставаться прежними. Номера появляются только в очень длинной цепочке.
    Whole,
}

/// Столько клипов [`Repeats::Whole`] печатает целиком в одном взгляде: у обычного клипа их единицы. Менять нельзя, как и сами слова.
const WHOLE_IN_A_LOOK: usize = 1_000;
/// И столько во всём, что описывают вместе.
const WHOLE_TOGETHER: usize = 20_000;
/// На какой глубине печать останавливают: дальше она кончила бы стек.
const DEEPEST: usize = 64;

/// Описывает вместе многих: клип, который встретился в одном взгляде, в другом уже знаком.
pub fn describe_together<T>(repeats: Repeats, describe: impl FnOnce() -> T) -> T {
    /// Забывает номера, даже если описание сорвалось.
    struct Forgetting(Told);
    impl Drop for Forgetting {
        fn drop(&mut self) {
            TOLD.set(std::mem::take(&mut self.0));
        }
    }
    let scope = Told {
        together: Some(repeats),
        ..Told::default()
    };
    let _forgetting = Forgetting(TOLD.replace(scope));
    describe()
}

#[derive(Default)]
struct Told {
    /// Клипы, которые уже напечатаны или отложены, по номерам.
    numbers: HashMap<*const Stage, usize>,
    /// Отложенные: вместо них стоит номер, а сами они напечатаны после остальных.
    put_off: VecDeque<*const Stage>,
    in_the_look: usize,
    in_all: usize,
    depth: usize,
    /// Описывают ли сейчас многих вместе. `None` — один взгляд сам по себе.
    together: Option<Repeats>,
}

impl Told {
    fn is_whole(&self, is_new: bool) -> bool {
        let may_repeat = self.together != Some(Repeats::Numbered)
            && self.in_the_look < WHOLE_IN_A_LOOK
            && self.in_all < WHOLE_TOGETHER;
        self.depth < DEEPEST && (is_new || may_repeat)
    }

    /// Взгляд напечатан до конца.
    fn end_look(&mut self) {
        self.in_the_look = 0;
        if self.together.is_none() {
            *self = Self::default();
        }
    }
}

thread_local! {
    static TOLD: RefCell<Told> = RefCell::new(Told::default());
}

/// Спускается на шаг и возвращается назад, даже если печать сорвалась.
struct Deeper;

impl Deeper {
    fn step() -> Self {
        TOLD.with_borrow_mut(|told| told.depth += 1);
        Self
    }

    fn is_first() -> bool {
        TOLD.with_borrow(|told| told.depth == 0)
    }
}

impl Drop for Deeper {
    fn drop(&mut self) {
        TOLD.with_borrow_mut(|told| {
            told.depth -= 1;
            if told.depth == 0 {
                told.end_look();
            }
        });
    }
}

impl fmt::Debug for Stage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let number = TOLD.with_borrow_mut(|told| {
            let own = std::ptr::from_ref(self);
            let next = told.numbers.len();
            let is_new = !told.numbers.contains_key(&own);
            let number = *told.numbers.entry(own).or_insert(next);
            let is_whole = told.is_whole(is_new);
            told.in_the_look += 1;
            told.in_all += 1;
            if !is_whole && is_new {
                told.put_off.push_back(own);
            }
            (!is_whole).then_some(number)
        });
        match number {
            Some(number) => write!(formatter, "Stage({number})"),
            None => self.tell(formatter),
        }
    }
}

impl Stage {
    fn tell(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let _deeper = Deeper::step();
        let Self {
            clip,
            sights,
            // Это посчитано по ним же.
            recent: _,
            twin: _,
        } = self;
        formatter
            .debug_struct("Stage")
            .field("clip", clip)
            .field("sights", sights)
            .finish()
    }
}

impl fmt::Debug for ClipSights {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let is_first = Deeper::is_first();
        let _deeper = Deeper::step();
        self.tell(formatter)?;
        if !is_first {
            return Ok(());
        }
        // Дальше идут только те, у кого во взгляде очень длинная цепочка.
        let next_put_off = || TOLD.with_borrow_mut(|told| told.put_off.pop_front());
        let mut stages: HashMap<*const Stage, &Arc<Stage>> = HashMap::new();
        while let Some(own) = next_put_off() {
            if stages.is_empty() {
                let deep = self.stages_deep().into_iter();
                stages.extend(deep.map(|stage| (Arc::as_ptr(stage), stage)));
            }
            let number = TOLD.with_borrow(|told| told.numbers.get(&own).copied());
            if let Some((stage, number)) = stages.get(&own).zip(number) {
                write!(formatter, " {number}: ")?;
                stage.tell(formatter)?;
            }
        }
        Ok(())
    }
}

impl ClipSights {
    /// По этому виду зовут файлы посчитанной физики, которые лежат рядом с проектами: лишнее слово здесь — и у всех людей она посчитается заново.
    fn tell(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            carrier,
            masks,
            parent,
            neighbour,
            wrapped,
            guide,
            source,
            ends,
            grips,
            steady,
            frame,
            bodies,
            // Следует из связей самих клипов, а они в виде уже есть.
            carried_up_to: _,
            leaning: _,
        } = self;
        formatter
            .debug_struct("ClipSights")
            .field("carrier", carrier)
            .field("masks", masks)
            .field("parent", parent)
            .field("neighbour", neighbour)
            .field("wrapped", wrapped)
            .field("guide", guide)
            .field("source", source)
            .field("ends", ends)
            .field("grips", grips)
            .field("steady", steady)
            .field("frame", frame)
            .field("bodies", bodies)
            .finish()
    }
}
