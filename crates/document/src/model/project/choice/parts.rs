//! Неделимые части чужой работы и то, что без чего не живёт.
//!
//! Перемену каждого свойства сверяют отдельно, но берут не по одному: половина новой связки ключей или край клипа без ключей,
//! отсчитанных от него, документа не составят. Такие перемены здесь стянуты в одну группу. Между группами остаются
//! направленные связи: новый эффект на новом клипе требует клипа, а клип без своего соседа обойдётся.
use super::{
    super::Project,
    taking::{CONTENT, MONTAGE},
};
use crate::model::{
    difference::{DocumentObject, ObjectChange, Property},
    dispute::{CLIP_PLACE, CLOCK, COPIES, LENGTH, Part, Unit, Written},
    ids::{ClipId, CompoundId},
    project::{Clip, SequenceId, place::Place},
    text::PARTS,
    wanted::{Basket, What},
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Номер перемены в списке.
type Index = usize;

/// Одна перемена: свойство объекта, его появление или уход.
pub(super) struct Item {
    pub(super) object: DocumentObject,
    pub(super) place: Place,
    what: What,
    holders: Vec<DocumentObject>,
    /// Что она меняет: по этим именам части называют снаружи.
    pub(super) units: Vec<Unit>,
    /// На чём она стоит, хотя сама этого не меняет.
    pub(super) leans: Vec<Unit>,
}

impl Item {
    /// Перемены, превратившие `base` в `head`, без связей между ними.
    pub(super) fn list(base: &Project, head: &Project) -> Vec<Self> {
        let written = head.written_since(base).into_iter();
        let list = written.flat_map(Written::one_by_one).map(Self::of);
        list.collect()
    }

    fn of(written: Written) -> Self {
        let what = match &written.change {
            ObjectChange::Created => What::Created,
            ObjectChange::Removed => What::Removed,
            // Перемены уже разложены по одному свойству, и пустых среди них нет.
            ObjectChange::Changed(properties) => {
                What::Changed(properties.first().copied().unwrap_or(MONTAGE))
            }
        };
        let (object, place, holders) = (written.object, written.place, written.holders.clone());
        let claims = written.claims();
        let units = |is_write| {
            let claims = claims.iter();
            let claims = claims.filter(move |claim| claim.hold.is_write() == is_write);
            claims.map(|claim| claim.unit).collect()
        };
        Self {
            object,
            place,
            what,
            holders,
            units: units(true),
            leans: units(false),
        }
    }

    /// Первое из имён перемены: под ним о ней и говорят.
    pub(super) fn unit(&self) -> Unit {
        let whole = Unit {
            object: self.object,
            place: self.place,
            part: Part::Whole,
        };
        self.units.first().copied().unwrap_or(whole)
    }

    fn writes(&self, part: Part) -> bool {
        self.units.iter().any(|unit| unit.part == part)
    }

    /// Появился, ушёл или переехал в другой монтаж: взять такое по частям нельзя.
    pub(super) fn is_whole_thing(&self) -> bool {
        const MOVED_OUT: What = What::Changed(MONTAGE);
        matches!(self.what, What::Created | What::Removed | MOVED_OUT)
    }

    pub(super) fn is_new(&self) -> bool {
        self.what == What::Created
    }

    pub(super) fn is_gone(&self) -> bool {
        self.what == What::Removed
    }

    pub(super) fn holders(&self) -> &[DocumentObject] {
        &self.holders
    }

    /// Стоит ли клип после этой перемены иначе.
    pub(super) fn moves_a_clip(&self) -> bool {
        let is_clip = matches!(self.object, DocumentObject::Clip(_));
        is_clip && (self.is_whole_thing() || self.writes(Part::Named(CLIP_PLACE)))
    }

    /// Мог ли объект с этой переменой назвать другого или перестать его называть.
    pub(super) fn carries_mentions(&self) -> bool {
        const NAMES_OTHERS: [&str; 20] = [
            "belonging",
            "beside",
            "matte",
            "physics",
            "follow",
            "steadiness",
            "wraps",
            "ties",
            "guide",
            "copies",
            "source",
            "picture",
            "lands_on",
            "behind",
            "instrument",
            "plays",
            "content",
            "chart",
            "joint",
            "path",
        ];
        match self.what {
            What::Created | What::Removed => true,
            What::Changed(Property::Field(field)) => {
                NAMES_OTHERS.contains(&field) || self.is_whole_thing()
            }
            // Вместе с кривой меняют и её ведущую, а силы и сетки тела лежат среди ручек.
            What::Changed(Property::Keys(_) | Property::PartKeys(..)) => true,
            What::Changed(_) => matches!(self.object, DocumentObject::Mask(_)),
        }
    }

    /// Объекты, которые от этой перемены стали другими внутри: сам он и всё, что заводят вместе с содержимым.
    pub(super) fn filled(&self) -> impl Iterator<Item = DocumentObject> {
        let holders = self.holders.iter().copied();
        let holders = holders.filter(|holder| is_made_full(*holder));
        let inside = match self.place.sequence {
            SequenceId::Root => None,
            SequenceId::Compound(graphic) => Some(DocumentObject::Compound(graphic)),
        };
        std::iter::once(self.object).chain(holders).chain(inside)
    }

    pub(super) fn is_inside(&self, object: DocumentObject) -> bool {
        self.object == object || self.holders.contains(&object)
    }

    /// Клип, которому принадлежит перемена.
    pub(super) fn clip(&self) -> Option<ClipId> {
        let owners = std::iter::once(&self.object).chain(&self.holders);
        let mut clips = owners.filter_map(|owner| match owner {
            DocumentObject::Clip(clip) => Some(*clip),
            _ => None,
        });
        clips.next()
    }
}

/// Все перемены вместе со связями.
pub(super) struct Items {
    pub(super) list: Vec<Item>,
    /// Группа каждой перемены: номер одной из них.
    group: Vec<Index>,
    /// Каких групп требует группа и из-за каких двух перемен.
    needs: BTreeMap<Index, BTreeMap<Index, (Index, Index)>>,
    by_object: HashMap<DocumentObject, Vec<Index>>,
}

/// Связи, пока их собирают.
struct Ties<'a> {
    list: &'a [Item],
    by_object: &'a HashMap<DocumentObject, Vec<Index>>,
    by_unit: HashMap<Unit, Vec<Index>>,
    parent: Vec<Index>,
    needs: Vec<(Index, Index)>,
}

