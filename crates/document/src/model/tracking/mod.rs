//! Отслеженные предметы и привязка к ним.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `path` | Путь предмета по кадрам файла: пропуски, сглаживание |
//! | `repair` | Какой кусок пути пересчитать и как вшить новый |
//! | `fit` | Углы поверхности, поставленные на одном или нескольких кадрах |
//! | `follow` | Что привязанное перенимает у предмета |
//! | `surface` | Поверхность предмета и как на неё ложится привязанное |
//!
//! Путь записан во времени файла и в долях его картинки. Клип с этим файлом можно резать,
//! ускорять и двигать — путь останется верным. Где предмет сейчас в кадре проекта, отвечает
//! [`crate::model::project::ClipSights`]: и плееру, и рамкам на картинке, и экспорту.
mod fit;
mod follow;
mod path;
mod repair;
mod surface;

use crate::file_stamp::ContentMark;
use crate::model::inherit::{Inherit, Way, pick_each};
pub use fit::{FitEdit, FitKey, SurfaceFit};
pub use follow::{Carry, Follow, USUAL_SMOOTHING, WatchedSight, WhenHidden};
pub use path::{MotionPath, PathPoint, Sight, Trust};

pub use repair::{Beginning, Patch, Stretch};
pub use surface::{Corners, SurfaceSight, flattened, projected};

pub(in crate::model) use path::{Absence, NOWHERE};

use crate::model::{
    difference::{Compare, DocumentObject, Property, compares},
    ids::{MediaId, ObjectId},
    mask::MaskVector,
    time::Time,
    wanted::{Picked, Wanted},
};
use std::{collections::BTreeMap, fmt, sync::Arc};

/// Место, размер и поворот. Единицы зависят от того, чьё это положение.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub place: MaskVector,
    pub scale: f32,
    pub rotation: f32,
}

/// Рамка, которой обвели предмет. Единица — ширина картинки, ноль — её середина.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Outline {
    pub center: MaskVector,
    pub size: MaskVector,
    pub rotation: f32,
}

impl Outline {
    pub fn is_sound(&self) -> bool {
        let Self {
            center,
            size,
            rotation,
        } = self;
        let numbers = [center.x, center.y, size.x, size.y, *rotation];
        numbers.iter().all(|number| number.is_finite()) && size.x > 0.0 && size.y > 0.0
    }
}

/// Предмет без номера: его ещё нет в документе.
#[derive(Clone, PartialEq)]
pub struct ObjectSpec {
    pub name: String,
    pub source: MediaId,
    /// Кадр файла, на котором предмет обвели.
    pub drawn_at: Time,
    pub outline: Outline,
    /// Плоская поверхность предмета. Пусто — углов никто не ставил, и это сама рамка.
    pub surface: SurfaceFit,
    pub path: MotionPath,
    /// Кадры файла, которые человек поправил или проверил сам, по порядку. Новый поиск дальше
    /// такого кадра не идёт, и плохим местом он больше не считается.
    pub checked: Vec<Time>,
    /// По какому содержимому файла найден путь. Ставит его документ, когда предмет добавляют и когда ищут заново целиком.
    pub made_from: Option<ContentMark>,
}

/// По этому виду зовут файлы посчитанной физики, которые лежат рядом с проектами: лишнее слово здесь — и у всех людей она посчитается заново.
impl fmt::Debug for ObjectSpec {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            name,
            source,
            drawn_at,
            outline,
            surface,
            path,
            checked,
            // Картинку не меняет: это память о том, по какому видео посчитано.
            made_from: _,
        } = self;
        formatter
            .debug_struct("ObjectSpec")
            .field("name", name)
            .field("source", source)
            .field("drawn_at", drawn_at)
            .field("outline", outline)
            .field("surface", surface)
            .field("path", path)
            .field("checked", checked)
            .finish()
    }
}

compares!(ObjectSpec { name, source, drawn_at, outline, surface, path, checked, made_from; });

