//! Выбранная часть чужой работы.
//!
//! Из `base` выросла работа `head`. Берут не всю: названные объекты и свойства или всё, кроме названных. Итог — самостоятельный
//! верный документ, в котором от `base` отличается только взятое. Дальше его сводят с третьей стороной обычным слиянием
//! ([`super::Sides`]): второго способа сводить правки здесь нет.
//!
//! Часть живёт не одна: новый эффект требует клипа, на котором лежит, клип — файла, который показывает. Недостающее берут
//! вместе с ней и называют; а из «всего, кроме» вместе с названным уходит то, что без него не живёт. Не вышло верного
//! документа и так — отказ с причиной.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `parts` | Неделимые части и связи между ними |
//! | `lacks` | Чего не хватает выбранному и чем это восполнить |
//! | `mentions` | Кого объект называет по номеру |
//! | `taking` | Перенос выбранных значений |
//! | `yielding` | Спор, который человек решил в пользу принимаемой работы |
mod lacks;
mod mentions;
mod parts;
mod taking;
mod yielding;

use super::{Project, Rule, Sides, place::Place};
use crate::model::{
    difference::DocumentObject,
    dispute::{Claims, Unit},
    knowledge::Knowledge,
    labour,
};
use lacks::{Lack, Stage};
use parts::{Item, Items};
use std::collections::{BTreeMap, BTreeSet};
pub(in crate::model::project) use taking::take_montage;
pub use yielding::{Verdict, Yielded};

/// Что назвали в чужой работе.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pick {
    /// Объект со всем, что в нём лежит, где бы его ни поменяли.
    Object(DocumentObject),
    /// Одна независимая часть.
    Part(Unit),
}

/// Какую часть работы берут.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Choice {
    #[default]
    Everything,
    Only(Vec<Pick>),
    Except(Vec<Pick>),
}

/// Часть, с которой вышло не так, как просили, и из-за чего.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pulled {
    pub unit: Unit,
    /// Из-за чего. `None` — это следствие всего взятого: с последним клипом ушла и его дорожка.
    pub with: Option<Unit>,
}

/// Документ с выбранным.
#[derive(Debug, Clone)]
pub struct Chosen {
    pub document: Project,
    /// Всё, что дошло, вместе с тем, что потянулось.
    pub taken: Vec<Unit>,
    /// Взято, хотя об этом не просили: названное без этого не живёт.
    pub pulled: Vec<Pulled>,
    /// Разрешали взять, но таким, как в работе, оно не стало: без оставленного не живёт или документ подвинул его сам. Например,
    /// обрезка титра вошла, а сам он уехал за графику, которая рядом с ним выросла. Сравнение покажет это снова.
    pub left: Vec<Pulled>,
}

/// Почему часть взять нельзя.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CannotChoose {
    /// Названного в этой работе нет: такого объекта или свойства она не меняла.
    NotThere(Box<Pick>),
    /// Взять нечего: выбранное ничего не меняет.
    Nothing,
    /// Без остальной работы эта часть ломает документ, и чем её дополнить, не видно.
    Breaks {
        rule: Rule,
        place: Place,
        objects: Vec<DocumentObject>,
    },
}

/// Группа перемен.
type Group = usize;

/// В какую сторону меняют выбор, когда части не хватает другой.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// Недостающее берут вместе с названным.
    Pull,
    /// То, чему не хватает названного, остаётся вместе с ним.
    Leave,
}

impl Project {
    /// Часть работы, превратившей этот документ в `head`.
    pub fn choose(
        &self,
        head: &Self,
        choice: &Choice,
        knowledge: &Knowledge,
    ) -> Result<Chosen, CannotChoose> {
        labour::note();
        let items = Items::between(self, head);
        if items.list.is_empty() {
            return Err(CannotChoose::Nothing);
        }
        let selection = Selection {
            base: self,
            head,
            items,
        };
        selection.make(choice, knowledge)
    }

