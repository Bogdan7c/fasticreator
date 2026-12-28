//! Ответы о полках: что в них сказано и в каком виде.
use super::{LIST, abilities, input::StyleContent, replaces};
use crate::shelves::{
    home::{Contents, Seen, ShelvesHome},
    order::{Also, Done, NotDone, named},
};
use kernel::reasons;
use operations::{
    value_of,
    wire::{
        Wire,
        effects::{EffectCode, LutTable},
        graphics::{Template, TemplateMark},
        keys::Easing,
        knobs::KnobValues,
    },
};
use property::Id;
use protocol::{ShelfItem, ShelfName, Value};
use serde_json::{Map, json};

/// Полка целиком: сколько на ней лежит и что она умеет.
pub(super) fn shelf(seen: &Seen, shelf: ShelfName) -> Value {
    let mut told = json!({
        "shelf": shelf,
        "count": items(&seen.contents, shelf).len(),
        "can": abilities(shelf),
        "replaces": replaces(shelf),
    });
    trouble(&mut told, seen.troubles.get(&shelf));
    told
}

/// Все вещи полки по порядку имён, у каждой — то, что о ней говорят без содержимого.
pub(super) fn items(contents: &Contents, shelf: ShelfName) -> Vec<(ShelfItem, Value)> {
    let mut items: Vec<(ShelfItem, Value)> = match shelf {
        ShelfName::EffectPresets => {
            let all = contents.presets.all();
            all.map(|(effect, preset)| {
                let item = ShelfItem {
                    effect: Some(effect.as_str().to_owned()),
                    name: preset.name.clone(),
                };
                (item, Value::Null)
            })
            .collect()
        }
        ShelfName::Curves => {
            let all = contents.curves.iter();
            all.map(|own| (named(&own.name), Value::Null)).collect()
        }
        ShelfName::TitleStyles => {
            let all = contents.styles.saved().iter();
            all.map(|own| (named(&own.name), Value::Null)).collect()
        }
        ShelfName::Effects => {
            let all = contents.effects.effects.iter();
            all.map(|own| {
                let told = match &own.effect {
                    Ok(effect) => json!({
                        "id": effect.id().as_str(),
                        "title": effect.name(),
                        "version": effect.version(),
                    }),
                    Err(why) => json!({ "problem": why }),
                };
                (named(&own.folder), told)
            })
            .collect()
        }
        ShelfName::Luts => {
            let all = contents.effects.luts.all().iter();
            all.map(|own| {
                let told = json!({ "title": own.name(), "pack": own.pack() });
                (named(own.place()), told)
            })
            .collect()
        }
        ShelfName::Templates => {
            let all = contents.templates.all.iter();
            all.map(|own| {
                let told = match &own.content {
                    Ok(template) => json!({
                        "mark": TemplateMark::write(&template.mark),
                        "missing_fonts": template.missing_fonts,
                    }),
                    Err(why) => json!({
                        "problem": crate::shelves::words::template_problem(why),
                    }),
                };
                (named(own.place()), told)
            })
            .collect()
        }
        ShelfName::Fonts => {
            let all = contents.fonts.iter();
            all.map(|own| (named(&own.file), json!({ "families": own.families })))
                .collect()
        }
        _ => Vec::new(),
    };
    items.sort_by(|(one, _), (other, _)| one.cmp(other));
    // Одно имя дважды написала рука: действует первая запись, как и у окна.
    items.dedup_by(|(one, _), (other, _)| one == other);
    for (item, told) in &mut items {
        let mut fields = as_fields(item);
        // О чём сказать нечего, того не называют.
        let more = std::mem::take(told);
        let more = more.as_object().cloned().unwrap_or_default().into_iter();
        fields.extend(more.filter(|(_, value)| !value.is_null() && *value != json!([])));
        *told = Value::Object(fields);
    }
    items
}

