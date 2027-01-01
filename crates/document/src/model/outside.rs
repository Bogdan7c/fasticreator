//! Ручки графики, вынесенные наружу: что внутри можно поменять, не заходя туда, и что на них
//! поставила одна копия.
//!
//! Список ручек лежит у самой графики ([`OutsideKnob`]), а значения — у клипа, который её показывает
//! ([`OutsideChoices`]). Хранится только изменённое: нетронутая ручка повторяет содержимое, и правка
//! внутри видна во всех копиях.
use super::{
    ids::IdAllocator,
    ids::{ClipId, MediaId},
    keyframe::{KeyframeError, KeyframeParameter, KnobKeyframes, TrackEdit},
    time::Time,
};
use crate::model::inherit::{Inherit, Way, pick_each};
use crate::model::weight::weighs;
use effect_catalog::KnobValues;
use property::{Id, Knob, KnobValue};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

/// Что именно вынесено у клипа внутри.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum OutsideWhat {
    /// Текст титра.
    Words,
    /// Картинка: другой файл на том же месте.
    Picture,
    /// Любая ручка. Если это вынесенная ручка вложенной графики, то и значения у неё любые.
    Knob(KeyframeParameter),
}

/// Место внутри графики, куда ложится значение.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Socket {
    pub clip: ClipId,
    pub what: OutsideWhat,
}

/// Ручка в списке графики.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutsideKnob {
    pub id: Id,
    /// Имя, которое дал человек. `None` — имя подбирает редактор.
    pub name: Option<String>,
    /// Клип внутри могли разрезать: тогда здесь все его куски.
    pub sockets: Vec<Socket>,
    /// Тексты выносятся сами. Убранный остаётся в списке спрятанным, иначе вернулся бы снова.
    pub is_shown: bool,
}

impl OutsideKnob {
    pub fn new(id: Id, socket: Socket) -> Self {
        Self {
            id,
            name: None,
            sockets: vec![socket],
            is_shown: true,
        }
    }

    /// Рядом с клипом появилась его копия, и ручка управляет теперь обоими. `in_copy` находит у копии
    /// то же место.
    pub(in crate::model) fn share_with_copy(
        &mut self,
        in_copy: &impl Fn(Socket) -> Option<Socket>,
    ) {
        let copies: Vec<_> = self.sockets.iter().copied().filter_map(in_copy).collect();
        self.sockets.extend(copies);
    }

    /// Содержимое скопировано целиком: ручка управляет только копией. `false` — управлять нечем.
    pub(in crate::model) fn move_to_copy(
        &mut self,
        in_copy: &impl Fn(Socket) -> Option<Socket>,
    ) -> bool {
        self.sockets = self.sockets.iter().copied().filter_map(in_copy).collect();
        !self.sockets.is_empty()
    }
}

/// Чем бывает занята вынесенная ручка.
#[derive(Debug, Clone, PartialEq)]
pub enum OutsideValue {
    Words(String),
    Picture(MediaId),
    Knob(KnobValue),
}

/// Ручка, какой её видит копия.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceKnob {
    pub id: Id,
    pub name: String,
    /// Что стоит внутри: к этому возвращает сброс.
    pub home: OutsideValue,
    /// Описание с пределами. `None` — это текст или картинка.
    pub knob: Option<Knob>,
}

/// Все ручки, которые графика показывает снаружи, по порядку.
pub type Face = Arc<[FaceKnob]>;

/// Постоянное имя новой ручки. Копии графики помнят по нему свои значения, поэтому второй раз его не выдают.
pub(in crate::model) fn fresh_id(socket: Socket, ids: &mut IdAllocator) -> Option<Id> {
    let sort = match socket.what {
        OutsideWhat::Words => WORDS,
        OutsideWhat::Picture => "picture",
        OutsideWhat::Knob(_) => "knob",
    };
    ids.name(&format!("{sort}-{}", socket.clip.value()))
}

/// Имя текста, который графика показала сама. Счётчик проекта ему не нужен: текст у клипа один, и под этим именем всегда
/// он же.
pub(in crate::model) fn own_words_id(clip: ClipId, list: &[OutsideKnob]) -> Option<Id> {
    let clip = clip.value();
    let free = (1..).find_map(|number| {
        let id = Id::new(&format!("{WORDS}-{clip}-{number}"));
        // Имя, которое не складывается, не сложится и дальше.
        let is_taken = list.iter().any(|knob| Some(knob.id) == id);
        (!is_taken).then_some(id)
    });
    free.flatten()
}

/// Начало имени вынесенного текста.
const WORDS: &str = "words";