    /// Перемены, которые привели к `head` и задевают `named`: меняют это или на этом стоят. Клип, поставленный на чужую вещь, о ней и
    /// спорит, хотя саму её не менял.
    pub(super) fn changes_at(&self, head: &Self, named: &BTreeSet<Pick>) -> Vec<Pick> {
        let items = Item::list(self, head).into_iter();
        let is_near = |item: &Item| {
            let mut named = named.iter();
            named.any(|pick| pick.names(item) || pick.is_under(item))
        };
        let near = items.filter(is_near);
        near.map(|item| Pick::Part(item.unit())).collect()
    }
}

impl Sides<'_> {
    /// Начало, в которое вошло всё, что обе стороны уже сделали одинаково: спорить об этом не о чем, и брать это второй раз
    /// незачем. `None` — одинакового нет.
    pub fn agreed_base(self, knowledge: &Knowledge) -> Option<Project> {
        let units = |claims: &Claims| -> BTreeSet<Unit> {
            let written = claims.iter().filter(|claim| claim.hold.is_write());
            written.map(|claim| known_as(claim.unit)).collect()
        };
        let ours = units(&self.ours.claims_since(self.base));
        let items = Items::between(self.base, self.theirs);
        let apart = Item::list(self.ours, self.theirs);
        // Кривую заводят целиком: оба впервые поставили ручке ключи — и разные ключи значат, что и кривые у них разные.
        let apart_units: BTreeSet<Unit> = {
            let units = apart.iter().flat_map(|item| &item.units);
            units
                .flat_map(|unit| [known_as(*unit), unit.curve()])
                .collect()
        };
        let apart_inside: BTreeSet<DocumentObject> = apart.iter().flat_map(Item::filled).collect();
        // Группу берут, только если одинаково в ней всё.
        let is_agreed = |unit: &Unit| {
            let unit = known_as(*unit);
            ours.contains(&unit) && !apart_units.contains(&unit)
        };
        // Новое берут целиком. Начало его не знает, и пока внутри разошлось хоть что-то, общим оно не станет: взятое у одной
        // стороны закрыло бы собой то, что сделала другая.
        let is_whole = |item: &Item| !item.is_new() || !apart_inside.contains(&item.object);
        let list = items.list.iter().enumerate();
        let other = list.filter(|(_, item)| {
            let is_same = item.units.iter().all(is_agreed);
            !is_same || !is_whole(item)
        });
        let other: BTreeSet<Group> = other.map(|(index, _)| items.group_of(index)).collect();
        let mut agreed: BTreeSet<Group> = items.groups().difference(&other).copied().collect();
        // И всё, без чего она не живёт, тоже.
        loop {
            let is_whole = |group: &Group| {
                let mut needed = items.needed_by(*group);
                needed.all(|(needed, _)| agreed.contains(&needed))
            };
            let kept: BTreeSet<Group> = agreed.iter().copied().filter(is_whole).collect();
            if kept.len() == agreed.len() {
                break;
            }
            agreed = kept;
        }
        if agreed.is_empty() {
            return None;
        }
        let selection = Selection {
            base: self.base,
            head: self.theirs,
            items,
        };
        let mut agreed = selection.settled(&agreed, knowledge).ok()?;
        // Последний клип сняли оба, а дорожка у обоих осталась: у каждого на ней уже своё.
        agreed.recall_tracks(self.base, [self.ours, self.theirs]);
        Some(agreed)
    }
}

struct Selection<'a> {
    base: &'a Project,
    head: &'a Project,
    items: Items,
}

