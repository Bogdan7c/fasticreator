//! Ветки проекта глазами окна: сколько в каждой нового, что открыто в меню и что выбрано в панели «Take changes».
//!
//! Ни документа, ни ядра здесь нет. Сравнение приходит готовыми строками от [`crate::app`], а отсюда уходит выбор человека:
//! какие части взять и чья сторона права в споре.
mod plan;

pub use plan::Plan;

use crate::model::{
    ids::{ClipId, MarkerId},
    project::SequenceId,
    time::Time,
};
use plan::Stand;
use protocol::{AcceptWork, Revision, Unit, Value, VariantId};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

/// Место, куда ведёт щелчок по перемене.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    pub sequence: SequenceId,
    /// `None` — выделять нечего: клипа здесь нет или перемена не о клипе.
    pub clip: Option<ClipId>,
    pub marker: Option<MarkerId>,
    pub at: Time,
}

/// Одна перемена под одной галочкой. Частей документа в ней бывает несколько: обрезка начала меняет и место клипа, и то, от
/// чего отсчитаны его ключи.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangeRow {
    /// Имя вещи, если в группе их много: строка субтитра.
    pub title: Option<String>,
    pub words: String,
    pub units: Vec<Unit>,
    /// Новое, что появилось ради этой перемены: дорожка, файл, внутренность графики. Едет вместе с ней, а галочку не решает:
    /// одну новую дорожку делят все клипы, которые на неё легли.
    pub brings: Vec<Unit>,
    /// Убранные дорожки, с которых эта перемена уносит клип: с последним уходит и сама дорожка.
    pub empties: Vec<Unit>,
    pub spot: Option<Spot>,
}

impl ChangeRow {
    fn whole(&self) -> impl Iterator<Item = &Unit> {
        self.units.iter().chain(&self.brings)
    }
}

/// Объект со всем, что в нём поменяли.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangedObject {
    /// Постоянное имя группы: по нему помнят, раскрыта ли она, когда сравнение пересчитали.
    pub key: String,
    pub title: String,
    /// Одной строкой о группе, в которой вещей много: «14 moved, 1 removed».
    pub summary: Option<String>,
    pub rows: Vec<ChangeRow>,
    pub spot: Option<Spot>,
}

/// То, что поменяли обе ветки.
#[derive(Debug, Clone, PartialEq)]
pub struct DisputedChange {
    pub title: String,
    /// Как было, пока ветки не разошлись.
    pub was: String,
    /// Что стоит у каждой стороны.
    pub mine: String,
    pub theirs: String,
    pub units: Vec<Unit>,
    /// Что в этих частях стоит у каждой стороны на самом деле: слова для человека бывают одинаковыми и у разного.
    pub sides: Vec<Sides>,
    pub spot: Option<Spot>,
}

/// Одна часть глазами обеих веток. `None` — её там нет.
#[derive(Debug, Clone, PartialEq)]
pub struct Sides {
    pub mine: Option<Value>,
    pub theirs: Option<Value>,
}

/// Чем клип отмечен на таймлайне, пока открыта панель. Спор важнее остального.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ClipMark {
    Changed,
    Removed,
    Disputed,
}

/// Чем ветка `from` отличается от `into`, готовыми для показа строками.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    pub from: VariantId,
    pub into: VariantId,
    /// Версии обеих, которые сравнивали.
    pub at: Revision,
    pub since: Revision,
    pub objects: Vec<ChangedObject>,
    pub disputes: Vec<DisputedChange>,
    pub marks: HashMap<ClipId, ClipMark>,
}

impl Comparison {
    /// Сколько в ветке перемен: столько же строк увидит человек в панели.
    pub fn count(&self) -> usize {
        let rows = self.objects.iter().map(|object| object.rows.len());
        rows.sum::<usize>() + self.disputes.len()
    }
}

/// Как решили спор и о чём он тогда был.
#[derive(Debug, Clone, PartialEq)]
struct Decision {
    verdict: Verdict,
    about: Vec<Sides>,
}

/// Чья сторона права.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Mine,
    Theirs,
}

