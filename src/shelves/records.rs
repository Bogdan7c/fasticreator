//! Полки-списки: наборы настроек, плавности и стили лежат каждая одним файлом JSON рядом с настройками.
//!
//! Правят такой файл по одной записи. Остальные остаются в нём слово в слово, даже если их сделала более новая программа и полей в них
//! больше, чем знает эта. Запись, которую заменили, уходит целиком, вместе с такими полями: человек заменил вещь, а не часть её.
//!
//! Правят только то, что разобрали до последней записи. Файл любой другой формы — испорченный, и к нему не прикасаются.
use super::order::NotDone;
use crate::{
    curve_shelf, effect_presets,
    personal_file::{IfTaken, NAMESAKES},
    title_styles,
};
use document::file_stamp::FileStamp;
use protocol::{ShelfItem, ShelfName};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

/// Как полка записана в своём файле.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    shelf: ShelfName,
    file: &'static str,
    /// Поле, под которым лежат записи.
    field: &'static str,
}

/// Прочитанная полка.
pub(super) enum Records {
    Presets(effect_presets::EffectPresets),
    Curves(std::sync::Arc<[curve_shelf::SavedCurve]>),
    Styles(title_styles::TitleStyles),
}

impl Layout {
    pub const ALL: [Self; 3] = [
        Self {
            shelf: ShelfName::EffectPresets,
            file: "effect-presets.json",
            field: "effects",
        },
        Self {
            shelf: ShelfName::Curves,
            file: "curves.json",
            field: "curves",
        },
        Self {
            shelf: ShelfName::TitleStyles,
            file: "title-styles.json",
            field: "styles",
        },
    ];

    pub fn of(shelf: ShelfName) -> Option<Self> {
        Self::ALL.into_iter().find(|own| own.shelf == shelf)
    }

    pub const fn shelf(self) -> ShelfName {
        self.shelf
    }