impl ObjectSpec {
    /// Углы ставят на показанном кадре, а не между кадрами: повторная правка того же кадра меняет
    /// прежнюю поправку.
    pub(super) fn change_surface(&mut self, edit: FitEdit) {
        match edit {
            FitEdit::Put { at, corners } => {
                self.surface.put(self.path.frame_from(at), corners);
            }
            FitEdit::Remove { at } => self.surface.remove(self.path.frame_from(at)),
            FitEdit::Clear => self.surface = SurfaceFit::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrackedObject {
    id: ObjectId,
    spec: ObjectSpec,
}

impl Compare for TrackedObject {
    const FIELDS: &'static [&'static str] = ObjectSpec::FIELDS;

    fn changed_since(&self, before: &Self) -> Vec<Property> {
        self.spec.changed_since(&before.spec)
    }

    fn take(&mut self, now: &Self, wanted: Wanted<'_>) {
        self.spec.take(&now.spec, wanted);
    }
}

impl TrackedObject {
    pub(super) const fn spec(&self) -> &ObjectSpec {
        &self.spec
    }

    pub const fn id(&self) -> ObjectId {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.spec.name
    }

    pub const fn source(&self) -> MediaId {
        self.spec.source
    }

    pub const fn drawn_at(&self) -> Time {
        self.spec.drawn_at
    }

    pub const fn outline(&self) -> &Outline {
        &self.spec.outline
    }

    pub const fn surface(&self) -> &SurfaceFit {
        &self.spec.surface
    }

    pub fn checked(&self) -> &[Time] {
        &self.spec.checked
    }

    pub const fn path(&self) -> &MotionPath {
        &self.spec.path
    }

    pub const fn made_from(&self) -> Option<ContentMark> {
        self.spec.made_from
    }
}

/// Все предметы проекта. Копия дешёвая: история правок хранит документ целиком.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrackedObjects(Arc<BTreeMap<ObjectId, Arc<TrackedObject>>>);

impl Inherit for TrackedObjects {
    fn inherited(&self, then: &Self, now: &Self, _: Way) -> Self {
        if self.is_same(then) {
            return now.clone();
        }
        Self(Arc::new(pick_each(&self.0, &then.0, &now.0)))
    }
}

impl TrackedObjects {
    /// Одна ли это память: ответ стоит сравнения указателей.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Берёт у `now` выбранное: предметы, каждый целиком.
    pub(crate) fn take(&mut self, now: &Self, picked: Picked<'_>) {
        if !self.is_same(now) {
            let own = Arc::make_mut(&mut self.0);
            picked.whole(own, &now.0, DocumentObject::Tracked);
        }
    }

    /// Байты предметов, которых у `other` нет. Путь предмета общий у всех, кто на него ссылается.
    pub(crate) fn weight_apart(&self, other: &Self) -> usize {
        let own = self.0.iter().filter(|(id, object)| {
            let known = other.0.get(id);
            !known.is_some_and(|known| Arc::ptr_eq(known, object))
        });
        own.map(|(id, object)| {
            let known = other.0.get(id).map(|known| &known.spec.path);
            let path = if known.is_some_and(|known| known.is_same(object.path())) {
                0
            } else {
                size_of_val(object.path().points())
            };
            let spec = &object.spec;
            let lists = size_of_val(&*spec.checked) + spec.name.capacity();
            size_of::<TrackedObject>() + lists + path
        })
        .sum()
    }

    pub fn get(&self, id: ObjectId) -> Option<&Arc<TrackedObject>> {
        self.0.get(&id)
    }

    /// По порядку появления.
    pub fn iter(&self) -> impl Iterator<Item = &TrackedObject> {
        self.0.values().map(Arc::as_ref)
    }

    pub fn of(&self, source: MediaId) -> impl Iterator<Item = &TrackedObject> {
        self.iter().filter(move |object| object.source() == source)
    }

    pub(super) fn put(&mut self, id: ObjectId, spec: ObjectSpec) {
        let object = Arc::new(TrackedObject { id, spec });
        Arc::make_mut(&mut self.0).insert(id, object);
    }

    /// Меняет предмет. `None` — такого нет.
    pub(super) fn change(
        &mut self,
        id: ObjectId,
        change: impl FnOnce(&mut ObjectSpec),
    ) -> Option<()> {
        let object = Arc::make_mut(&mut self.0).get_mut(&id)?;
        change(&mut Arc::make_mut(object).spec);
        Some(())
    }

    pub(super) fn remove(&mut self, id: ObjectId) -> bool {
        self.0.contains_key(&id) && Arc::make_mut(&mut self.0).remove(&id).is_some()
    }
}

#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "это часть тестов"
)]
#[allow(
    clippy::new_without_default,
    reason = "сцена — не значение по умолчанию"
)]
pub mod scene;
#[cfg(test)]
mod tests;
