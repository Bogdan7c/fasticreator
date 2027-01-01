//! Взгляд словами: для отпечатка закреплённой физики ([`Essence`]) и для отладочного вида, по которому замечают, что монтаж стал другим.
//!
//! Ветки взгляда сходятся, и длинная цепочка, описанная по каждой дороге, росла бы лавиной, а вызовом в вызове кончила бы стек. Поэтому вместо клипа, который
//! уже описан, стоит его номер, а слишком глубокие описывают отдельно, после остальных.
use super::{ClipSights, Stage};
use essence::{Essence, Words};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    fmt,
    sync::Arc,
};

/// Что делать с клипом, за который держатся многие.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Repeats {
    /// Дальше вместо него стоит номер.
    Numbered,
    /// Описывать заново всюду, где он встретился, пока их немного. Так складывают отпечаток физики, лежащей рядом с проектами: у обычного монтажа слова
    /// обязаны остаться прежними, и номера появляются только в очень длинной цепочке.
    Whole,
}

/// Столько клипов [`Repeats::Whole`] описывает в одном взгляде: у обычного клипа их единицы. Другое число — другой отпечаток, поэтому не настройка.
const WHOLE_IN_A_LOOK: usize = 1_000;
/// И столько во всём, что описывают вместе.
const WHOLE_TOGETHER: usize = 20_000;
/// На какой глубине описание останавливают: дальше оно кончило бы стек.
const DEEPEST: usize = 64;

#[derive(Default)]
struct Told {
    /// Клипы, которые уже описаны или отложены, по номерам.
    numbers: HashMap<*const Stage, usize>,
    /// Отложенные: вместо них стоит номер, а сами они описаны после остальных.
    put_off: VecDeque<*const Stage>,
    in_the_look: usize,
    in_all: usize,
    depth: usize,
    /// Описывают ли сейчас много взглядов вместе: номера у них тогда общие.
    is_together: bool,
}

thread_local! {
    static TOLD: RefCell<Told> = RefCell::new(Told::default());
}

/// Описывает много взглядов вместе: клип, который встретился в одном, в другом уже знаком.
pub fn describe_together<T>(describe: impl FnOnce() -> T) -> T {
    /// Забывает номера, даже если описание сорвалось.
    struct Forgetting(Told);
    impl Drop for Forgetting {
        fn drop(&mut self) {
            TOLD.set(std::mem::take(&mut self.0));
        }
    }
    let scope = Told {
        is_together: true,
        ..Told::default()
    };
    let _forgetting = Forgetting(TOLD.replace(scope));
    describe()
}

/// Спускается на шаг и возвращается назад, даже если описание сорвалось.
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
                told.in_the_look = 0;
                if !told.is_together {
                    *told = Told::default();
                }
            }
        });
    }
}

impl Told {
    /// Номер, который поставить вместо клипа. `None` — его описывают целиком.
    fn instead_of(&mut self, stage: &Stage, repeats: Repeats) -> Option<usize> {
        let own = std::ptr::from_ref(stage);
        let next = self.numbers.len();
        let is_new = !self.numbers.contains_key(&own);
        let number = *self.numbers.entry(own).or_insert(next);
        let may_repeat = repeats == Repeats::Whole
            && self.in_the_look < WHOLE_IN_A_LOOK
            && self.in_all < WHOLE_TOGETHER;
        let is_whole = self.depth < DEEPEST && (is_new || may_repeat);
        self.in_the_look += 1;
        self.in_all += 1;
        if !is_whole && is_new {
            self.put_off.push_back(own);
        }
        (!is_whole).then_some(number)
    }
}