/// Что поменяла у себя одна копия графики.
#[derive(Debug, Clone, Default)]
pub struct OutsideChoices {
    words: BTreeMap<Id, String>,
    pictures: BTreeMap<Id, MediaId>,
    values: KnobValues,
    keyframes: KnobKeyframes,
    /// Ручки самой графики, какими их нашёл проект. Не часть документа: в файл не идёт и при
    /// сравнении не считается.
    face: Option<Face>,
}

essence::essence! {
    struct OutsideChoices { words, pictures, values, keyframes }
    apart {
        face: "следует из содержимого графики",
    }
}

impl PartialEq for OutsideChoices {
    fn eq(&self, other: &Self) -> bool {
        self.words == other.words
            && self.pictures == other.pictures
            && self.values == other.values
            && self.keyframes == other.keyframes
    }
}

impl Inherit for OutsideChoices {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        Self {
            words: pick_each(&self.words, &then.words, &now.words),
            pictures: pick_each(&self.pictures, &then.pictures, &now.pictures),
            values: pick_each(&self.values, &then.values, &now.values),
            keyframes: self
                .keyframes
                .inherited(&then.keyframes, &now.keyframes, way),
            face: now.face.clone(),
        }
    }
}

impl OutsideChoices {
    pub fn restored(
        words: BTreeMap<Id, String>,
        pictures: BTreeMap<Id, MediaId>,
        values: KnobValues,
        keyframes: KnobKeyframes,
    ) -> Self {
        Self {
            words,
            pictures,
            values,
            keyframes,
            face: None,
        }
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub const fn words(&self) -> &BTreeMap<Id, String> {
        &self.words
    }

    pub const fn pictures(&self) -> &BTreeMap<Id, MediaId> {
        &self.pictures
    }

    pub const fn values(&self) -> &KnobValues {
        &self.values
    }

    pub const fn keyframes(&self) -> &KnobKeyframes {
        &self.keyframes
    }

    pub(crate) const fn keyframes_mut(&mut self) -> &mut KnobKeyframes {
        &mut self.keyframes
    }

    pub fn face(&self) -> &[FaceKnob] {
        self.face.as_deref().unwrap_or_default()
    }

    /// Знает ли копия эти ручки и не помнит ли лишнего. `known` — весь список графики, со спрятанным.
    pub(in crate::model) fn is_up_to_date(&self, face: &Face, known: &HashSet<Id>) -> bool {
        let is_same = self.face.as_ref().is_some_and(|own| Arc::ptr_eq(own, face));
        is_same && self.touched().all(|id| known.contains(&id))
    }

    pub(in crate::model) fn show_face(&mut self, face: Face, known: &HashSet<Id>) {
        self.face = Some(face);
        self.words.retain(|id, _| known.contains(id));
        self.pictures.retain(|id, _| known.contains(id));
        self.values.retain(|id, _| known.contains(id));
        self.keyframes.retain(|id| known.contains(&id));
    }

    /// Всё, чего копия касалась.
    fn touched(&self) -> impl Iterator<Item = Id> {
        let constants = self.words.keys().chain(self.pictures.keys());
        let constants = constants.chain(self.values.keys()).copied();
        constants.chain(self.keyframes.moving())
    }

    pub fn find(&self, id: Id) -> Option<&FaceKnob> {
        self.face().iter().find(|known| known.id == id)
    }

    /// Описание ручки: пределы и ход. `None` — такой нет, или это текст.
    pub fn knob(&self, id: Id) -> Option<&Knob> {
        self.find(id)?.knob.as_ref()
    }

    /// Отличается ли ручка в этой копии от самой графики.
    pub fn is_changed(&self, id: Id) -> bool {
        self.touched().any(|touched| touched == id)
    }

    /// Сколько ручек копия поменяла. Ручка, которой у графики больше нет, не в счёт.
    pub fn changed(&self) -> usize {
        let face = self.face().iter();
        face.filter(|known| self.is_changed(known.id)).count()
    }

    /// Движется ли хоть одна ручка: тогда содержимое у копии каждый кадр своё.
    pub fn moves(&self) -> bool {
        let mut moving = self.keyframes.moving();
        moving.any(|id| self.knob(id).is_some())
    }

    /// Своё значение ручки без ключей и связей.
    pub fn constant(&self, id: Id) -> Option<KnobValue> {
        if let Some(own) = self.values.get(&id) {
            return Some(own.clone());
        }
        match &self.find(id)?.home {
            OutsideValue::Knob(home) => Some(home.clone()),
            OutsideValue::Words(_) | OutsideValue::Picture(_) => None,
        }
    }

    /// Значение ручки в момент `at` от начала клипа. `None` — такой ручки нет, или это текст.
    pub fn value_at(&self, id: Id, at: Time) -> Option<KnobValue> {
        let (own, knob) = (self.constant(id)?, self.knob(id)?);
        Some(self.keyframes.settle(id, knob, &own, at))
    }

    /// Текст ручки: свой или тот, что внутри.
    pub fn words_of(&self, id: Id) -> Option<&str> {
        if let Some(own) = self.words.get(&id) {
            return Some(own);
        }
        match &self.find(id)?.home {
            OutsideValue::Words(home) => Some(home),
            OutsideValue::Picture(_) | OutsideValue::Knob(_) => None,
        }
    }

    /// Первый по порядку текст, который копия поменяла.
    pub fn own_words(&self) -> Option<&str> {
        let mut face = self.face().iter();
        let own = face.find_map(|known| self.words.get(&known.id));
        own.map(String::as_str)
    }

    /// Картинка ручки: своя или та, что внутри.
    pub fn picture_of(&self, id: Id) -> Option<MediaId> {
        if let Some(own) = self.pictures.get(&id) {
            return Some(*own);
        }
        match &self.find(id)?.home {
            OutsideValue::Picture(home) => Some(*home),
            OutsideValue::Words(_) | OutsideValue::Knob(_) => None,
        }
    }

    /// Все замены в момент `at` от начала клипа. Нетронутого здесь нет: оно и так стоит внутри.
    pub fn changes_at(&self, at: Time) -> Vec<(Id, OutsideValue)> {
        let changed = self
            .face()
            .iter()
            .filter(|known| self.is_changed(known.id))
            .filter_map(|known| {
                let id = known.id;
                let value = match known.home {
                    OutsideValue::Words(_) => OutsideValue::Words(self.words_of(id)?.to_owned()),
                    OutsideValue::Picture(_) => OutsideValue::Picture(self.picture_of(id)?),
                    OutsideValue::Knob(_) => OutsideValue::Knob(self.value_at(id, at)?),
                };
                Some((id, value))
            });
        changed.collect()
    }

    /// Ставит значение. То, что и так стоит внутри, заменой не считается. Чужое ручке не достаётся.
    pub(crate) fn put(&mut self, id: Id, value: OutsideValue) {
        let Some(known) = self.find(id) else {
            return;
        };
        let is_home = known.home == value;
        match (&known.home, value) {
            (OutsideValue::Words(_), OutsideValue::Words(words)) => {
                self.words.remove(&id);
                if !is_home {
                    self.words.insert(id, words);
                }
            }
            (OutsideValue::Picture(_), OutsideValue::Picture(media)) => {
                self.pictures.remove(&id);
                if !is_home {
                    self.pictures.insert(id, media);
                }
            }
            (OutsideValue::Knob(_), OutsideValue::Knob(value)) => {
                let accepted = known.knob.as_ref().and_then(|knob| knob.accepted(&value));
                let Some(value) = accepted else {
                    return;
                };
                self.values.remove(&id);
                if !is_home {
                    self.values.insert(id, value);
                }
            }
            _ => {}
        }
    }

    /// Возвращает ручку к тому, что стоит внутри, вместе с ключами и связью.
    pub(crate) fn reset(&mut self, id: Id) -> Result<(), KeyframeError> {
        self.words.remove(&id);
        self.pictures.remove(&id);
        self.values.remove(&id);
        self.keyframes.set_lead(id, None);
        if self.keyframes.track(id).is_some() {
            let knob = self.knob(id).cloned();
            self.keyframes
                .change_knob(id, knob.as_ref(), TrackEdit::Clear)?;
        }
        Ok(())
    }

    pub(crate) fn reset_all(&mut self) {
        let face = self.face.take();
        *self = Self {
            face,
            ..Self::default()
        };
    }

    pub(crate) fn upsert_key(
        &mut self,
        id: Id,
        at: Time,
        value: &KnobValue,
    ) -> Result<(), KeyframeError> {
        let knob = self.knob(id).cloned();
        let knob = knob.ok_or(KeyframeError::ParameterNotAnimated)?;
        self.keyframes.upsert_knob(&knob, at, value)
    }

    pub(crate) fn change_track(&mut self, id: Id, edit: TrackEdit) -> Result<(), KeyframeError> {
        let knob = self.knob(id).cloned();
        self.keyframes.change_knob(id, knob.as_ref(), edit)
    }

    /// Останавливает анимацию на том, что видно в момент `at`.
    pub(crate) fn freeze_at(&mut self, at: Time) {
        let moving: Vec<Id> = self.keyframes.moving().collect();
        for id in moving {
            if let Some(value) = self.value_at(id, at) {
                self.put(id, OutsideValue::Knob(value));
            }
        }
        self.keyframes = KnobKeyframes::default();
    }
}

weighs!(OutsideChoices {
    heap: [words, values, keyframes],
    lists: [pictures],
    plain: [],
    shared: [face],
});
weighs!(OutsideKnob {
    heap: [name],
    lists: [sockets],
    plain: [id, is_shown],
    shared: [],
});
