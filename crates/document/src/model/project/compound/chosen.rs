//! Выбранная часть чужих перемен у составных клипов: сам список, их содержимое и виды.
use super::{
    Compound, Compounds, Look, Montage, SequenceId,
    looks::BaseClips,
    three_way::{clips_of, look_at},
};
use crate::model::{
    difference::{Compare, DocumentObject},
    dispute::LOOKS,
    project::{Place, take_montage},
    shared::Shared,
    wanted::{Basket, TakesOrder, Wanted, take_listed},
};
use std::collections::{BTreeMap, BTreeSet};

impl Compounds {
    /// Переносит выбранное из `now`. Длина и показанное снаружи здесь ещё прежние: их посчитают по содержимому.
    pub(in crate::model::project) fn take(&mut self, now: &Self, basket: &Basket) {
        if self.is_same(now) {
            return;
        }
        let was = self.shelf.clone();
        let sequences: BTreeSet<SequenceId> = was.keys().chain(now.shelf.keys()).copied().collect();
        let mut montages: BTreeMap<SequenceId, Shared<Montage>> = BTreeMap::new();
        for sequence in sequences {
            let is_taken = match sequence {
                SequenceId::Compound(compound) => {
                    let object = DocumentObject::Compound(compound);
                    let picked = basket.at(Place::MAIN);
                    picked.creates(object) || picked.removes(object)
                }
                SequenceId::Root => false,
            };
            let montage = match [was.get(&sequence), now.shelf.get(&sequence)] {
                [Some(own), Some(now)] => {
                    Some(take_montage([own, now], Place::of(sequence), basket))
                }
                [None, Some(now)] => is_taken.then(|| now.clone()),
                [own, _] => own.filter(|_| !is_taken).cloned(),
            };
            montages.extend(montage.map(|montage| (sequence, montage)));
        }
        let list = basket.at(Place::MAIN).listed(
            [&self.list, &now.list],
            Compound::id,
            DocumentObject::Compound,
            TakesOrder::No,
            |own, theirs| {
                let sequence = SequenceId::Compound(own.id);
                let [was, now] = [&was, &now.shelf].map(|shelf| clips_of(shelf.get(&sequence)));
                let base = clips_of(montages.get(&sequence));
                own.with_taken(theirs, [&was, &now, &base], basket)
            },
        );
        self.list = list.into();
        self.shelf = montages.into();
    }
}

impl Compound {
    /// Эта графика с выбранным у `now`. `bases` — содержимое: своё, чужое и то, что вышло.
    fn with_taken(&self, now: &Self, bases: [&BaseClips<'_>; 3], basket: &Basket) -> Self {
        let object = DocumentObject::Compound(self.id);
        let picked = basket.at(Place::MAIN);
        let has = |property| picked.takes(object, property);
        let mut taken = self.clone();
        taken.take(now, Wanted::of(&has));
        let [was, theirs, base] = bases;
        let place = |look: &Look| look_at(self.id, look.id());
        let name = |look| DocumentObject::Look {
            compound: self.id,
            look,
        };
        let is_taken = |look| {
            let (object, picked) = (name(look), basket.at(look_at(self.id, look)));
            picked.creates(object) || picked.removes(object)
        };
        let known = |looks: &[Look], look: &Look| looks.iter().any(|one| one.id() == look.id());
        let mut looks = take_listed(
            [&self.looks, &now.looks],
            Look::id,
            is_taken,
            picked.order_of(object, LOOKS),
            |own, now| own.with_taken(now, bases, (place(own), basket)),
        );
        for look in &mut looks {
            // Вид, который у обоих, уже стоит на новой основе.
            if !known(&self.looks, look) {
                look.rebase([theirs, base]);
            } else if !known(&now.looks, look) {
                look.rebase([was, base]);
            }
        }
        taken.looks = looks;
        taken
    }
}