/// Отмечена ли группа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tick {
    On,
    Off,
    /// Из группы берут не всё.
    Partly,
}

impl Tick {
    const fn of(is_on: bool) -> Self {
        if is_on { Self::On } else { Self::Off }
    }
}

/// Что панель показывает вместо строк, пока их нет.
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    Counting,
    Ready(Arc<Comparison>),
    Failed(String),
}

/// Что вышло бы, если нажать сейчас. Посчитано заранее: о неожиданном человек узнаёт до нажатия.
#[derive(Debug, Clone, PartialEq)]
pub struct Rehearsed {
    /// Для какого выбора: [`Taking::turn`].
    pub turn: u64,
    pub outcome: Result<Company, String>,
}

/// Чем кончилась примерка.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Company {
    /// Просьба, которую примерили: её и исполнят. `None` — без снятого не живёт ничего из отмеченного.
    pub work: Option<AcceptWork>,
    /// Снято, но едет следом: без этого не живёт отмеченное рукой.
    pub comes_along: Vec<String>,
    /// Отмечено, но остаётся: без снятого оно не живёт.
    pub stays: Vec<String>,
    /// Части, чьи галочки поэтому сняты.
    pub staying: Vec<Unit>,
}

/// Кнопка-глаз: плеер показывает ветку, а не то, куда её принимают.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Peek {
    /// Кнопку держат прямо сейчас.
    pub is_held: bool,
    /// Коротким щелчком её оставили включённой.
    pub is_left_on: bool,
}

/// Открытая панель «Take changes».
#[derive(Debug, Clone, PartialEq)]
pub struct Taking {
    pub from: VariantId,
    pub into: VariantId,
    /// Имена веток на миг открытия: панель переживёт и ветку, которую уже убрали.
    pub from_name: String,
    pub reading: Reading,
    rehearsed: Option<Rehearsed>,
    pub peek: Peek,
    /// Почему последнее принятие не прошло.
    pub problem: Option<String>,
    /// Части, с которых галочку сняли. Помнят их, а не строки: сравнение пересчитывают, пока ветку правят.
    unticked: HashSet<Unit>,
    /// Части, у которых галочку поставили рукой: они сильнее снятых раньше.
    insisted: HashSet<Unit>,
    /// Части, которые остались вслед за снятыми: это посчитала последняя примерка.
    staying: HashSet<Unit>,
    decisions: HashMap<Unit, Decision>,
    /// Группы, раскрытые целиком, и раскрыт ли весь список.
    unfolded: HashSet<String>,
    is_list_unfolded: bool,
    /// Растёт с каждой переменой выбора или самого сравнения.
    turn: u64,
    /// Посчитанное по выбору. Строк бывают тысячи, и пересчитывать их каждый кадр незачем.
    settled: Settled,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Settled {
    chosen: usize,
    undecided: usize,
}

impl Taking {
    pub fn of(from: VariantId, into: VariantId, from_name: String) -> Self {
        Self {
            from,
            into,
            from_name,
            reading: Reading::Counting,
            rehearsed: None,
            peek: Peek::default(),
            problem: None,
            unticked: HashSet::new(),
            insisted: HashSet::new(),
            staying: HashSet::new(),
            decisions: HashMap::new(),
            unfolded: HashSet::new(),
            is_list_unfolded: false,
            turn: 0,
            settled: Settled::default(),
        }
    }

    pub const fn is_peeking(&self) -> bool {
        self.peek.is_held || self.peek.is_left_on
    }

    pub const fn comparison(&self) -> Option<&Arc<Comparison>> {
        match &self.reading {
            Reading::Ready(comparison) => Some(comparison),
            Reading::Counting | Reading::Failed(_) => None,
        }
    }

    pub fn is_unfolded(&self, object: &ChangedObject) -> bool {
        self.unfolded.contains(&object.key)
    }

    pub fn unfold(&mut self, object: &ChangedObject) {
        self.unfolded.insert(object.key.clone());
    }

    pub const fn is_list_unfolded(&self) -> bool {
        self.is_list_unfolded
    }