impl Items {
    /// Перемены, превратившие `base` в `head`.
    pub(super) fn between(base: &Project, head: &Project) -> Self {
        let list = Item::list(base, head);
        let mut by_object: HashMap<DocumentObject, Vec<Index>> = HashMap::new();
        let mut by_unit: HashMap<Unit, Vec<Index>> = HashMap::new();
        for (index, item) in list.iter().enumerate() {
            by_object.entry(item.object).or_default().push(index);
            for unit in &item.units {
                by_unit.entry(*unit).or_default().push(index);
            }
        }
        let mut ties = Ties {
            list: &list,
            by_object: &by_object,
            by_unit,
            parent: (0..list.len()).collect(),
            needs: Vec::new(),
        };
        ties.collect(base, head);
        let group: Vec<Index> = (0..list.len()).map(|index| ties.group_of(index)).collect();
        let mut needs: BTreeMap<Index, BTreeMap<Index, (Index, Index)>> = BTreeMap::new();
        for (who, whom) in ties.needs {
            if group[who] != group[whom] {
                let needed = needs.entry(group[who]).or_default();
                needed.entry(group[whom]).or_insert((who, whom));
            }
        }
        Self {
            group,
            needs,
            by_object,
            list,
        }
    }

    pub(super) fn group_of(&self, index: Index) -> Index {
        self.group[index]
    }

    pub(super) fn groups(&self) -> BTreeSet<Index> {
        self.group.iter().copied().collect()
    }

    /// Группы, в которых есть перемена, подошедшая под `is_wanted`.
    pub(super) fn matching(&self, is_wanted: impl Fn(&Item) -> bool) -> BTreeSet<Index> {
        let wanted = self.list.iter().enumerate();
        let wanted = wanted.filter(|(_, item)| is_wanted(item));
        wanted.map(|(index, _)| self.group[index]).collect()
    }

    /// Перемены самого объекта.
    pub(super) fn of_object(&self, object: DocumentObject) -> impl Iterator<Item = (Index, &Item)> {
        let own = self.by_object.get(&object).into_iter().flatten();
        own.map(|index| (*index, &self.list[*index]))
    }