impl Selection<'_> {
    fn make(&self, choice: &Choice, knowledge: &Knowledge) -> Result<Chosen, CannotChoose> {
        let all = self.items.groups();
        let (way, named) = match choice {
            Choice::Everything => return Ok(self.everything()),
            Choice::Only(picks) => (Way::Pull, self.named(picks)?),
            Choice::Except(picks) => (Way::Leave, self.named(picks)?),
        };
        let mut why: BTreeMap<Group, Unit> = BTreeMap::new();
        // Растёт всегда один набор: взятое или оставленное. Поэтому кругов не больше, чем групп.
        let mut grown = named.clone();
        let mut document = loop {
            self.close(way, &mut grown, &mut why);
            let taken = self.taken(way, &all, &grown);
            if taken.is_empty() {
                return Err(CannotChoose::Nothing);
            }
            let lack = match self.settled(&taken, knowledge) {
                Ok(document) => break document,
                Err(lack) => self.fewest(*lack, way, &taken, knowledge),
            };
            let more = match way {
                Way::Pull => &lack.cure,
                Way::Leave => &lack.cause,
            };
            let more: Vec<Group> = more.difference(&grown).copied().collect();
            if more.is_empty() {
                return Err(lack.otherwise);
            }
            let because = match way {
                Way::Pull => lack.cause.first(),
                Way::Leave => lack.cure.first(),
            };
            let because = because.or(grown.first()).copied().unwrap_or_default();
            for group in more {
                why.insert(group, self.items.list[because].unit());
                grown.insert(group);
            }
        };
        if document == *self.base {
            return Err(CannotChoose::Nothing);
        }
        for one in [self.base, self.head] {
            document.rejoin(one);
        }
        Ok(self.told(document, choice, &why))
    }

    /// Документ с выбранным, в котором пересчитано всё выведенное.
    fn settled(
        &self,
        taken: &BTreeSet<Group>,
        knowledge: &Knowledge,
    ) -> Result<Project, Box<Lack>> {
        let document = self.document_with(taken, Stage::Taken, knowledge);
        if let Some(lack) = self.lack_of(&document, taken, Stage::Taken) {
            return Err(Box::new(lack));
        }
        let document = self.recounted(document, knowledge);
        let lack = self
            .lack_of(&document, taken, Stage::Settled)
            .or_else(|| self.made_twice(&document, taken));
        lack.map_or(Ok(document), |lack| Err(Box::new(lack)))
    }

    /// Документ, в который перенесли `taken`.
    fn document_with(
        &self,
        taken: &BTreeSet<Group>,
        stage: Stage,
        knowledge: &Knowledge,
    ) -> Project {
        let document = self.base.with_taken(self.head, &self.items.basket(taken));
        match stage {
            Stage::Taken => document,
            Stage::Settled => self.recounted(document, knowledge),
        }
    }

    fn recounted(&self, mut document: Project, knowledge: &Knowledge) -> Project {
        let sides = Sides {
            base: self.base,
            ours: self.base,
            theirs: self.head,
        };
        document.settle(sides, knowledge);
        document
    }

    /// Что на самом деле дошло. Последствия документ доводит сам: с последним клипом уходит и его дорожка, — поэтому итог
    /// читают по нему, а не по списку взятого.
    fn told(&self, document: Project, choice: &Choice, why: &BTreeMap<Group, Unit>) -> Chosen {
        let written = |claims: Claims| -> BTreeSet<Unit> {
            let written = claims.iter().filter(|claim| claim.hold.is_write());
            written.map(|claim| known_as(claim.unit)).collect()
        };
        let left = written(self.head.claims_since(&document));
        let arrived = written(document.claims_since(self.base));
        let is_wanted = self.wanted(choice);
        // Части группы неделимы, и причина у них — та из них, которую назвали.
        let mut named: BTreeMap<(Group, bool), Unit> = BTreeMap::new();
        for (index, item) in self.items.list.iter().enumerate() {
            for unit in &item.units {
                let own = (self.items.group_of(index), is_wanted(*unit));
                named.entry(own).or_insert(*unit);
            }
        }
        let mut chosen = Chosen {
            document,
            taken: Vec::new(),
            pulled: Vec::new(),
            left: Vec::new(),
        };
        let mut told: BTreeSet<Unit> = BTreeSet::new();
        for (index, item) in self.items.list.iter().enumerate() {
            for unit in item.units.iter().filter(|unit| told.insert(**unit)) {
                let group = self.items.group_of(index);
                let is_wanted = is_wanted(*unit);
                let with = why.get(&group).or_else(|| named.get(&(group, !is_wanted)));
                let odd = Pulled {
                    unit: *unit,
                    with: with.copied(),
                };
                match (left.contains(&known_as(*unit)), is_wanted) {
                    (false, wanted) => {
                        chosen.taken.push(*unit);
                        chosen.pulled.extend((!wanted).then_some(odd));
                    }
                    (true, true) => chosen.left.push(odd),
                    // Не просили, и таким, как в работе, оно не стало, но прежним тоже не осталось: убрали первый вид графики — и
                    // первым стал другой.
                    (true, false) if arrived.contains(&known_as(*unit)) => {
                        chosen.taken.push(*unit);
                        chosen.pulled.push(odd);
                    }
                    (true, false) => {}
                }
            }
        }
        let told: BTreeSet<Unit> = told.into_iter().map(known_as).collect();
        // С дорожки взяли последний клип, и она ушла, а в самой работе осталась: там её заодно настроили.
        let is_track_gone = |unit: &&Unit| match unit.object {
            DocumentObject::Track(track) => chosen.document.track_anywhere(track).is_none(),
            _ => false,
        };
        let gone: Vec<Unit> = arrived
            .difference(&told)
            .filter(is_track_gone)
            .copied()
            .collect();
        let odd = gone.iter().map(|unit| Pulled {
            unit: *unit,
            with: None,
        });
        chosen.pulled.extend(odd);
        chosen.taken.extend(gone);
        // Клип в виде графики берут целиком. То, что у вида и основы вышло одинаковым, отдельной переменой не названо, а без
        // основы оно в виде своё: зона копий приходит вместе с самими копиями.
        let in_looks = arrived.difference(&told);
        for unit in in_looks.filter(|unit| unit.place.look.is_some()) {
            let mut near = chosen.taken.iter();
            if let Some(near) = near.find(|own| own.place == unit.place).copied() {
                chosen.pulled.push(Pulled {
                    unit: *unit,
                    with: Some(near),
                });
                chosen.taken.push(*unit);
            }
        }
        chosen.taken.sort_unstable();
        chosen.pulled.sort_unstable();
        chosen.left.sort_unstable();
        chosen
    }

    /// Работа целиком: разбирать её незачем.
    fn everything(&self) -> Chosen {
        Chosen {
            document: self.head.clone(),
            taken: self.units_of(&self.items.groups()),
            pulled: Vec::new(),
            left: Vec::new(),
        }
    }

    fn units_of(&self, groups: &BTreeSet<Group>) -> Vec<Unit> {
        let items = self.items.list.iter().enumerate();
        let items = items.filter(|(index, _)| groups.contains(&self.items.group_of(*index)));
        let units: BTreeSet<Unit> = items.flat_map(|(_, item)| &item.units).copied().collect();
        units.into_iter().collect()
    }

    /// Группы, которые назвали.
    fn named(&self, picks: &[Pick]) -> Result<BTreeSet<Group>, CannotChoose> {
        let mut named = BTreeSet::new();
        for pick in picks {
            let own = self.items.matching(|item| pick.names(item));
            if own.is_empty() {
                return Err(CannotChoose::NotThere(Box::new(*pick)));
            }
            named.extend(own);
        }
        if named.is_empty() {
            return Err(CannotChoose::Nothing);
        }
        Ok(named)
    }

    /// Просили ли эту часть.
    fn wanted(&self, choice: &Choice) -> impl Fn(Unit) -> bool + use<> {
        let (picks, is_named_wanted) = match choice {
            Choice::Everything => (&[][..], false),
            Choice::Only(picks) => (&picks[..], true),
            Choice::Except(picks) => (&picks[..], false),
        };
        let named = self.items.list.iter();
        let named = named.filter(|item| picks.iter().any(|pick| pick.names(item)));
        let named: BTreeSet<Unit> = named.flat_map(|item| &item.units).copied().collect();
        move |unit| named.contains(&unit) == is_named_wanted
    }

    fn taken(&self, way: Way, all: &BTreeSet<Group>, grown: &BTreeSet<Group>) -> BTreeSet<Group> {
        match way {
            Way::Pull => grown.clone(),
            Way::Leave => all.difference(grown).copied().collect(),
        }
    }

    /// Дополняет набор тем, что известно без пробы: чего требуют взятые части, или кому нужны оставленные.
    fn close(&self, way: Way, grown: &mut BTreeSet<Group>, why: &mut BTreeMap<Group, Unit>) {
        let mut waiting: Vec<Group> = grown.iter().copied().collect();
        let dependants = match way {
            Way::Pull => BTreeMap::new(),
            Way::Leave => self.dependants(),
        };
        while let Some(group) = waiting.pop() {
            let related: Vec<(Group, usize)> = match way {
                Way::Pull => {
                    let needed = self.items.needed_by(group);
                    needed.map(|(needed, (who, _))| (needed, who)).collect()
                }
                Way::Leave => dependants.get(&group).cloned().unwrap_or_default(),
            };
            for (related, because) in related {
                if grown.insert(related) {
                    why.insert(related, self.items.list[because].unit());
                    waiting.push(related);
                }
            }
        }
    }

    /// Кому нужна каждая группа.
    fn dependants(&self) -> BTreeMap<Group, Vec<(Group, usize)>> {
        let mut found: BTreeMap<Group, Vec<(Group, usize)>> = BTreeMap::new();
        for group in self.items.groups() {
            for (needed, (_, whom)) in self.items.needed_by(group) {
                found.entry(needed).or_default().push((group, whom));
            }
        }
        found
    }
}