    pub const fn file(self) -> &'static str {
        self.file
    }

    /// Свой список есть у каждого эффекта, а не один на всю полку.
    fn is_by_effect(self) -> bool {
        self.shelf == ShelfName::EffectPresets
    }

    /// Файл, в котором ещё ничего нет.
    pub fn empty(self) -> Value {
        let nothing = if self.is_by_effect() {
            json!({})
        } else {
            json!([])
        };
        json!({ self.field: nothing })
    }

    /// Разбирает файл. Одно имя дважды написала рука или слияние копий: показывают первую запись, а вторая ждёт в файле.
    pub fn parse(self, file: &Value) -> Result<Records, String> {
        self.check_shape(file)?;
        // Негодной не должна быть ни одна запись, в том числе та, которую не показывают.
        let all = self.decode(file)?;
        match self.without_namesakes(file) {
            None => Ok(all),
            Some(shown) => self.decode(&shown),
        }
    }

    fn decode(self, file: &Value) -> Result<Records, String> {
        Ok(match self.shelf {
            ShelfName::EffectPresets => Records::Presets(effect_presets::parse(file)?),
            ShelfName::Curves => Records::Curves(curve_shelf::parse(file)?),
            _ => Records::Styles(title_styles::parse(file)?),
        })
    }

    /// Правка обращается к полям по именам, а разбор структур принимает и списки вместо них. Поэтому форму сверяют отдельно: словарь, в
    /// нём нужное поле, а в списках — словари с именами.
    fn check_shape(self, file: &Value) -> Result<(), String> {
        let field = self.field;
        let fields = file.as_object().ok_or("the file is not an object")?;
        let records = fields.get(field).ok_or(format!("there is no `{field}`"))?;
        let lists: Vec<&Value> = match self.is_by_effect() {
            true => {
                let effects = records.as_object();
                let effects = effects.ok_or(format!("`{field}` is not an object"))?;
                effects.values().collect()
            }
            false => vec![records],
        };
        for list in lists {
            let list = list.as_array().ok_or(format!("`{field}` is not a list"))?;
            // У словаря имя спрашивают по ключу, а всё прочее здесь имени не имеет.
            if list.iter().any(|record| name_in(record).is_none()) {
                return Err(format!("something in `{field}` has no name"));
            }
        }
        Ok(())
    }

    /// То же, но от каждого имени осталась первая запись. `None` — двойников нет.
    fn without_namesakes(self, file: &Value) -> Option<Value> {
        let mut shown = file.clone();
        let mut has_namesakes = false;
        let field = &mut shown[self.field];
        let lists: Vec<&mut Value> = match field {
            Value::Object(effects) => effects.values_mut().collect(),
            list => vec![list],
        };
        for list in lists.into_iter().filter_map(Value::as_array_mut) {
            let mut known = BTreeSet::new();
            let before = list.len();
            list.retain(|record| name_in(record).is_some_and(|name| known.insert(name.to_owned())));
            has_namesakes |= list.len() != before;
        }
        has_namesakes.then_some(shown)
    }

    /// Все записи по именам.
    pub fn items(self, file: &Value) -> BTreeMap<ShelfItem, &Value> {
        let field = &file[self.field];
        let lists: Vec<(Option<&String>, &Value)> = match field.as_object() {
            Some(effects) if self.is_by_effect() => effects
                .iter()
                .map(|(effect, list)| (Some(effect), list))
                .collect(),
            _ => vec![(None, field)],
        };
        let mut items = BTreeMap::new();
        for (effect, list) in lists {
            // Файл уже разобран, поэтому имя у каждой записи есть.
            for record in list.as_array().into_iter().flatten() {
                let Some(name) = name_in(record) else {
                    continue;
                };
                let item = ShelfItem {
                    effect: effect.cloned(),
                    name: name.to_owned(),
                };
                // Одно имя дважды написала рука: действует первая запись, как и у окна.
                items.entry(item).or_insert(record);
            }
        }
        items
    }

    /// Список, в котором лежит эта вещь; нет его — заводит.
    fn list<'a>(
        self,
        file: &'a mut Value,
        item: &ShelfItem,
    ) -> Result<&'a mut Vec<Value>, NotDone> {
        let field = &mut file[self.field];
        let list = match (&item.effect, self.is_by_effect()) {
            (Some(effect), true) => field
                .as_object_mut()
                .map(|effects| effects.entry(effect.as_str()).or_insert_with(|| json!([]))),
            (None, false) => Some(field),
            _ => None,
        };
        list.and_then(Value::as_array_mut).ok_or(NotDone::BadName)
    }

    /// Убирает списки, в которых ничего не осталось.
    fn tidy(self, file: &mut Value) {
        if let Some(effects) = file[self.field].as_object_mut() {
            effects.retain(|_, list| list.as_array().is_none_or(|list| !list.is_empty()));
        }
    }
}

/// Правка одной записи.
#[derive(Debug, Clone)]
pub(super) enum Edit {
    Put {
        item: ShelfItem,
        record: Value,
        if_taken: IfTaken,
    },
    Rename {
        item: ShelfItem,
        to: String,
        if_taken: IfTaken,
    },
    Remove {
        item: ShelfItem,
    },
}

/// Правка легла.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Edited {
    /// Под каким именем вещь лежит теперь или лежала, если её убрали.
    pub item: ShelfItem,
    pub is_changed: bool,
}

impl Edit {
    /// Вещи, которых правка касается: их и сверяют с версией просящего.
    pub fn about(&self) -> Vec<ShelfItem> {
        match self {
            Self::Put { item, .. } | Self::Remove { item } => vec![item.clone()],
            Self::Rename { item, to, .. } => {
                let to = ShelfItem {
                    name: to.clone(),
                    ..item.clone()
                };
                vec![item.clone(), to]
            }
        }
    }

    /// Правит содержимое файла. Отказ оставляет его прежним на диске: до записи дело не доходит.
    pub fn apply(&self, layout: Layout, file: &mut Value) -> Result<Edited, NotDone> {
        match self {
            Self::Put {
                item,
                record,
                if_taken,
            } => put(layout.list(file, item)?, item, record, *if_taken),
            Self::Rename { item, to, if_taken } => {
                rename(layout.list(file, item)?, item, to, *if_taken)
            }
            Self::Remove { item } => {
                let list = layout.list(file, item)?;
                let at = place_of(list, &item.name);
                // Убирают показанную. Вторая с тем же именем, если она есть, с этого мига видна: молча не пропадает ни одна.
                list.remove(at.ok_or_else(|| NotDone::NotThere(item.clone()))?);
                layout.tidy(file);
                Ok(Edited {
                    item: item.clone(),
                    is_changed: true,
                })
            }
        }
    }
}