    pub const fn unfold_list(&mut self) {
        self.is_list_unfolded = true;
    }

    /// Берут ли перемену. Сняли галочку хотя бы с одной её части — не берут всю: порознь их не показывают.
    pub fn is_ticked(&self, row: &ChangeRow) -> bool {
        !self.is_refused(row) && !row.units.iter().any(|unit| self.staying.contains(unit))
    }

    /// Сняли ли галочку рукой.
    fn is_refused(&self, row: &ChangeRow) -> bool {
        row.units.iter().any(|unit| self.unticked.contains(unit))
    }

    pub fn tick_of(&self, object: &ChangedObject) -> Tick {
        let ticked = object.rows.iter().filter(|row| self.is_ticked(row)).count();
        if ticked > 0 && ticked < object.rows.len() {
            return Tick::Partly;
        }
        Tick::of(ticked > 0)
    }

    pub fn toggle_row(&mut self, row: &ChangeRow) {
        let tick = Tick::of(!self.is_ticked(row));
        self.tick_row(row, tick);
        self.settle();
    }

    /// Щелчок по наполовину взятой группе берёт её всю.
    pub fn toggle_object(&mut self, object: &ChangedObject) {
        let tick = Tick::of(self.tick_of(object) != Tick::On);
        for row in &object.rows {
            self.tick_row(row, tick);
        }
        self.settle();
    }

    fn tick_row(&mut self, row: &ChangeRow, tick: Tick) {
        for unit in &row.units {
            self.staying.remove(unit);
            if tick == Tick::On {
                self.unticked.remove(unit);
                self.insisted.insert(unit.clone());
            } else {
                self.insisted.remove(unit);
                self.unticked.insert(unit.clone());
            }
        }
    }

    pub fn verdict(&self, dispute: &DisputedChange) -> Option<Verdict> {
        let first = dispute.units.first()?;
        let decision = self.decisions.get(first)?;
        // Стороны с тех пор поменяли спорное: решали не об этом.
        (decision.about == dispute.sides).then_some(decision.verdict)
    }

    pub fn decide(&mut self, dispute: &DisputedChange, verdict: Verdict) {
        let decision = Decision {
            verdict,
            about: dispute.sides.clone(),
        };
        let units = dispute.units.iter().cloned();
        let decided = units.map(|unit| (unit, decision.clone()));
        self.decisions.extend(decided);
        self.settle();
    }

    /// Сколько споров ещё не решено.
    pub const fn undecided(&self) -> usize {
        self.settled.undecided
    }

    /// Сколько перемен войдёт.
    pub const fn chosen(&self) -> usize {
        self.settled.chosen
    }

    /// Осталось ли что-то вслед за снятым.
    pub fn has_staying(&self) -> bool {
        !self.staying.is_empty()
    }

    /// Выбор для примерки. `None` — примерять ещё рано или нечего.
    pub fn plan(&self) -> Option<Plan> {
        let comparison = self.comparison()?;
        let units = |verdict| -> Vec<Unit> {
            let disputes = self.disputes();
            let own = disputes.filter(|dispute| self.verdict(dispute) == Some(verdict));
            own.flat_map(|dispute| dispute.units.clone()).collect()
        };
        let won = units(Verdict::Theirs);
        let has_wanted = !won.is_empty() || self.rows().any(|row| !self.is_refused(row));
        if self.undecided() > 0 || !has_wanted {
            return None;
        }
        let stand_of = |row: &ChangeRow| {
            if self.is_refused(row) {
                Stand::Refused
            } else if row.units.iter().any(|unit| self.insisted.contains(unit)) {
                Stand::Insisted
            } else {
                Stand::Usual
            }
        };
        Some(Plan::new(comparison, stand_of, won, units(Verdict::Mine)))
    }

    /// Который это выбор: по номеру узнают, для него ли посчитана примерка.
    pub const fn turn(&self) -> u64 {
        self.turn
    }

    /// Примерка нынешнего выбора, если она уже посчитана.
    pub fn rehearsed_now(&self) -> Option<&Rehearsed> {
        let known = self.rehearsed.as_ref();
        known.filter(|known| known.turn == self.turn)
    }

