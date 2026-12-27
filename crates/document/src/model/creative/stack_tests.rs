//! Порядок правок и папки: папка всегда цела, а переносы попадают туда, куда названо.
use super::{EffectPlacement as Place, *};
use crate::model::{
    effect_name::EffectName,
    effects::BuiltInEffect,
    ids::{EffectId, FolderId, IdAllocator},
};

struct Scene {
    ids: IdAllocator,
    stack: EffectStack,
}

fn name() -> EffectName {
    EffectName::new("Folder").unwrap()
}

impl Scene {
    fn new() -> Self {
        Self {
            ids: IdAllocator::default(),
            stack: EffectStack::default(),
        }
    }

    fn add(&mut self, place: Place) -> EffectId {
        let id = self.ids.effect();
        let kind = EffectKind::from(BuiltInEffect::Tint);
        self.stack.place(id, kind, place).unwrap();
        id
    }

    fn wrap(&mut self, effect: EffectId) -> FolderId {
        let folder = self.ids.folder();
        assert!(self.stack.wrap(effect, folder, name()));
        folder
    }

    /// Номера правок по порядку, у лежащих в папке — вместе с ней.
    fn order(&self) -> Vec<(EffectId, Option<FolderId>)> {
        let instances = self.stack.instances().iter();
        instances.map(|it| (it.id(), it.folder())).collect()
    }

    fn is_sound(&self) -> bool {
        let instances = self.stack.instances().to_vec();
        EffectStack::restored(instances, self.stack.folders().to_vec()).is_some()
    }
}

#[test]
fn moving_an_effect_keeps_its_identity_and_all_other_instances() {
    let mut scene = Scene::new();
    let [first, second, third] = [Place::Last; 3].map(|place| scene.add(place));
    let moved = scene.stack.move_to(third, Place::Before(first));
    assert_eq!(moved, Some(Ok(true)));
    let order: Vec<_> = scene.order().into_iter().map(|(id, _)| id).collect();
    assert_eq!(order, [third, first, second]);
    // Место рядом с самим собой — то же самое место: правкой это не считается.
    for (id, place) in [
        (first, Place::Before(second)),
        (first, Place::Before(first)),
        (second, Place::Last),
    ] {
        assert_eq!(scene.stack.move_to(id, place), Some(Ok(false)));
    }
}

#[test]
fn effects_go_in_and_out_of_a_folder() {
    let mut scene = Scene::new();
    let [a, b, c] = [Place::Last; 3].map(|place| scene.add(place));
    let folder = scene.wrap(b);
    let inside = Some(folder);
    assert_eq!(scene.order(), [(a, None), (b, inside), (c, None)]);

    scene.stack.move_to(a, Place::LastIn(folder));
    assert_eq!(scene.order(), [(b, inside), (a, inside), (c, None)]);
    scene.stack.move_to(c, Place::Before(a));
    assert_eq!(scene.order(), [(b, inside), (c, inside), (a, inside)]);
    // То же место в списке, но уже снаружи: это правка.
    assert_eq!(scene.stack.move_to(a, Place::Last), Some(Ok(true)));
    assert_eq!(scene.order(), [(b, inside), (c, inside), (a, None)]);

    // С последней правкой уходит и папка.
    scene.stack.move_to(b, Place::First);
    scene.stack.remove(c);
    assert_eq!(scene.order(), [(b, None), (a, None)]);
    assert_eq!(scene.stack.folders(), []);
    let gone = scene.stack.move_to(a, Place::LastIn(folder));
    assert_eq!(gone, Some(Err(MissingPlace::Folder(folder))));
}

#[test]
fn a_folder_moves_whole_and_never_lands_inside_another() {
    let mut scene = Scene::new();
    let [a, b, c, d] = [Place::Last; 4].map(|place| scene.add(place));
    let first = scene.wrap(a);
    scene.stack.move_to(b, Place::LastIn(first));
    let second = scene.wrap(c);
    scene.stack.move_to(d, Place::LastIn(second));

    let edit = FolderEdit::Move(Place::Before(d));
    assert_eq!(scene.stack.edit_folder(first, edit), Some(Ok(false)));
    let edit = FolderEdit::Move(Place::Before(b));
    assert_eq!(scene.stack.edit_folder(second, edit), Some(Ok(true)));
    let ids: Vec<_> = scene.order().into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, [c, d, a, b]);
    assert!(scene.is_sound());

    let removed = scene.stack.edit_folder(second, FolderEdit::Remove);
    assert_eq!(removed, Some(Ok(true)));
    scene.stack.edit_folder(first, FolderEdit::Dissolve);
    assert_eq!(scene.order(), [(a, None), (b, None)]);
    assert_eq!(scene.stack.folders(), []);
}