fn put(
    list: &mut Vec<Value>,
    item: &ShelfItem,
    record: &Value,
    if_taken: IfTaken,
) -> Result<Edited, NotDone> {
    let edited = |item: &ShelfItem, is_changed| Edited {
        item: item.clone(),
        is_changed,
    };
    let Some(at) = place_of(list, &item.name) else {
        list.push(record.clone());
        return Ok(edited(item, true));
    };
    // То же самое уже лежит: повтор просьбы ничего не портит и ни о чём не спорит.
    if list[at] == *record {
        return Ok(edited(item, false));
    }
    match if_taken {
        IfTaken::Refuse => Err(NotDone::Taken(item.clone())),
        IfTaken::Replace => {
            list[at] = record.clone();
            Ok(edited(item, true))
        }
        IfTaken::AddNumber => {
            let item = free_name(list, item).ok_or_else(|| NotDone::Taken(item.clone()))?;
            list.push(called(record, &item.name));
            Ok(edited(&item, true))
        }
    }
}

fn rename(
    list: &mut [Value],
    item: &ShelfItem,
    to: &str,
    if_taken: IfTaken,
) -> Result<Edited, NotDone> {
    let at = place_of(list, &item.name).ok_or_else(|| NotDone::NotThere(item.clone()))?;
    let wanted = ShelfItem {
        name: to.to_owned(),
        ..item.clone()
    };
    if wanted == *item {
        return Ok(Edited {
            item: wanted,
            is_changed: false,
        });
    }
    let item = match place_of(list, to) {
        None => wanted,
        // Чужую вещь переименованием не затирают: её убирают отдельной просьбой.
        Some(_) if if_taken != IfTaken::AddNumber => return Err(NotDone::Taken(wanted)),
        Some(_) => free_name(list, &wanted).ok_or(NotDone::Taken(wanted))?,
    };
    list[at] = called(&list[at], &item.name);
    Ok(Edited {
        item,
        is_changed: true,
    })
}

const NAME: &str = "name";

fn name_in(record: &Value) -> Option<&str> {
    record[NAME].as_str()
}

fn place_of(list: &[Value], name: &str) -> Option<usize> {
    list.iter().position(|record| name_in(record) == Some(name))
}

/// Та же запись под другим именем.
fn called(record: &Value, name: &str) -> Value {
    let mut fields = record.as_object().cloned().unwrap_or_else(Map::new);
    fields.insert(NAME.to_owned(), name.into());
    Value::Object(fields)
}

/// Имя с номером, которого в списке ещё нет.
fn free_name(list: &[Value], item: &ShelfItem) -> Option<ShelfItem> {
    let numbered = NAMESAKES.map(|number| format!("{} {number}", item.name));
    let mut free = numbered.filter(|name| place_of(list, name).is_none());
    Some(ShelfItem {
        name: free.next()?,
        ..item.clone()
    })
}

/// Где лежат полки-списки.
#[derive(Debug, Clone, Default)]
pub enum ListsPlace {
    Folder(PathBuf),
    /// Личной папки на этом компьютере нет: класть некуда.
    #[default]
    Nowhere,
    /// Проверке хватает памяти.
    #[cfg(test)]
    InMemory,
}

/// Каким файл видели.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Sight {
    /// Ещё не смотрели или не знаем, чей он теперь.
    #[default]
    Unknown,
    /// С этими приметами. `None` внутри — файла не было.
    As(Option<FileStamp>),
}

/// Содержимое полки: в файле или, у проверок, в памяти.
pub(super) enum Kept {
    File(PathBuf),
    Nowhere,
    #[cfg(test)]
    InMemory(Value),
}

/// Файл одной полки и то, каким его видели.
pub(super) struct Drawer {
    pub kept: Kept,
    /// Приметы файла, когда его читали или писали в последний раз.
    pub seen: Sight,
    /// Приметы при прошлом взгляде: пишут файл не мигом, и читают его, когда он успокоился.
    pub glimpsed: Sight,
}