    /// Примерка готова: то, что не живёт без снятого, снимается следом.
    pub fn hear(&mut self, rehearsed: Rehearsed) {
        if rehearsed.turn != self.turn {
            // Выбор тем временем поменяли: своя примерка у него ещё впереди.
            return;
        }
        let staying = rehearsed.outcome.as_ref().map(|own| own.staying.clone());
        self.staying = staying.unwrap_or_default().into_iter().collect();
        self.rehearsed = Some(rehearsed);
        self.count();
    }

    /// Выбор или само сравнение поменялись.
    fn settle(&mut self) {
        self.turn += 1;
        self.count();
    }

    fn count(&mut self) {
        let undecided = self.disputes().filter(|own| self.verdict(own).is_none());
        let undecided = undecided.count();
        let ticked = self.rows().filter(|row| self.is_ticked(row)).count();
        let disputes = self.disputes();
        let won = disputes.filter(|own| self.verdict(own) == Some(Verdict::Theirs));
        self.settled = Settled {
            chosen: ticked + won.count(),
            undecided,
        };
    }

    fn disputes(&self) -> impl Iterator<Item = &DisputedChange> {
        let comparison = self.comparison().into_iter();
        comparison.flat_map(|comparison| &comparison.disputes)
    }

    fn rows(&self) -> impl Iterator<Item = &ChangeRow> {
        let comparison = self.comparison().into_iter();
        let objects = comparison.flat_map(|comparison| &comparison.objects);
        objects.flat_map(|object| &object.rows)
    }

    /// Новое сравнение. Снятые галочки и решения остаются: перемены узнают по частям, а не по месту в списке.
    pub fn follow(&mut self, reading: Reading) {
        if let Reading::Ready(comparison) = &reading {
            let disputes = comparison.disputes.iter();
            let known: HashSet<_> = disputes.flat_map(|dispute| &dispute.units).collect();
            // Спор мог уйти и вернуться уже о другом: решение о прежнем к нему не относится.
            self.decisions.retain(|unit, _| known.contains(unit));
        }
        self.reading = reading;
        self.settle();
    }
}

/// Кого называют и как.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamingOf {
    /// Ветку, которой ещё нет: она вырастет из показанной.
    New,
    /// Знакомую ветку, в той версии, какой она была, когда поле открыли: набирают, глядя на неё.
    Known(VariantId, Revision),
}

/// Окно, в котором ветке дают имя.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Naming {
    pub of: NamingOf,
    pub text: String,
    /// Поля ещё не показывали: в первый раз оно берёт ввод на себя.
    pub is_fresh: bool,
}

impl Naming {
    pub const fn new_variant() -> Self {
        Self {
            of: NamingOf::New,
            text: String::new(),
            is_fresh: true,
        }
    }

    pub fn known(variant: VariantId, at: Revision, name: &str) -> Self {
        Self {
            of: NamingOf::Known(variant, at),
            text: name.to_owned(),
            is_fresh: true,
        }
    }
}

/// Сколько в ветке перемен, которых нет в той, откуда она выросла.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ahead {
    pub count: usize,
    /// Посчитано по нынешним версиям обеих веток. Прежнее число годится пометке в списке, но не вопросу о потере.
    pub is_current: bool,
}

/// На чём стоит ответ о ветке.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stood {
    /// Версия самой ветки.
    pub at: Revision,
    /// Версия той, из которой выросла: принятое туда могут отменить. `None` — её не видно.
    pub into_at: Option<Revision>,
}

/// Открытый вопрос «убрать ветку?».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Removing {
    pub variant: VariantId,
    /// Версии и число пропадающих перемен, какими их показали впервые. `None` — вопрос ещё не рисовали.
    asked: Option<(Stood, Option<usize>)>,
}

impl Removing {
    pub const fn of(variant: VariantId) -> Self {
        Self {
            variant,
            asked: None,
        }
    }

