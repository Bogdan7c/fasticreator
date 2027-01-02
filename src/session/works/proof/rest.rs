//! Сделано ли остальное. Решение человека цело, а работа «готова» — этого мало: она могла уступить ему и заодно не сделать ничего.
//!
//! Что она делает, когда ей никто не мешает, известно: итог на том же монтаже уже посчитан. Всё из него, чего рука не решала, обязано случиться и рядом с её решением. Не случилось — работа вправе кончиться
//! только отказом: «готово» без сделанного человек прочтёт как сделанное.
use document::project_file::{Changed, How};

/// Что из обычного итога `usual` пропало в нынешнем `now`. `is_decided` — решила ли это рука.
pub fn undone<'a>(
    usual: &'a [Changed],
    now: &[Changed],
    is_decided: impl Fn(&Changed) -> bool,
) -> Vec<&'a str> {
    let mut now: Vec<_> = now.iter().map(place_of).collect();
    let missing = usual.iter().filter(|own| {
        let place = place_of(own);
        // Прибавиться могло и несколько: каждое засчитывают один раз.
        let found = now.iter().position(|now| *now == place);
        found.map(|found| now.swap_remove(found)).is_none()
    });
    let missing = missing.filter(|own| !is_decided(own));
    missing.map(|own| own.field.as_str()).collect()
}

/// Где и что случилось. У прибавившегося номер каждый раз свой: его узнают по списку, в который оно легло.
fn place_of(own: &Changed) -> (&str, How) {
    let list = own.field.rsplit_once("/#").map(|(list, _)| list);
    let place = list.filter(|_| own.how == How::Added);
    (place.unwrap_or(&own.field), own.how)
}

#[cfg(test)]
mod tests {
    use super::{super::midst::is_same_place, *};
    use crate::{
        editor::EditorCommand,
        model::{
            clip_style::StyleEdit,
            keyframe::StyleParameter,
            knowledge::Knowledge,
            project::{Place, Project},
            time::{TICKS_PER_SECOND, Time},
        },
        session::works::fake::spoken_film,
    };
    use document::{editor::Rehearsal, project_file::changed};

    fn after(film: &Project, edits: impl IntoIterator<Item = EditorCommand>) -> Project {
        let done = Rehearsal::of(film, Place::MAIN, edits, &Knowledge::default());
        assert_eq!(done.refused(), []);
        done.into_document()
    }

    /// Работа ставит метку и правит клип, а человек тем временем решил, каким клипу быть. Метка обязана появиться: без неё сделанного нет, сколько бы решение руки ни берегли.
    #[test]
    fn a_kept_decision_does_not_excuse_the_rest() {
        let (film, ..) = spoken_film();
        let clip = film.clips_everywhere().next().unwrap().id();
        let fades = |value| EditorCommand::EditClipStyle {
            clip,
            edits: vec![StyleEdit::Number(StyleParameter::Opacity, value)],
        };
        let marks = |second| EditorCommand::AddMarker {
            at: Time::from_ticks(TICKS_PER_SECOND * second),
        };
        let usual = changed(&film, &after(&film, [fades(50.0), marks(1)])).unwrap();
        let by_hand = after(&film, [fades(70.0)]);
        let decided = changed(&film, &by_hand).unwrap();
        let is_decided = |own: &Changed| {
            let mut decided = decided.iter();
            decided.any(|hand| is_same_place(&hand.field, &own.field))
        };
        let left = |film: &Project| {
            let now = changed(&by_hand, film).unwrap();
            let left = undone(&usual, &now, is_decided).into_iter();
            left.map(str::to_owned).collect::<Vec<_>>()
        };
        assert_eq!(left(&after(&by_hand, [marks(1)])), [""; 0]);
        // Номер у прибавившегося может быть и другим.
        assert_eq!(left(&after(&by_hand, [marks(2)])), [""; 0]);
        // Решение цело, а больше ничего и не сделано.
        let silent = left(&by_hand);
        assert!(
            silent.len() == 1 && silent[0].starts_with("markers/#"),
            "{silent:?}"
        );
        // Сделанное не то и не там за сделанное не сходит.
        assert_eq!(left(&after(&by_hand, [fades(20.0)])), silent);
    }
}