    /// Чего требует группа: чего именно и какой своей переменой.
    pub(super) fn needed_by(&self, group: Index) -> impl Iterator<Item = (Index, (Index, Index))> {
        let needs = self.needs.get(&group).into_iter().flatten();
        needs.map(|(needed, why)| (*needed, *why))
    }

    /// Выбранные группы так, как их спрашивают при переносе.
    pub(super) fn basket(&self, taken: &BTreeSet<Index>) -> Basket {
        let mut basket = Basket::default();
        let own = self.list.iter().zip(&self.group);
        for (item, _) in own.filter(|(_, group)| taken.contains(group)) {
            basket.put(item.object, item.place, item.what);
            if let Some(clip) = item.clip().filter(|_| item.place.look.is_some()) {
                basket.put_look_clip(clip, item.place);
            }
        }
        basket
    }
}

/// Создают ли объект вместе со всем, что в нём лежит. Дорожку и формат заводят пустыми: клипы на них — уже своя работа.
const fn is_made_full(object: DocumentObject) -> bool {
    !matches!(object, DocumentObject::Track(_) | DocumentObject::Format(_))
}

impl Ties<'_> {
    fn group_of(&mut self, index: Index) -> Index {
        let mut root = index;
        while self.parent[root] != root {
            root = self.parent[root];
        }
        // Путь укорачивают на ходу: следующий вопрос о том же стоит одного шага.
        let mut step = index;
        while self.parent[step] != root {
            step = std::mem::replace(&mut self.parent[step], root);
        }
        root
    }

    /// Клип ушёл в новую графику, а на его место встала её копия: это одно действие. Без копии взятый клип просто пропал бы из
    /// монтажа.
    fn tie_folded(&mut self, base: &Project, head: &Project) {
        let items = || self.list.iter().enumerate();
        let mut copies: HashMap<(SequenceId, CompoundId), Vec<Index>> = HashMap::new();
        for (index, item) in items().filter(|(_, item)| item.is_new()) {
            let DocumentObject::Clip(clip) = item.object else {
                continue;
            };
            let sequence = item.place.sequence;
            let shown = head.clip_in(sequence, clip).and_then(Clip::compound);
            if let Some(graphic) = shown.filter(|graphic| base.compound(*graphic).is_none()) {
                copies.entry((sequence, graphic)).or_default().push(index);
            }
        }
        let mut needs = Vec::new();
        for (index, item) in items().filter(|(_, item)| item.what == What::Changed(MONTAGE)) {
            let (DocumentObject::Clip(clip), SequenceId::Compound(graphic)) =
                (item.object, item.place.sequence)
            else {
                continue;
            };
            let mut montages = base.sequences();
            let left = montages.find(|(sequence, _)| base.clip_in(*sequence, clip).is_some());
            let known = left.and_then(|(sequence, _)| copies.get(&(sequence, graphic)));
            needs.extend(known.into_iter().flatten().map(|copy| (index, *copy)));
        }
        self.needs.extend(needs);
    }

    /// Порознь эти две перемены не берут.
    fn join(&mut self, one: Index, other: Index) {
        let (one, other) = (self.group_of(one), self.group_of(other));
        let (first, second) = (one.min(other), one.max(other));
        self.parent[second] = first;
    }

    fn collect(&mut self, base: &Project, head: &Project) {
        self.join_common_units();
        for index in 0..self.list.len() {
            self.tie_to_holders(index);
            self.tie_to_whole(index);
            self.tie_to_carrier(index);
            self.tie_to_leaned(index);
            self.tie_to_place_group(index);
        }
        self.tie_removed_tracks(base);
        self.tie_folded(base, head);
        self.tie_crowded(base, head);
        self.tie_lengths(head);
        self.tie_notes(head);
    }

    /// Одна и та же часть под разными именами: оба края клипа, все постоянные значения эффекта.
    fn join_common_units(&mut self) {
        let groups: Vec<Vec<Index>> = self.by_unit.values().cloned().collect();
        for group in groups {
            for pair in group.windows(2) {
                self.join(pair[0], pair[1]);
            }
        }
    }

    /// Вещь внутри другой: с новой она приходит, с убранной уходит.
    fn tie_to_holders(&mut self, index: Index) {
        let list = self.list;
        let item = &list[index];
        for holder in &item.holders {
            let known: Vec<Index> = self.by_object.get(holder).cloned().unwrap_or_default();
            for owner in known {
                let whole = &list[owner];
                if !whole.is_whole_thing() {
                    continue;
                }
                let is_track = matches!(holder, DocumentObject::Track(_));
                if is_track && !item.moves_a_clip() {
                    // На новой дорожке клип лежит местом, а не цветом.
                    continue;
                }
                if whole.what == What::Removed || is_made_full(*holder) {
                    self.join(owner, index);
                } else {
                    self.needs.push((index, owner));
                }
            }
        }
    }

    /// Объект стал другим целиком: его свойства порознь уже ничего не значат.
    fn tie_to_whole(&mut self, index: Index) {
        let list = self.list;
        let item = &list[index];
        if !item.writes(Part::Whole) {
            return;
        }
        let own: Vec<Index> = self
            .by_object
            .get(&item.object)
            .cloned()
            .unwrap_or_default();
        for other in own {
            if item.is_whole_thing() || list[other].place == item.place {
                self.join(index, other);
            }
        }
    }

    /// Копии и другое содержимое клипа приходят целиком ([`super::taking`]), вместе со всем, что в них завели. Порознь их не
    /// назвать: зону принесли бы копии, а перемена числилась бы невзятой.
    fn tie_to_carrier(&mut self, index: Index) {
        let list = self.list;
        let item = &list[index];
        let (clip, carrier) = match item.object {
            DocumentObject::Zone { clip, .. } => (clip, Property::Field(COPIES)),
            DocumentObject::Force { clip, .. } => (clip, CONTENT),
            _ => return,
        };
        let own = self.by_object.get(&DocumentObject::Clip(clip)).cloned();
        for other in own.unwrap_or_default() {
            if list[other].place == item.place && list[other].what == What::Changed(carrier) {
                self.join(index, other);
            }
        }
    }

    /// То, на что перемена опирается.
    fn tie_to_leaned(&mut self, index: Index) {
        let list = self.list;
        for lean in &list[index].leans {
            match lean.part {
                // Общий цвет титра виден и под своими отрезками: брать ради него буквы незачем.
                Part::Named(PARTS) if lean.object == list[index].object => {}
                // Длину считают по содержимому: о ней ниже.
                Part::Named(LENGTH) => {}
                Part::Named(CLOCK) => {
                    for other in self.by_unit.get(lean).cloned().unwrap_or_default() {
                        self.join(index, other);
                    }
                }
                // Кусок отрезан от клипа: край того и сам кусок — одно действие. Первый могли после этого и свернуть в графику:
                // без куска на его месте осталась бы дыра.
                Part::Whole => {
                    let own = self.by_object.get(&lean.object).cloned();
                    for other in own.unwrap_or_default() {
                        let is_there = list[other].place == lean.place
                            || list[other].what == What::Changed(MONTAGE);
                        if is_there && list[other].moves_a_clip() {
                            self.join(index, other);
                        }
                    }
                }
                _ => {
                    for other in self.by_unit.get(lean).cloned().unwrap_or_default() {
                        self.needs.push((index, other));
                    }
                }
            }
        }
    }

    /// Клип в виде графики и своё у клипа в другом формате берут целиком.
    fn tie_to_place_group(&mut self, index: Index) {
        let list = self.list;
        let item = &list[index];
        let Some(clip) = item.clip() else {
            return;
        };
        if item.place.look.is_none() && item.place.format.is_none() {
            return;
        }
        let of_clip = Unit {
            object: DocumentObject::Clip(clip),
            place: item.place,
            // Имя части здесь ничего не значит: по нему находят первую перемену группы.
            part: Part::Named("group"),
        };
        let first = *self
            .by_unit
            .entry(of_clip)
            .or_default()
            .first()
            .unwrap_or(&index);
        self.by_unit.insert(of_clip, vec![first]);
        self.join(first, index);
    }

    /// Дорожку не убрать из-под клипов: каждый с неё ушёл или уехал.
    fn tie_removed_tracks(&mut self, base: &Project) {
        let list = self.list;
        let gone: BTreeMap<_, Index> = list
            .iter()
            .enumerate()
            .filter_map(|(index, item)| match (item.object, item.what) {
                (DocumentObject::Track(track), What::Removed) => Some((track, index)),
                _ => None,
            })
            .collect();
        if gone.is_empty() {
            return;
        }
        for (_, montage) in base.sequences() {
            for track in montage.tracks() {
                let Some(owner) = gone.get(&track.id()) else {
                    continue;
                };
                for clip in track.clips() {
                    self.need_place_of(*owner, clip.id());
                }
            }
        }
    }

    /// Клип встал туда, где раньше стоял другой: сначала тот обязан уйти.
    fn tie_crowded(&mut self, base: &Project, head: &Project) {
        let list = self.list;
        for (index, item) in list.iter().enumerate() {
            let DocumentObject::Clip(clip) = item.object else {
                continue;
            };
            let is_taken_away = item.what == What::Removed || item.place.look.is_some();
            if is_taken_away || !item.moves_a_clip() {
                continue;
            }
            for other in crowded_out(base, head, item.place.sequence, clip) {
                self.need_place_of(index, other);
            }
        }
    }

    fn need_place_of(&mut self, index: Index, clip: ClipId) {
        let own = self.by_object.get(&DocumentObject::Clip(clip));
        let own = own.into_iter().flatten();
        let moved = own.filter(|other| self.list[**other].moves_a_clip());
        let moved = moved.map(|other| (index, *other));
        self.needs.extend(moved);
    }

    /// Копия графики вытянулась по её новому содержимому: без него она показала бы пустоту.
    fn tie_lengths(&mut self, head: &Project) {
        let list = self.list;
        let mut lengths: BTreeMap<CompoundId, Index> = BTreeMap::new();
        for (index, item) in list.iter().enumerate() {
            if let DocumentObject::Compound(compound) = item.object
                && item.writes(Part::Named(LENGTH))
            {
                lengths.insert(compound, index);
            }
        }
        if lengths.is_empty() {
            return;
        }
        for (index, item) in list.iter().enumerate() {
            if !item.moves_a_clip() {
                continue;
            }
            // Длину графики задают клипы внутри неё.
            if let SequenceId::Compound(compound) = item.place.sequence
                && let Some(length) = lengths.get(&compound)
            {
                self.needs.push((*length, index));
            }
            let DocumentObject::Clip(clip) = item.object else {
                continue;
            };
            let shown = head.clip_in(item.place.sequence, clip);
            if let Some(length) = shown
                .and_then(Clip::compound)
                .and_then(|it| lengths.get(&it))
            {
                self.needs.push((index, *length));
            }
        }
    }

    /// Нота стоит в партии инструмента, а он бывает новым.
    fn tie_notes(&mut self, head: &Project) {
        let list = self.list;
        for (index, item) in list.iter().enumerate() {
            let is_note = matches!(item.object, DocumentObject::Note(_));
            if !is_note || item.what == What::Removed {
                continue;
            }
            for instrument in head.mentioned_by(item.object, item.place) {
                let own = self.by_object.get(&instrument).into_iter().flatten();
                let made = own.filter(|other| list[**other].what == What::Created);
                self.needs.extend(made.map(|other| (index, *other)));
            }
        }
    }
}

