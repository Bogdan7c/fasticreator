//! Стек правок клипа или дорожки: порядок расчёта и папки.
//!
//! Папка — это метка у подряд стоящих правок. Пустых папок не бывает: с последней правкой уходит
//! и папка. Папки в папках не нужны, и их нет.
use super::{EffectInstance, EffectKeyframes, EffectKind};
use crate::model::inherit::{Inherit, Way, merge_listed, pick, pick_listed};
use crate::model::weight::weighs;
use crate::model::{
    difference::DocumentObject,
    effect_name::EffectName,
    effects::EffectTarget,
    ids::{EffectId, FolderId, IdAllocator},
    mask::MaskStack,
    time::Time,
    wanted::{Picked, TakesOrder},
};
use effect_catalog::Effect;
use std::{collections::HashMap, ops::Range, sync::Arc};

/// Куда поставить правку. Место названо соседом, а не номером: номера сдвигаются.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectPlacement {
    /// Самой первой, вне папок.
    First,
    /// Перед этой правкой и в той же папке, что она.
    Before(EffectId),
    /// Перед папкой, снаружи.
    BeforeFolder(FolderId),
    /// Последней внутри папки.
    LastIn(FolderId),
    /// Самой последней, вне папок.
    Last,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StackEnd {
    First,
    Last,
}

/// Сосед, по которому названо место, пропал.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingPlace {
    Effect(EffectId),
    Folder(FolderId),
}

/// Как правки папки видят картинку.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FolderOrder {
    /// Каждая получает то, что сделала предыдущая.
    #[default]
    InOrder,
    /// Все получают одну и ту же картинку, а их изменения складываются.
    SideBySide,
}

essence::essence! {
    enum FolderOrder { InOrder, SideBySide }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectFolder {
    pub id: FolderId,
    pub name: EffectName,
    pub enabled: bool,
    pub order: FolderOrder,
}

essence::essence! {
    struct EffectFolder { id, enabled, order }
    apart {
        name: "подпись человека",
    }
}

/// Правка самой папки. Содержимое при этом остаётся прежним, кроме `Remove`.
#[derive(Debug, Clone, PartialEq)]
pub enum FolderEdit {
    Rename(EffectName),
    Switch {
        enabled: bool,
    },
    Order(FolderOrder),
    Move(EffectPlacement),
    /// Убрать папку, а правки оставить на месте.
    Dissolve,
    /// Убрать папку вместе с правками.
    Remove,
}

/// Что положить в новую папку: пустых не бывает.
#[derive(Debug, Clone, PartialEq)]
pub enum FolderContent {
    Existing(EffectId),
    New(EffectKind),
}

/// Часть стека, которую считают целиком.
#[derive(Debug, Clone, PartialEq)]
pub enum StackPart<'a> {
    Single(&'a EffectInstance),
    SideBySide(Vec<&'a EffectInstance>),
}

/// Упорядоченный стек правок. Порядок — это данные документа и переживает Save/Open.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EffectStack {
    instances: Vec<EffectInstance>,
    folders: Vec<EffectFolder>,
}

essence::essence! {
    struct EffectStack { instances, folders }
}

/// Найденное место: номер в списке и папка.
struct Seat {
    index: usize,
    folder: Option<FolderId>,
}

impl Inherit for EffectStack {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        let lists = [self, then, now].map(|stack| stack.instances.as_slice());
        let folders = [self, then, now].map(|stack| stack.folders.as_slice());
        let merge = |own: &EffectInstance, then: &_, now: &_| own.inherited(then, now, way);
        match way {
            Way::Look => Self {
                instances: pick_listed(lists, EffectInstance::id, merge),
                folders: pick_listed(folders, |folder| folder.id, pick),
            },
            Way::Edits => Self {
                instances: merge_listed(lists, EffectInstance::id, merge),
                folders: merge_listed(folders, |folder| folder.id, pick),
            },
        }
    }
}