/// Содержимое вещи на языке правок. `None` — эту вещь читают только по описанию.
pub(super) fn content(
    home: &ShelvesHome,
    contents: &Contents,
    shelf: ShelfName,
    item: &ShelfItem,
) -> Result<Option<Value>, NotDone> {
    let missing = || NotDone::NotThere(item.clone());
    Ok(match shelf {
        ShelfName::EffectPresets => {
            let effect = item.effect.as_deref().and_then(Id::new);
            let mut own = contents.presets.of(effect.ok_or_else(missing)?).iter();
            let own = own.find(|own| own.name == item.name).ok_or_else(missing)?;
            Some(value_of(&KnobValues::write(&own.values)))
        }
        ShelfName::Curves => {
            let mut own = contents.curves.iter();
            let own = own.find(|own| own.name == item.name).ok_or_else(missing)?;
            Some(value_of(&Easing::write(&own.easing)))
        }
        ShelfName::TitleStyles => {
            let mut own = contents.styles.saved().iter();
            let own = own.find(|own| own.name == item.name).ok_or_else(missing)?;
            Some(value_of(&StyleContent {
                style: Wire::write(&own.style),
                motions: Wire::write(&own.motions),
            }))
        }
        ShelfName::Effects => {
            let mut own = contents.effects.effects.iter();
            let own = own.find(|own| own.folder == item.name);
            let own = own.ok_or_else(missing)?;
            let effect = own.effect.as_ref().ok();
            effect.map(|effect| value_of(&EffectCode::write(effect)))
        }
        ShelfName::Luts => match home.table(item)?.also {
            Also::Table(table) => Some(value_of(&LutTable::write(&table))),
            _ => None,
        },
        ShelfName::Templates => {
            let mut own = contents.templates.all.iter();
            let own = own.find(|own| own.place() == item.name);
            let template = own.ok_or_else(missing)?.content.as_ref().ok();
            template.map(|template| {
                let parcel = Box::new(template.project.clone());
                let mut told = Template::write(&(parcel, template.mark));
                // Номера в шаблоне свои: проект, в который его ставят, выдаст другие.
                told.parcel.is_numbered = false;
                value_of(&told)
            })
        }
        _ => None,
    })
}

/// Чем кончилось действие.
pub(super) fn done(shelf: ShelfName, done: &Done) -> Value {
    let mut told = json!({ "version": done.version, "shelf": shelf, "changed": done.is_changed });
    if let (Some(item), Some(fields)) = (&done.item, told.as_object_mut()) {
        fields.extend(as_fields(item));
    }
    match &done.also {
        Also::Template { mark, left_fonts } => {
            told["mark"] = value_of(&TemplateMark::write(mark));
            told["left_fonts"] = json!(left_fonts);
        }
        Also::Font { families, unsaved } => {
            told["families"] = json!(families);
            if unsaved.is_some() {
                told["trouble"] = reasons::SHELF_NOT_WRITTEN.into();
            }
        }
        // Место говорят, только когда его назвал сам просивший: где лежат полки человека, чужой программе знать незачем.
        Also::Place(place) if done.item.is_none() => {
            told["path"] = place.to_string_lossy().into_owned().into();
        }
        Also::Place(_) | Also::Table(_) | Also::Nothing => {}
    }
    told
}

/// Почему содержимое полки может быть не нынешним.
pub(super) fn trouble(told: &mut Value, why: Option<&NotDone>) {
    let reason = why.map(|why| match why {
        NotDone::Damaged { .. } => reasons::SHELF_FILE_DAMAGED,
        _ => reasons::SHELF_NOT_READ,
    });
    if let Some(reason) = reason {
        told["trouble"] = reason.into();
    }
}

/// Что приходит в ответ.
pub(super) fn output_of(id: &str) -> Value {
    let string = || json!({ "type": "string" });
    let version = json!({
        "type": "integer",
        "description": "Версия полок. Растёт с каждой переменой на любой из них и считается с запуска программы.",
    });
    let trouble = json!({
        "type": "string",
        "description": "Почему полку сейчас не прочесть. Показано то, что было на ней раньше.",
    });
    match id {
        LIST => json!({
            "type": "object",
            "properties": {
                "version": version,
                "shelves": { "type": "array", "items": { "type": "object" }, "description": "Без имени полки: какие они, сколько на них лежит (count), что они умеют (can) и заменяют ли лежащее (replaces)." },
                "shelf": string(),
                "items": { "type": "array", "items": { "type": "object" }, "description": "Вещи полки: name, у наборов ещё effect, и то, что о вещи известно без чтения." },
                "trouble": trouble,
            },
            "required": ["version"],
        }),
        super::GET => json!({
            "type": "object",
            "properties": {
                "version": version,
                "name": string(),
                "effect": string(),
                "content": { "description": "Содержимое на языке правок. У шрифта и у вещи с problem его нет." },
                "problem": string(),
            },
            "required": ["version", "name"],
        }),
        _ => json!({
            "type": "object",
            "properties": {
                "version": version,
                "shelf": string(),
                "name": { "type": "string", "description": "Под каким именем вещь лежит теперь." },
                "effect": string(),
                "changed": { "type": "boolean", "description": "false — всё уже было так, как просили." },
                "mark": { "type": "object", "description": "Отметка шаблона. Дайте её графике правкой template.mark, и проект узнает в ней этот шаблон." },
                "left_fonts": { "type": "array", "items": string(), "description": "Шрифты, которые приложить к шаблону не позволила лицензия." },
                "families": { "type": "array", "items": string(), "description": "Семейства добавленного шрифта." },
                "path": { "type": "string", "description": "Куда легла копия." },
                "trouble": { "type": "string", "description": "Шрифт работает, но копии его сохранить не вышло." },
            },
            "required": ["version", "shelf", "changed"],
        }),
    }
}

fn as_fields(item: &ShelfItem) -> Map<String, Value> {
    value_of(item).as_object().cloned().unwrap_or_default()
}