/// Клипы, которые в `base` стояли там, куда в `head` встал `clip`, и которые он там уже не застал.
fn crowded_out(base: &Project, head: &Project, sequence: SequenceId, clip: ClipId) -> Vec<ClipId> {
    let on_track = |document: &Project, track| -> Option<usize> {
        let tracks = document.montage(sequence)?.tracks();
        tracks.iter().position(|known| known.id() == track)
    };
    let Some(montage) = head.montage(sequence) else {
        return Vec::new();
    };
    let mut tracks = montage.tracks().iter();
    let Some((track, placed)) = tracks.find_map(|track| Some((track, track.clip(clip)?))) else {
        return Vec::new();
    };
    let Some(was) = on_track(base, track.id()).zip(base.montage(sequence)) else {
        return Vec::new();
    };
    let was = &was.1.tracks()[was.0];
    let known = was.clip_indices_in_window(placed.start(), placed.end());
    let earlier = known.into_iter().map(|at| &was.clips()[at]);
    let earlier = earlier.filter(|other| {
        // Наложенное и в `head` — это замысел, а не помеха.
        let still = track.clip(other.id());
        let is_layered = still.is_some_and(|still| still.timeline().intersects(placed.timeline()));
        other.id() != clip && other.timeline().intersects(placed.timeline()) && !is_layered
    });
    earlier.map(Clip::id).collect()
}