    /// Вопрос показывают о версиях `now` и с числом `count` (`None` — ещё не посчитано). Отвечает, разошлось ли это с тем,
    /// что человек читал вначале.
    pub fn has_changed(&mut self, now: Stood, count: Option<usize>) -> bool {
        let (stood, known) = self.asked.get_or_insert((now, count));
        // Число могли не успеть посчитать к первому кадру: пока ветки те же, его просто запоминают.
        if known.is_none() && *stood == now {
            *known = count;
        }
        *stood != now
            || known
                .zip(count)
                .is_some_and(|(known, count)| known != count)
    }
}

/// Всё, что окно помнит о ветках между кадрами.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VariantsView {
    /// Строка меню, под которой раскрыты её дела.
    pub unfolded: Option<VariantId>,
    pub naming: Option<Naming>,
    /// Ветка, о которой спрашивают, точно ли её убрать.
    pub removing: Option<Removing>,
    /// Сколько в каждой ветке того, чего не приняли в ту, из которой она выросла. Нет строки — ещё считают.
    pub ahead: BTreeMap<VariantId, Ahead>,
    pub taking: Option<Taking>,
}

impl VariantsView {
    /// Открыт ли вопрос поверх окна.
    pub const fn is_asking(&self) -> bool {
        self.naming.is_some() || self.removing.is_some()
    }

    /// Рисует ли сейчас плеер другую ветку, а не ту, что на таймлайне.
    pub fn is_peeking(&self) -> bool {
        self.taking.as_ref().is_some_and(Taking::is_peeking)
    }