#[test]
fn steps_walk_through_folders_one_place_at_a_time() {
    let mut scene = Scene::new();
    let [a, b, c, d] = [Place::Last; 4].map(|place| scene.add(place));
    let folder = scene.wrap(b);
    scene.stack.move_to(c, Place::LastIn(folder));
    let start = scene.order();
    // Снаружи — внутрь папки, по ней и наружу с другой стороны.
    let mut steps = 0;
    while let Some(place) = scene.stack.later(a) {
        assert_eq!(scene.stack.move_to(a, place), Some(Ok(true)));
        assert!(scene.is_sound());
        steps += 1;
    }
    assert_eq!(steps, 5);
    assert_eq!(scene.order().last(), Some(&(a, None)));
    // Обратно — теми же шагами.
    while let Some(place) = scene.stack.earlier(a) {
        assert_eq!(scene.stack.move_to(a, place), Some(Ok(true)));
        steps -= 1;
    }
    assert_eq!(steps, 0);
    assert_eq!(scene.order(), start);
    assert_eq!(scene.stack.after(d), Some(Place::Last));
}

#[test]
fn a_switched_off_folder_silences_everything_inside() {
    let mut scene = Scene::new();
    let [a, b, c] = [Place::Last; 3].map(|place| scene.add(place));
    let folder = scene.wrap(a);
    scene.stack.move_to(b, Place::LastIn(folder));
    let working = |stack: &EffectStack| stack.working().len();
    assert_eq!(working(&scene.stack), 3);
    let side_by_side = FolderEdit::Order(FolderOrder::SideBySide);
    scene.stack.edit_folder(folder, side_by_side);
    let parts = scene.stack.working();
    let [StackPart::SideBySide(together), StackPart::Single(last)] = parts.as_slice() else {
        panic!("{parts:?}");
    };
    assert_eq!(together.len(), 2);
    assert_eq!(last.id(), c);
    let off = FolderEdit::Switch { enabled: false };
    scene.stack.edit_folder(folder, off);
    assert_eq!(working(&scene.stack), 1);
}

#[test]
fn a_copy_gets_folders_of_its_own() {
    let mut scene = Scene::new();
    let effect = scene.add(Place::Last);
    let folder = scene.wrap(effect);
    let copy = scene.stack.with_fresh_ids(&mut scene.ids);
    assert_ne!(copy.folders()[0].id, folder);
    assert_eq!(copy.instances()[0].folder(), Some(copy.folders()[0].id));
}

/// Сотни случайных переносов: папка не рвётся и не теряет правок.
#[test]
fn no_sequence_of_moves_tears_a_folder() {
    let mut scene = Scene::new();
    let effects = [Place::Last; 6].map(|place| scene.add(place));
    // Простой счётчик вместо случайности: проверка каждый раз одна и та же.
    let mut seed = 7_usize;
    let mut pick = |count: usize| {
        seed = (seed * 1_103 + 12_345) % 65_537;
        seed % count
    };
    for _ in 0..600 {
        let effect = effects[pick(6)];
        let other = effects[pick(6)];
        let folder = scene.stack.instance(other).unwrap().folder();
        let place = match (pick(5), folder) {
            (0, Some(folder)) => Place::BeforeFolder(folder),
            (1 | 2, Some(folder)) => Place::LastIn(folder),
            (3, _) => Place::Last,
            _ => Place::Before(other),
        };
        match (pick(4), folder) {
            (0, Some(folder)) => {
                let moved = scene.stack.edit_folder(folder, FolderEdit::Move(place));
                assert!(matches!(moved, Some(Ok(_))));
            }
            (1, None) => {
                scene.wrap(other);
            }
            _ => assert!(matches!(scene.stack.move_to(effect, place), Some(Ok(_)))),
        }
        assert!(scene.is_sound(), "{:?}", scene.order());
        assert_eq!(scene.stack.instances().len(), 6);
    }
}