/// Имя, под которым часть узнают и после смены основы: кривая у вида графики или вся своя, или вся от основы.
pub(super) fn known_as(unit: Unit) -> Unit {
    if unit.place.look.is_some() {
        unit.curve()
    } else {
        unit
    }
}

impl Pick {
    /// Об этой ли перемене речь.
    fn names(self, item: &Item) -> bool {
        match self {
            Self::Object(object) => item.is_inside(object),
            Self::Part(unit) => {
                let mut units = item.units.iter();
                units.any(|own| known_as(*own) == known_as(unit))
            }
        }
    }

    /// Стоит ли эта перемена на названном.
    fn is_under(self, item: &Item) -> bool {
        item.leans.iter().any(|lean| match self {
            Self::Object(object) => lean.object == object,
            Self::Part(unit) => known_as(*lean) == known_as(unit),
        })
    }
}

impl Project {
    /// Есть ли в документе объект, которого назвали с места `place`.
    fn has_object(&self, object: DocumentObject, place: Place) -> bool {
        match object {
            DocumentObject::Media(media) => self.media_source(media).is_some(),
            DocumentObject::Tracked(object) => self.objects.get(object).is_some(),
            DocumentObject::Table(table) => self.tables.get(table).is_some(),
            DocumentObject::Instrument(instrument) => {
                self.band.instruments().get(instrument).is_some()
            }
            DocumentObject::Pattern(pattern) => self.band.patterns().get(pattern).is_some(),
            DocumentObject::Note(note) => {
                let mut patterns = self.band.patterns().iter();
                patterns.any(|(_, pattern)| pattern.note(note).is_some())
            }
            DocumentObject::Compound(compound) => self.compound(compound).is_some(),
            DocumentObject::Clip(clip) => self.clip_in(place.sequence, clip).is_some(),
            DocumentObject::Track(track) => {
                let mut tracks = self.sequences().flat_map(|(_, montage)| montage.tracks());
                tracks.any(|known| known.id() == track)
            }
            // Остальных по номеру не называют.
            _ => true,
        }
    }
}
