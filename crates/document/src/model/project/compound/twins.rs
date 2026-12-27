//! Составные клипы документа, который переходит из одного вида в другой: из хранимого под звук и обратно.
use super::{Compound, Compounds};
use crate::model::project::under_sound::take_montage;

impl Compounds {
    /// То же, что [`Project::take_untouched`](super::Project), для закрытых монтажей и видов графики.
    pub(in crate::model::project) fn take_untouched(&mut self, (was, wanted): (&Self, &Self)) {
        if self.shelf.is_same(&was.shelf) {
            self.shelf = wanted.shelf.clone();
        } else if !was.shelf.is_same(&wanted.shelf) {
            for (sequence, montage) in self.shelf.iter_mut() {
                let known = was.shelf.get(sequence).zip(wanted.shelf.get(sequence));
                if let Some(known) = known {
                    take_montage(montage, known);
                }
            }
        }
        if self.list.is_same(&was.list) {
            self.list = wanted.list.clone();
        } else if !was.list.is_same(&wanted.list) {
            take_looks(&mut self.list, (&was.list, &wanted.list));
        }
        // Чего в списке нет или что с тех пор изменилось, найдут заново.
        self.faces = wanted.faces.clone();
    }
}

fn take_looks(own: &mut [Compound], (was, wanted): (&[Compound], &[Compound])) {
    for entry in own {
        let known = |list: &[Compound]| list.iter().position(|one| one.id == entry.id);
        let places = known(was).zip(known(wanted));
        let Some((was, wanted)) = places.map(|(was_at, at)| (&was[was_at], &wanted[at])) else {
            continue;
        };
        for look in &mut entry.looks {
            let known = was.own_look(look.id()).zip(wanted.own_look(look.id()));
            if let Some(known) = known {
                look.take_untouched(known);
            }
        }
    }
}