impl EffectStack {
    /// Берёт у `now` выбранное: новые и убранные правки, их свойства и маски. Порядок и папки — одна часть.
    pub(crate) fn take(&mut self, now: &Self, order: TakesOrder, picked: Picked<'_>) {
        if order == TakesOrder::Yes {
            self.folders.clone_from(&now.folders);
        }
        self.instances = picked.listed(
            [&self.instances, &now.instances],
            EffectInstance::id,
            DocumentObject::Effect,
            order,
            |own, now| own.with_taken(now, picked),
        );
    }

    pub(crate) const EMPTY: Self = Self {
        instances: Vec::new(),
        folders: Vec::new(),
    };

    /// Собирает стек из файла. `None` — папки в нём перепутаны: метка ведёт в никуда, папка
    /// пустая или разорвана чужой правкой.
    pub(crate) fn restored(
        instances: Vec<EffectInstance>,
        folders: Vec<EffectFolder>,
    ) -> Option<Self> {
        let stack = Self { instances, folders };
        stack.has_whole_folders().then_some(stack)
    }

    /// Каждая папка не пуста и лежит одним куском, а каждая метка на эффекте ведёт в неё.
    pub(crate) fn has_whole_folders(&self) -> bool {
        let known = |id: FolderId| self.folder(id).is_some();
        let has_strays = self
            .instances
            .iter()
            .any(|it| it.folder.is_some_and(|id| !known(id)));
        let is_whole = |folder: &EffectFolder| {
            let members = self.members(folder.id);
            let count = self
                .instances
                .iter()
                .filter(|it| it.folder == Some(folder.id))
                .count();
            count > 0 && members.len() == count
        };
        !has_strays && self.folders.iter().all(is_whole)
    }

    /// Эффекты, после которых звук проходит ещё и через `next`.
    pub(crate) fn followed_by(&self, next: &Self) -> Self {
        let instances = self.instances.iter().chain(&next.instances);
        let folders = self.folders.iter().chain(&next.folders);
        Self {
            instances: instances.cloned().collect(),
            folders: folders.cloned().collect(),
        }
    }

    /// Только правки картинки или только правки звука. Эффект, которого программа не знает,
    /// считается правкой картинки.
    pub(crate) fn only(&self, target: EffectTarget) -> Self {
        let belongs = |instance: &&EffectInstance| {
            instance.kind().target().unwrap_or(EffectTarget::Picture) == target
        };
        let instances: Vec<_> = self.instances.iter().filter(belongs).cloned().collect();
        let is_used = |folder: &&EffectFolder| {
            let mut members = instances.iter();
            members.any(|instance| instance.folder() == Some(folder.id))
        };
        let folders = self.folders.iter().filter(is_used).cloned().collect();
        Self { instances, folders }
    }

    /// Те же правки, но ни с каким другим клипом больше не связанные.
    pub(crate) fn unshared(mut self) -> Self {
        let instances = self.instances.into_iter();
        self.instances = instances.map(|it| it.sharing(None)).collect();
        self
    }

    pub fn instances(&self) -> &[EffectInstance] {
        &self.instances
    }

    pub fn instance(&self, id: EffectId) -> Option<&EffectInstance> {
        self.instances.iter().find(|instance| instance.id == id)
    }

    pub fn folders(&self) -> &[EffectFolder] {
        &self.folders
    }

    pub fn folder(&self, id: FolderId) -> Option<&EffectFolder> {
        self.folders.iter().find(|folder| folder.id == id)
    }

    /// Какие правки лежат в папке: номера в [`Self::instances`].
    pub fn members(&self, folder: FolderId) -> Range<usize> {
        let is_inside = |it: &EffectInstance| it.folder == Some(folder);
        let Some(start) = self.instances.iter().position(is_inside) else {
            return 0..0;
        };
        let inside = self.instances[start..]
            .iter()
            .take_while(|it| is_inside(it));
        start..start + inside.count()
    }

