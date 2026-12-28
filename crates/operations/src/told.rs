//! Чего коснулась правка — одной строкой для человека: самое заметное первым, а не всё, как в отчёте о правке.
use crate::{Content, object_name, title_of};
use document::model::{
    difference::{DocumentObject, ObjectChange, Touched},
    knowledge::Knowledge,
    project::Project,
};
use protocol::NamedObject;
use std::collections::BTreeSet;

/// Что правка сделала другим: первые `most` объектов с именами и сколько их всего.
///
/// Каждый объект назван один раз, сколько бы видов графики и форматов ни поменялось. Имя убранного берут в документе до правки.
pub fn objects_changed(
    before: &Project,
    after: &Project,
    most: usize,
    content: Content,
) -> (Vec<NamedObject>, usize) {
    let mut known = BTreeSet::new();
    let mut touched = after.touched_since(before);
    touched.retain(|one| known.insert(one.object));
    touched.sort_by_key(|one| prominence(one.object));
    let named = touched.iter().take(most).map(|one| NamedObject {
        object: object_name(one.object),
        title: match content {
            Content::Shown => title_in(one, before, after),
            Content::Hidden => None,
        },
    });
    (named.collect(), touched.len())
}

fn title_in(touched: &Touched, before: &Project, after: &Project) -> Option<String> {
    let document = if touched.change == ObjectChange::Removed {
        before
    } else {
        after
    };
    let seen = document.seen_from(touched.place, &Knowledge::default());
    title_of(&seen.ok()?, &object_name(touched.object)).filter(|title| !title.is_empty())
}

/// Меньше — заметнее. Клип человек видит на линейке, а его дорожка, файл и графика чаще всего поменялись вместе с ним.
const fn prominence(object: DocumentObject) -> u8 {
    use DocumentObject as Object;
    match object {
        Object::Clip(_) | Object::Transition(_) | Object::Marker(_) => 0,
        Object::Effect(_)
        | Object::Mask(_)
        | Object::Pin { .. }
        | Object::Zone { .. }
        | Object::Force { .. }
        | Object::Tracked(_) => 1,
        Object::Table(_) | Object::Instrument(_) | Object::Pattern(_) | Object::Look { .. } => 2,
        Object::Track(_) | Object::Media(_) | Object::Compound(_) | Object::Format(_) => 3,
        // Нот в мелодии сотни, и имён у них нет, а проект назван, когда поменяли его настройки.
        Object::Note(_) | Object::Project => 4,
    }
}