impl Drawer {
    pub fn new(layout: Layout, place: &ListsPlace) -> Self {
        Self {
            kept: match place {
                ListsPlace::Folder(folder) => Kept::File(folder.join(layout.file())),
                ListsPlace::Nowhere => Kept::Nowhere,
                #[cfg(test)]
                ListsPlace::InMemory => Kept::InMemory(layout.empty()),
            },
            seen: Sight::default(),
            glimpsed: Sight::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shelves::order::named;

    fn curves() -> Layout {
        Layout::of(ShelfName::Curves).unwrap()
    }

    fn put(name: &str, easing: Value, if_taken: IfTaken) -> Edit {
        let record = json!({ "name": name, "easing": easing });
        Edit::Put {
            item: named(name),
            record,
            if_taken,
        }
    }

    fn names(file: &Value) -> Vec<&str> {
        let list = file["curves"].as_array().unwrap();
        list.iter().filter_map(name_in).collect()
    }

    /// Соседние записи и поля, которых эта программа не знает, целы, а порядок прежний.
    #[test]
    fn only_the_named_record_changes() {
        let foreign =
            json!({ "name": "B", "easing": "hold", "author": { "from": "a newer editor" } });
        let mut file =
            json!({ "curves": [{ "name": "A" }, foreign, { "name": "C" }], "future": 7 });
        let edit = put("A", json!("hold"), IfTaken::Replace);
        edit.apply(curves(), &mut file).unwrap();
        let renamed = Edit::Rename {
            item: named("B"),
            to: "Bee".to_owned(),
            if_taken: IfTaken::Refuse,
        };
        renamed.apply(curves(), &mut file).unwrap();
        assert_eq!(names(&file), ["A", "Bee", "C"]);
        assert_eq!(file["curves"][1]["author"], foreign["author"]);
        assert_eq!(file["future"], 7);
        let edit = Edit::Remove { item: named("C") };
        edit.apply(curves(), &mut file).unwrap();
        assert_eq!(names(&file), ["A", "Bee"]);
    }

    #[test]
    fn a_taken_name_is_never_replaced_silently() {
        let mut file = json!({ "curves": [{ "name": "A", "easing": "hold" }] });
        let same = put("A", json!("hold"), IfTaken::Refuse);
        assert!(!same.apply(curves(), &mut file).unwrap().is_changed);
        let other = |if_taken| put("A", json!("linear"), if_taken);
        let refused = other(IfTaken::Refuse).apply(curves(), &mut file);
        assert_eq!(refused, Err(NotDone::Taken(named("A"))));
        let numbered = other(IfTaken::AddNumber).apply(curves(), &mut file);
        assert_eq!(numbered.unwrap().item, named("A 2"));
        assert_eq!(names(&file), ["A", "A 2"]);
        assert_eq!(file["curves"][0]["easing"], "hold");
        for if_taken in [IfTaken::Refuse, IfTaken::Replace] {
            let onto_other = Edit::Rename {
                item: named("A"),
                to: "A 2".to_owned(),
                if_taken,
            };
            let refused = onto_other.apply(curves(), &mut file);
            assert_eq!(refused, Err(NotDone::Taken(named("A 2"))));
        }
    }

    /// Наборы двух эффектов под одним именем — разные вещи, а эффект без наборов из файла уходит.
    #[test]
    fn presets_belong_to_their_effect() {
        let layout = Layout::of(ShelfName::EffectPresets).unwrap();
        let mut file = layout.empty();
        let item = |effect: &str| ShelfItem {
            effect: Some(effect.to_owned()),
            name: "Soft".to_owned(),
        };
        for effect in ["glow", "vignette"] {
            let edit = Edit::Put {
                item: item(effect),
                record: json!({ "name": "Soft", "values": { "of": effect } }),
                if_taken: IfTaken::Refuse,
            };
            assert!(edit.apply(layout, &mut file).unwrap().is_changed);
        }
        let edit = Edit::Remove { item: item("glow") };
        edit.apply(layout, &mut file).unwrap();
        assert_eq!(file["effects"].as_object().unwrap().len(), 1);
        assert_eq!(
            layout.items(&file).into_keys().collect::<Vec<_>>(),
            [item("vignette")]
        );
        let nameless = Edit::Remove {
            item: named("Soft"),
        };
        assert_eq!(nameless.apply(layout, &mut file), Err(NotDone::BadName));
    }
}