    /// Включена ли правка и не погашена ли она вместе со своей папкой.
    pub fn is_working(&self, instance: &EffectInstance) -> bool {
        let folder = instance.folder.and_then(|id| self.folder(id));
        instance.enabled && folder.is_none_or(|folder| folder.enabled)
    }

    /// Работающие правки в порядке расчёта. Выключенная папка гасит всё своё содержимое.
    pub fn working(&self) -> Vec<StackPart<'_>> {
        let mut parts = Vec::new();
        for group in self
            .instances
            .chunk_by(|a, b| a.folder.is_some() && a.folder == b.folder)
        {
            let folder = group[0].folder.and_then(|id| self.folder(id));
            if folder.is_some_and(|folder| !folder.enabled) {
                continue;
            }
            let enabled = group.iter().filter(|it| it.enabled);
            if folder.is_some_and(|folder| folder.order == FolderOrder::SideBySide) {
                let together: Vec<_> = enabled.collect();
                if !together.is_empty() {
                    parts.push(StackPart::SideBySide(together));
                }
            } else {
                parts.extend(enabled.map(StackPart::Single));
            }
        }
        parts
    }

    fn position(&self, id: EffectId) -> Option<usize> {
        self.instances.iter().position(|item| item.id == id)
    }

    fn seat(&self, placement: EffectPlacement) -> Result<Seat, MissingPlace> {
        let place = |index, folder| Ok(Seat { index, folder });
        let members = |id: FolderId| {
            let known = self.folder(id).map(|_| self.members(id));
            known.ok_or(MissingPlace::Folder(id))
        };
        match placement {
            EffectPlacement::First => place(0, None),
            EffectPlacement::Last => place(self.instances.len(), None),
            EffectPlacement::BeforeFolder(folder) => place(members(folder)?.start, None),
            EffectPlacement::LastIn(folder) => place(members(folder)?.end, Some(folder)),
            EffectPlacement::Before(other) => {
                let next = self.position(other).ok_or(MissingPlace::Effect(other))?;
                place(next, self.instances[next].folder)
            }
        }
    }

    /// Место снаружи папок перед правкой с номером `index`; за последней — конец списка.
    fn outside(&self, index: usize) -> EffectPlacement {
        match self.instances.get(index) {
            None => EffectPlacement::Last,
            Some(next) => next.folder.map_or(
                EffectPlacement::Before(next.id),
                EffectPlacement::BeforeFolder,
            ),
        }
    }

    /// Место сразу за правкой, в той же папке. `None` — такой правки нет.
    pub fn after(&self, effect: EffectId) -> Option<EffectPlacement> {
        let index = self.position(effect)?;
        let Some(folder) = self.instances[index].folder else {
            return Some(self.outside(index + 1));
        };
        let next = self.instances.get(index + 1);
        let neighbour = next.filter(|next| next.folder == Some(folder));
        Some(neighbour.map_or(EffectPlacement::LastIn(folder), |next| {
            EffectPlacement::Before(next.id)
        }))
    }

    /// Место сразу за папкой, снаружи.
    pub fn after_folder(&self, folder: FolderId) -> EffectPlacement {
        self.outside(self.members(folder).end)
    }

    /// Шаг к началу расчёта. Граница папки — тоже шаг. `None` — раньше уже некуда.
    pub fn earlier(&self, effect: EffectId) -> Option<EffectPlacement> {
        let index = self.position(effect)?;
        let own = self.instances[index].folder;
        let previous = index.checked_sub(1).map(|index| &self.instances[index]);
        match (own, previous) {
            (Some(folder), previous) if previous.and_then(|it| it.folder) != own => {
                Some(EffectPlacement::BeforeFolder(folder))
            }
            (_, None) => None,
            (None, Some(previous)) if previous.folder.is_some() => {
                previous.folder.map(EffectPlacement::LastIn)
            }
            (_, Some(previous)) => Some(EffectPlacement::Before(previous.id)),
        }
    }

    /// Шаг к концу расчёта. `None` — позже уже некуда.
    pub fn later(&self, effect: EffectId) -> Option<EffectPlacement> {
        let index = self.position(effect)?;
        let own = self.instances[index].folder;
        match (own, self.instances.get(index + 1)) {
            (Some(folder), next) if next.and_then(|it| it.folder) != own => {
                Some(self.after_folder(folder))
            }
            (_, None) => None,
            // Внутрь папки, перед её первой правкой.
            (None, Some(next)) if next.folder.is_some() => Some(EffectPlacement::Before(next.id)),
            (_, Some(next)) => self.after(next.id),
        }
    }

    pub(crate) fn place(
        &mut self,
        id: EffectId,
        kind: EffectKind,
        placement: EffectPlacement,
    ) -> Result<(), MissingPlace> {
        let Seat { index, folder } = self.seat(placement)?;
        let mut instance = EffectInstance::new(id, kind);
        instance.folder = folder;
        self.instances.insert(index, instance);
        Ok(())
    }

    /// Ставит готовую копию общей правки: с краю, снаружи папок.
    pub(crate) fn place_copy(&mut self, copy: EffectInstance, end: StackEnd) {
        let index = match end {
            StackEnd::First => 0,
            StackEnd::Last => self.instances.len(),
        };
        self.instances.insert(index, copy);
    }

    /// Кладёт правку в новую папку. Из прежней папки она уходит. `false` — такой правки нет.
    pub(crate) fn wrap(&mut self, effect: EffectId, folder: FolderId, name: EffectName) -> bool {
        // Внутри папки новой папке места нет: правка выходит за её начало.
        let outer = self.instance(effect).and_then(|it| it.folder);
        if let Some(outer) = outer {
            let leaves = self.move_to(effect, EffectPlacement::BeforeFolder(outer));
            if !matches!(leaves, Some(Ok(_))) {
                return false;
            }
        }
        let Some(instance) = self.instance_mut(effect) else {
            return false;
        };
        instance.folder = Some(folder);
        self.folders.push(EffectFolder {
            id: folder,
            name,
            enabled: true,
            order: FolderOrder::default(),
        });
        true
    }

    /// Правит папку. `None` — такой папки нет, `Some(Ok(false))` — всё и так было таким.
    pub(crate) fn edit_folder(
        &mut self,
        id: FolderId,
        edit: FolderEdit,
    ) -> Option<Result<bool, MissingPlace>> {
        let index = self.folders.iter().position(|folder| folder.id == id)?;
        let folder = &mut self.folders[index];
        let before = folder.clone();
        match edit {
            FolderEdit::Rename(name) => folder.name = name,
            FolderEdit::Switch { enabled } => folder.enabled = enabled,
            FolderEdit::Order(order) => folder.order = order,
            FolderEdit::Move(placement) => return Some(self.move_folder(id, placement)),
            FolderEdit::Dissolve => {
                let members = self.members(id);
                for member in &mut self.instances[members] {
                    member.folder = None;
                }
                self.forget_empty_folders();
                return Some(Ok(true));
            }
            FolderEdit::Remove => {
                let members = self.members(id);
                self.instances.drain(members);
                self.forget_empty_folders();
                return Some(Ok(true));
            }
        }
        Some(Ok(self.folders[index] != before))
    }

    /// Папка переезжает целиком. В другую папку она не ложится, а встаёт рядом.
    fn move_folder(
        &mut self,
        id: FolderId,
        placement: EffectPlacement,
    ) -> Result<bool, MissingPlace> {
        let Seat { index, folder } = self.seat(placement)?;
        let own = self.members(id);
        let to = match folder.filter(|other| *other != id) {
            None => index,
            Some(other) => match placement {
                EffectPlacement::LastIn(_) => self.members(other).end,
                _ => self.members(other).start,
            },
        };
        if (own.start..=own.end).contains(&to) {
            return Ok(false);
        }
        let to = if to > own.start { to - own.len() } else { to };
        let carried: Vec<_> = self.instances.drain(own).collect();
        self.instances.splice(to..to, carried);
        Ok(true)
    }

    fn forget_empty_folders(&mut self) {
        let instances = &self.instances;
        let is_used = |id: FolderId| instances.iter().any(|it| it.folder == Some(id));
        self.folders.retain(|folder| is_used(folder.id));
    }

    pub(crate) fn set_enabled(&mut self, id: EffectId, enabled: bool) -> Option<bool> {
        let instance = self
            .instances
            .iter_mut()
            .find(|instance| instance.id == id)?;
        if instance.enabled == enabled {
            return Some(false);
        }
        instance.enabled = enabled;
        Some(true)
    }

    /// `None` в ответе — такой правки нет.
    pub(crate) fn rename(&mut self, id: EffectId, name: Option<EffectName>) -> Option<bool> {
        let instance = self.instance_mut(id)?;
        let is_changed = instance.name != name;
        instance.name = name;
        Some(is_changed)
    }

    pub(crate) fn replace_kind(&mut self, id: EffectId, kind: EffectKind) -> Option<bool> {
        let instance = self
            .instances
            .iter_mut()
            .find(|instance| instance.id == id)?;
        if instance.kind == kind {
            return Some(false);
        }
        // Ключи принадлежат ручкам прежнего эффекта: у другого таких ручек нет.
        if !instance.kind.is_same_effect(&kind) {
            instance.keyframes = EffectKeyframes::default();
        }
        instance.kind = kind;
        Some(true)
    }

    /// Меняет код эффекта. Ручки, ключи и маски остаются: то, чего в новой версии нет, хранится
    /// и вернётся вместе с прежней. `None` — такого эффекта в стеке нет.
    pub(crate) fn change_code(&mut self, id: EffectId, code: &Arc<Effect>) -> Option<bool> {
        let instance = self.instance_mut(id)?;
        let updated = instance.kind.with_code(code);
        let Some(updated) = updated.filter(|updated| *updated != instance.kind) else {
            return Some(false);
        };
        instance.kind = updated;
        Some(true)
    }

    /// Переводит на код `code` все правки с тем же эффектом. Отвечает, изменилось ли что-то.
    pub(crate) fn update_code(&mut self, code: &Arc<Effect>) -> bool {
        let same = |it: &&EffectInstance| it.kind.catalog_id() == Some(code.id());
        let ids: Vec<_> = self.instances.iter().filter(same).map(|it| it.id).collect();
        let mut is_changed = false;
        for id in ids {
            is_changed |= self.change_code(id, code) == Some(true);
        }
        is_changed
    }

    /// Убирает все эффекты, для которых `is_idle` отвечает «да».
    pub(crate) fn forget(&mut self, is_idle: impl Fn(&EffectInstance) -> bool) {
        self.instances.retain(|effect| !is_idle(effect));
    }

    pub(crate) fn remove(&mut self, id: EffectId) -> Option<EffectInstance> {
        let removed = self.instances.remove(self.position(id)?);
        self.forget_empty_folders();
        Some(removed)
    }

    /// `None` — такой правки нет, `Some(Ok(false))` — она и так стоит на этом месте.
    pub(crate) fn move_to(
        &mut self,
        id: EffectId,
        placement: EffectPlacement,
    ) -> Option<Result<bool, MissingPlace>> {
        let from = self.position(id)?;
        let Seat { index, folder } = match self.seat(placement) {
            Ok(seat) => seat,
            Err(missing) => return Some(Err(missing)),
        };
        // Место среди остальных: сама правка на время переноса из списка уходит.
        let to = if from < index { index - 1 } else { index };
        if from == to && self.instances[from].folder == folder {
            return Some(Ok(false));
        }
        let mut instance = self.instances.remove(from);
        instance.folder = folder;
        self.instances.insert(to, instance);
        self.forget_empty_folders();
        Some(Ok(true))
    }

    /// Создаёт независимую копию эффектов для вставленного клипа.
    ///
    /// Номера правок, папок и масок адресуют конкретный стек. Их нельзя переносить вместе с
    /// копией, иначе одна команда могла бы обратиться сразу к двум клипам.
    /// Тот же стек с номерами копии: что было в `own`, получает номер из `copy`, а остальное — новый.
    pub(crate) fn numbered_as(&self, own: &Self, copy: &Self, ids: &mut IdAllocator) -> Self {
        let mut numbered = self.clone();
        let folders = own.folders.iter().zip(&copy.folders);
        let mut renamed: HashMap<_, _> = folders.map(|(own, copy)| (own.id, copy.id)).collect();
        for folder in &mut numbered.folders {
            folder.id = *renamed
                .entry(folder.id)
                .or_insert_with(|| ids.folder_like(folder.id));
        }
        for instance in &mut numbered.instances {
            let mut pairs = own.instances.iter().zip(&copy.instances);
            let same = pairs.find(|(own, _)| own.id == instance.id);
            (instance.id, instance.masks) = match same {
                Some((own, copy)) => {
                    let masks = instance.masks.numbered_as(&own.masks, &copy.masks, ids);
                    (copy.id, masks)
                }
                None => (
                    ids.effect_like(instance.id),
                    instance.masks.with_fresh_ids(ids),
                ),
            };
            instance.folder = instance.folder.and_then(|id| renamed.get(&id).copied());
        }
        numbered
    }

    pub(crate) fn with_fresh_ids(&self, ids: &mut IdAllocator) -> Self {
        let mut copy = self.clone();
        let mut renamed = HashMap::new();
        for folder in &mut copy.folders {
            let fresh = ids.folder_like(folder.id);
            renamed.insert(folder.id, fresh);
            folder.id = fresh;
        }
        for instance in &mut copy.instances {
            instance.id = ids.effect_like(instance.id);
            instance.masks = instance.masks.with_fresh_ids(ids);
            instance.folder = instance.folder.and_then(|id| renamed.get(&id).copied());
        }
        copy
    }

    pub(crate) fn instance_mut(&mut self, id: EffectId) -> Option<&mut EffectInstance> {
        self.instances.iter_mut().find(|item| item.id == id)
    }

    pub(crate) fn mask_stacks_mut(&mut self) -> impl Iterator<Item = &mut MaskStack> {
        self.instances.iter_mut().map(|item| &mut item.masks)
    }

    /// Правит ключи каждого эффекта: клип изменил свой отрезок или длину.
    pub(crate) fn change_keyframes(&mut self, mut change: impl FnMut(&mut EffectKeyframes)) {
        for instance in &mut self.instances {
            change(&mut instance.keyframes);
        }
    }

    /// Оставляет анимацию отрезка `[start, end]`; его начало станет нулём.
    pub(crate) fn keep_animation(&mut self, start: Time, end: Time) {
        for instance in &mut self.instances {
            instance.keep_animation(start, end);
        }
    }

    /// Клип вырос влево на `amount`: анимация остаётся на своих кадрах.
    pub(crate) fn shift_animation(&mut self, amount: Time) {
        for instance in &mut self.instances {
            instance.keyframes.shift_right(amount);
            instance.follow_start(Time::from_ticks(amount.ticks().saturating_neg()));
        }
    }

    /// Останавливает ключи на том, что видно в момент `at`. Эффект, который движется сам, идёт
    /// дальше с этого места.
    pub(crate) fn freeze_at(&mut self, at: Time) {
        for instance in &mut self.instances {
            instance.follow_start(at);
            let shown: Vec<_> = instance
                .keyframes
                .moving()
                .filter_map(|key| Some((key, instance.value_at(key, at)?)))
                .collect();
            for (key, value) in shown {
                instance.set_constant(key, &value);
            }
            instance.keyframes = EffectKeyframes::default();
        }
    }
}

weighs!(EffectStack {
    heap: [instances, folders],
    lists: [],
    plain: [],
    shared: [],
});
weighs!(EffectFolder {
    heap: [name],
    lists: [],
    plain: [id, enabled, order],
    shared: [],
});
