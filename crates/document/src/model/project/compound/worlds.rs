//! Правка содержимого, у которого есть виды.
//!
//! Правка ручек остаётся в открытом виде. Правка состава — разрезать, сдвинуть, добавить — делается в каждом
//! виде одинаково: только так половинки разрезанного клипа сохраняют и общие ключи, и свои у каждого вида.
use super::{Look, Project};
use property::Id;

impl Project {
    fn open_compound_looks(&self) -> Vec<Id> {
        let looks = self.looks_of(self.open_sequence());
        looks.iter().map(Look::id).collect()
    }

    /// Выполняет правку так, как её видит человек: в открытом виде. `did_change` говорит, было ли что
    /// запоминать. При отказе документ остаётся прежним.
    pub(crate) fn edit_seen<T, E>(
        &mut self,
        run: impl Fn(&mut Self) -> Result<T, E>,
        did_change: impl Fn(&T) -> bool,
    ) -> Result<T, E> {
        if self.standing.is_one_look || !self.has_looks() {
            return run(self);
        }
        let before = self.clone();
        let worn = before.worn_look().map(Look::id);
        let mut seen = before.alone_in(worn);
        seen.ids.watch_twins();
        let told = run(&mut seen)?;
        if !did_change(&told) {
            return Ok(told);
        }
        if seen.is_built_like(&before.alone_in(worn)) {
            match worn {
                Some(look) => {
                    // Всё, кроме содержимого, взято из правки, а отличия ложатся в вид.
                    *self = seen.clone();
                    self.montage.tracks.clone_from(&before.montage.tracks);
                    self.keep_look(look, &seen);
                }
                None => {
                    *self = seen;
                    self.pass_to_looks(&before);
                }
            }
            self.standing.place.look = worn;
            self.standing.is_one_look = false;
            self.ids.forget_twins();
            return Ok(told);
        }
        self.rebuild(&before, worn, told, seen, run)
    }

    /// Правка основы, какой бы вид ни был открыт: остальные виды берут из неё всё, чего не меняли у себя.
    pub(crate) fn edit_base<T, E>(
        &mut self,
        run: impl Fn(&mut Self) -> Result<T, E>,
        did_change: impl Fn(&T) -> bool,
    ) -> Result<T, E> {
        let worn = self.standing.place.look.take();
        let told = self.edit_seen(run, did_change);
        self.standing.place.look = worn;
        told
    }

    /// Есть ли виды хоть у одной графики: закрытую правят и снаружи.
    fn has_looks(&self) -> bool {
        self.compounds().iter().any(|entry| entry.looks().len() > 1)
    }

    /// Копия, в которой правят один вид.
    fn alone_in(&self, look: Option<Id>) -> Self {
        let mut alone = look.map_or_else(|| self.clone(), |look| self.dressed_in(look));
        alone.standing.place.look = None;
        alone.standing.is_one_look = true;
        alone
    }

    /// Правка состава: своя основа и каждый вид проходят её отдельно, основа первой. Номера нового у них общие: копию
    /// общего эффекта зовут одинаково везде, а у того, что есть только в одном виде, номер свой.
    fn rebuild<T, E>(
        &mut self,
        before: &Self,
        worn: Option<Id>,
        told: T,
        seen: Self,
        run: impl Fn(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let (told, base) = if worn.is_some() {
            let mut base = before.alone_in(None);
            base.ids.watch_twins();
            (run(&mut base)?, base)
        } else {
            (told, seen)
        };
        *self = base;
        for look in before.open_compound_looks().into_iter().skip(1) {
            let mut world = before.alone_in(Some(look));
            world.ids = self.ids.clone();
            world.ids.start_over();
            // Чужому виду правка может и не подойти: тогда он просто следует за основой.
            if run(&mut world).is_err() {
                continue;
            }
            world.number_like(self);
            if world.is_built_like(self) {
                self.keep_look(look, &world);
            }
            self.ids = world.ids;
        }
        self.ids.forget_twins();
        self.pass_to_looks(before);
        self.standing.place.look = worn;
        self.standing.is_one_look = false;
        Ok(told)
    }

    /// Даёт клипам номера, под которыми те же клипы стоят в `base`: из-за своих эффектов вид мог поставить новые клипы в
    /// другом порядке.
    fn number_like(&mut self, base: &Self) {
        let pairs = self.tracks().iter().zip(base.tracks());
        let pairs = pairs.flat_map(|(own, base)| own.clips.iter().zip(&base.clips));
        let renamed: Vec<_> = pairs
            .filter(|(own, base)| own.id != base.id)
            .map(|(own, base)| {
                let mut copy = own.clone();
                copy.id = base.id;
                (own.clone(), copy)
            })
            .collect();
        if renamed.is_empty() {
            return;
        }
        let new_id = |id| {
            let mut renamed = renamed.iter();
            renamed.find_map(|(own, copy)| (own.id == id).then_some(copy.id))
        };
        for (own, base) in self.tracks_mut().iter_mut().zip(base.tracks()) {
            own.id = base.id;
        }
        for clip in self
            .tracks_mut()
            .iter_mut()
            .flat_map(|track| &mut track.clips)
        {
            clip.id = new_id(clip.id).unwrap_or(clip.id);
            clip.move_leads(&renamed);
            clip.move_parents(new_id);
            clip.move_matte(new_id);
            clip.move_beside(new_id);
        }
        // Номера переходов и связей тоже свои, а показывают они одно и то же.
        self.montage.transitions = base.montage.transitions.clone();
        self.montage.markers = base.montage.markers.clone();
        for (own, base) in self.tracks_mut().iter_mut().zip(base.tracks()) {
            for (own, base) in own.clips.iter_mut().zip(&base.clips) {
                own.link = base.link;
            }
        }
    }
}