    /// Как отметить клип на таймлайне.
    pub fn mark_of(&self, clip: ClipId) -> Option<ClipMark> {
        let comparison = self.taking.as_ref()?.comparison()?;
        comparison.marks.get(&clip).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{Choice, EditMode, ObjectId, Pick, Place};
    use serde_json::json;

    const MAIN: VariantId = VariantId::MAIN;
    const HELPER: VariantId = VariantId(2);

    /// Ветку не трогали, а пропадающих перемен стало больше или та, куда принимали, ушла дальше: в главной могли отменить
    /// то, что уже было взято.
    #[test]
    fn a_removal_question_notices_a_new_count_of_the_same_branch() {
        let mut removing = Removing::of(HELPER);
        let stood = |at, into| Stood {
            at: Revision(at),
            into_at: Some(Revision(into)),
        };
        assert!(!removing.has_changed(stood(7, 3), None), "ещё считают");
        assert!(!removing.has_changed(stood(7, 3), Some(0)));
        assert!(!removing.has_changed(stood(7, 3), None), "пересчитывают");
        assert!(removing.has_changed(stood(7, 3), Some(1)));
        assert!(removing.has_changed(stood(8, 3), Some(0)));
        assert!(removing.has_changed(stood(7, 4), Some(0)), "главная ушла");
    }

    fn part(clip: u64, part: &str) -> Unit {
        Unit {
            object: ObjectId::Clip(clip),
            place: Place::root(HELPER),
            part: Some(part.to_owned()),
        }
    }

    fn row(units: Vec<Unit>) -> ChangeRow {
        ChangeRow {
            title: None,
            words: "changed".to_owned(),
            units,
            brings: Vec::new(),
            empties: Vec::new(),
            spot: None,
        }
    }

    fn object(key: &str, rows: Vec<ChangeRow>) -> ChangedObject {
        ChangedObject {
            key: key.to_owned(),
            title: key.to_owned(),
            summary: None,
            rows,
            spot: None,
        }
    }

    fn comparison() -> Comparison {
        let first = object(
            "first",
            vec![
                row(vec![part(1, "clock"), part(1, "place")]),
                row(vec![part(1, "look.opacity")]),
            ],
        );
        Comparison {
            from: HELPER,
            into: MAIN,
            at: Revision(7),
            since: Revision(5),
            objects: vec![first, object("second", vec![row(vec![part(2, "place")])])],
            disputes: vec![DisputedChange {
                title: "Film".to_owned(),
                was: String::new(),
                mine: String::new(),
                theirs: String::new(),
                units: vec![part(3, "look.scale")],
                sides: vec![Sides {
                    mine: Some(json!(60.0)),
                    theirs: Some(json!(40.0)),
                }],
                spot: None,
            }],
            marks: HashMap::new(),
        }
    }

    fn taking() -> (Taking, Arc<Comparison>) {
        let comparison = Arc::new(comparison());
        let mut taking = Taking::of(HELPER, MAIN, "Helper".to_owned());
        taking.follow(Reading::Ready(Arc::clone(&comparison)));
        (taking, comparison)
    }

    #[test]
    fn a_group_taken_in_part_shows_the_third_state() {
        let (mut taking, comparison) = taking();
        let first = &comparison.objects[0];
        assert_eq!(taking.tick_of(first), Tick::On);
        taking.toggle_row(&first.rows[0]);
        assert_eq!(taking.tick_of(first), Tick::Partly);
        assert!(!taking.is_ticked(&first.rows[0]));
        taking.toggle_object(first);
        assert_eq!(taking.tick_of(first), Tick::On, "сперва берут всю");
        taking.toggle_object(first);
        assert_eq!(taking.tick_of(first), Tick::Off);
        assert_eq!(taking.tick_of(&comparison.objects[1]), Tick::On);
    }

    fn choice(taking: &Taking) -> Choice {
        taking.plan().unwrap().work().unwrap().choice
    }

    #[test]
    fn nothing_is_asked_until_every_dispute_is_decided() {
        let (mut taking, comparison) = taking();
        let dispute = &comparison.disputes[0];
        assert_eq!((taking.undecided(), taking.chosen()), (1, 3));
        assert!(taking.plan().is_none());
        taking.decide(dispute, Verdict::Theirs);
        let work = taking.plan().unwrap().work().unwrap();
        assert_eq!(work.choice, Choice::Everything);
        assert_eq!(work.prevails, [Pick::Part(part(3, "look.scale"))]);
        assert_eq!((work.at, work.mode), (Revision(7), EditMode::DryRun));
        assert_eq!(work.into_at, Some(Revision(5)), "решали, глядя на неё");
        taking.decide(dispute, Verdict::Mine);
        let work = taking.plan().unwrap().work().unwrap();
        assert!(work.prevails.is_empty());
        let disputed = Pick::Part(part(3, "look.scale"));
        assert_eq!(work.choice, Choice::Except(vec![disputed]));
        assert_eq!(taking.chosen(), 3);
    }

    /// Сравнение пересчитали. Спорное прежнее — решение стоит, что бы ни поменяли рядом. Одна из сторон поставила другое — решать заново,
    /// даже если словами оба значения называются одинаково.
    #[test]
    fn a_decision_is_about_what_was_shown() {
        let (mut taking, seen) = taking();
        let again = |taking: &mut Taking, change: &dyn Fn(&mut Comparison)| {
            let mut next = comparison();
            next.since = Revision(6);
            change(&mut next);
            // Пока считают, прежних строк нет.
            taking.follow(Reading::Counting);
            taking.follow(Reading::Ready(Arc::new(next)));
        };
        taking.decide(&seen.disputes[0], Verdict::Theirs);
        again(&mut taking, &|next| next.objects.clear());
        assert_eq!(taking.undecided(), 0);
        let work = taking.plan().unwrap().work().unwrap();
        assert_eq!(work.into_at, Some(Revision(6)));
        again(&mut taking, &|next| {
            next.disputes[0].sides[0].mine = Some(json!(80.0));
        });
        assert_eq!(taking.undecided(), 1);
        assert!(taking.plan().is_none());
    }

    /// Два клипа легли на одну новую дорожку: снять один — не значит снять оба, и дорожку всё равно везёт второй.
    #[test]
    fn a_shared_new_track_belongs_to_every_row_that_brings_it() {
        let track = Unit {
            object: ObjectId::Track(9),
            ..part(0, "")
        };
        let bringing = |clip| ChangeRow {
            brings: vec![track.clone()],
            ..row(vec![part(clip, "place")])
        };
        let mut comparison = comparison();
        comparison.disputes.clear();
        comparison.objects = vec![object("both", vec![bringing(1), bringing(2), bringing(3)])];
        let mut taking = Taking::of(HELPER, MAIN, "Helper".to_owned());
        taking.follow(Reading::Ready(Arc::new(comparison.clone())));
        let rows = &comparison.objects[0].rows;
        taking.toggle_row(&rows[0]);
        assert!(taking.is_ticked(&rows[1]));
        let left = Pick::Part(part(1, "place"));
        assert_eq!(choice(&taking), Choice::Except(vec![left]));
        taking.toggle_row(&rows[1]);
        taking.toggle_row(&rows[2]);
        assert!(taking.plan().is_none(), "везти её больше некому");
    }

    #[test]
    fn an_empty_choice_asks_for_nothing() {
        let (mut taking, comparison) = taking();
        taking.decide(&comparison.disputes[0], Verdict::Mine);
        for object in &comparison.objects {
            taking.toggle_object(object);
        }
        assert_eq!(taking.chosen(), 0);
        assert!(taking.plan().is_none());
    }

    /// Ветку правят, пока на неё смотрят: выбор остаётся при тех же переменах, а решение — при том же споре.
    #[test]
    fn a_choice_survives_a_new_comparison() {
        let (mut taking, comparison) = taking();
        taking.toggle_object(&comparison.objects[1]);
        taking.decide(&comparison.disputes[0], Verdict::Mine);
        let mut next = (*comparison).clone();
        next.at = Revision(9);
        next.objects.reverse();
        taking.follow(Reading::Ready(Arc::new(next.clone())));
        assert_eq!(taking.tick_of(&next.objects[0]), Tick::Off);
        assert_eq!(taking.undecided(), 0);
        let disputes = std::mem::take(&mut next.disputes);
        taking.follow(Reading::Ready(Arc::new(next.clone())));
        next.disputes = disputes;
        taking.follow(Reading::Ready(Arc::new(next)));
        assert_eq!(taking.undecided(), 1, "спор вернулся — решают заново");
    }

    fn heard(taking: &Taking, staying: Vec<Unit>) -> Rehearsed {
        Rehearsed {
            turn: taking.turn(),
            outcome: Ok(Company {
                staying,
                ..Company::default()
            }),
        }
    }

    #[test]
    fn a_rehearsal_of_another_choice_is_not_believed() {
        let (mut taking, comparison) = taking();
        taking.decide(&comparison.disputes[0], Verdict::Theirs);
        let late = heard(&taking, vec![part(1, "look.opacity")]);
        taking.hear(late.clone());
        assert!(taking.rehearsed_now().is_some());
        taking.toggle_object(&comparison.objects[1]);
        assert_eq!(taking.rehearsed_now(), None);
        let before = taking.clone();
        taking.hear(late);
        assert_eq!(taking, before);
    }

    /// Сняли одну — не живущая без неё снялась следом. Отметили её рукой — она снова в деле и сильнее снятой.
    #[test]
    fn a_tick_goes_after_the_one_it_needs_and_comes_back_by_hand() {
        let (mut taking, comparison) = taking();
        taking.decide(&comparison.disputes[0], Verdict::Mine);
        let [first, second] = &comparison.objects[..] else {
            panic!("два объекта");
        };
        taking.toggle_object(second);
        taking.hear(heard(&taking, vec![part(1, "look.opacity")]));
        assert_eq!(taking.tick_of(first), Tick::Partly);
        assert_eq!(taking.chosen(), 1);
        assert!(taking.has_staying());
        taking.toggle_row(&first.rows[1]);
        assert_eq!((taking.tick_of(first), taking.chosen()), (Tick::On, 2));
        let insisted = taking.plan().unwrap().insisted().unwrap();
        let by_hand = Pick::Part(part(1, "look.opacity"));
        assert_eq!(insisted.choice, Choice::Only(vec![by_hand]));
        // Вернули и снятую: спорить больше некому.
        taking.toggle_object(second);
        assert!(taking.plan().unwrap().insisted().is_none());
    }
}