impl ClipSights {
    /// Описывает взгляд, а за ним — клипы, до которых вглубь не дошли: они есть только в очень длинной цепочке.
    fn describe<Out, Failed>(
        &self,
        out: &mut Out,
        own: impl FnOnce(&Self, &mut Out) -> Result<(), Failed>,
        put_off: impl Fn(usize, &Stage, &mut Out) -> Result<(), Failed>,
    ) -> Result<(), Failed> {
        let is_first = Deeper::is_first();
        let _deeper = Deeper::step();
        own(self, out)?;
        if !is_first {
            return Ok(());
        }
        let next_put_off = || TOLD.with_borrow_mut(|told| told.put_off.pop_front());
        let mut stages: HashMap<*const Stage, &Arc<Stage>> = HashMap::new();
        while let Some(own) = next_put_off() {
            if stages.is_empty() {
                let deep = self.stages_deep().into_iter();
                stages.extend(deep.map(|stage| (Arc::as_ptr(stage), stage)));
            }
            let number = TOLD.with_borrow(|told| told.numbers.get(&own).copied());
            if let Some((stage, number)) = stages.get(&own).zip(number) {
                put_off(number, stage, out)?;
            }
        }
        Ok(())
    }
}

/// Слова взгляда. Перемена в них меняет имена файлов физики у всех людей: что тогда делать, сказано в проверке
/// `a_kept_fall_keeps_its_name_in_a_new_version`.
impl Essence for ClipSights {
    fn tell(&self, words: &mut Words<'_>) {
        let own = |own: &Self, words: &mut Words<'_>| -> Result<(), std::convert::Infallible> {
            own.name(words);
            Ok(())
        };
        let put_off = |number, stage: &Stage, words: &mut Words<'_>| {
            words.plain(number);
            words.word("=");
            stage.name(words);
            Ok(())
        };
        let Ok(()) = self.describe(words, own, put_off);
    }
}

impl ClipSights {
    fn name(&self, words: &mut Words<'_>) {
        // Без `..`: о новом поле надо решить, влияет ли оно на расчёт.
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
            // Это уже ответ расчёта.
            bodies: _,
            // Следует из связей самих клипов, а они уже названы.
            carried_up_to: _,
            leaning: _,
        } = self;
        words.open();
        words.field("carrier", carrier);
        words.field("masks", masks);
        words.field("parent", parent);
        words.field("neighbour", neighbour);
        words.field("wrapped", wrapped);
        words.field("guide", guide);
        words.field("source", source);
        words.field("ends", ends);
        words.field("grips", grips);
        words.field("steady", steady);
        words.field("frame", frame);
        words.close();
    }
}

impl Essence for Stage {
    fn tell(&self, words: &mut Words<'_>) {
        let number = TOLD.with_borrow_mut(|told| told.instead_of(self, Repeats::Whole));
        match number {
            Some(number) => {
                words.word("Stage");
                words.start_parts();
                words.part(&number);
                words.end_parts();
            }
            None => self.name(words),
        }
    }
}

impl Stage {
    fn name(&self, words: &mut Words<'_>) {
        let _deeper = Deeper::step();
        let Self {
            clip,
            sights,
            // Это посчитано по ним же.
            recent: _,
            twin: _,
        } = self;
        words.open();
        words.field("clip", clip);
        words.field("sights", sights);
        words.close();
    }

    fn debug(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let _deeper = Deeper::step();
        let Self {
            clip,
            sights,
            recent: _,
            twin: _,
        } = self;
        let mut told = formatter.debug_struct("Stage");
        told.field("clip", clip).field("sights", sights).finish()
    }
}

impl fmt::Debug for Stage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let number = TOLD.with_borrow_mut(|told| told.instead_of(self, Repeats::Numbered));
        match number {
            Some(number) => write!(formatter, "Stage({number})"),
            None => self.debug(formatter),
        }
    }
}

impl fmt::Debug for ClipSights {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.describe(
            formatter,
            |own, formatter| own.debug(formatter),
            |number, stage, formatter| {
                write!(formatter, " {number}: ")?;
                stage.debug(formatter)
            },
        )
    }
}

impl ClipSights {
    fn debug(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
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
            // Следует из тех, кто уже описан.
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
