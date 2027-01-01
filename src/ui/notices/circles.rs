//! Слова о клипах, которые держатся друг за друга по кругу.

/// Почему клип не встал туда, куда его просили: места ждут друг от друга те, чьи имена в `names`. Один ждёт сам себя.
pub(crate) fn waits_in_circle_text(names: &[&str]) -> String {
    match names {
        [alone] => format!(
            "“{alone}” would have to know its own place first, so it stays where it was put. Let \
             go of one of its ties."
        ),
        many => format!(
            "{} wait for each other, so they stay where they were put. Let go of one of the ties.",
            quoted(many.iter().copied())
        ),
    }
}

/// Какие клипы открытого файла пришлось отпустить. `None` — все связи на месте.
pub(crate) fn untied_text(names: &[&str]) -> Option<String> {
    match names {
        [] => None,
        [one] => Some(format!(
            "“{one}” was tied to itself through other clips, so it was let go."
        )),
        many => Some(format!(
            "{} were tied to each other in a circle, so they were let go.",
            quoted(many.iter().copied())
        )),
    }
}

fn quoted<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let named: Vec<String> = names.map(|name| format!("“{name}”")).collect();
    named.join(", ")
}
