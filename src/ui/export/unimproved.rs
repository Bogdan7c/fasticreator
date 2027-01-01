//! Слова о клипах, которые вышли в готовое видео без улучшения, о котором просили.
use crate::{
    engine::cache_kind::CacheKind,
    export::Unimproved,
    model::{
        project::Project,
        time::{Time, TimeRange},
    },
};

/// Столько клипов называют по имени, об остальных говорят числом: строка читается одним взглядом. Не настройка: это длина одной строки, а полный список отдаёт итог работы.
const NAMED_AT_MOST: usize = 3;

/// `None` — улучшено всё, о чём просили.
pub(super) fn unimproved_text(clips: &[Unimproved]) -> Option<String> {
    let kinds = [
        (CacheKind::CleanFootage, "Noise was left in"),
        (CacheKind::DetailedFootage, "Detail was not restored in"),
        (CacheKind::SmoothFrames, "Smooth frames were not drawn in"),
    ];
    let told = kinds.into_iter().filter_map(|(kind, words)| {
        let own = clips.iter().filter(|clip| clip.lacks.contains(&kind));
        let names: Vec<&str> = own.map(|clip| clip.name.as_str()).collect();
        (!names.is_empty()).then(|| format!("{words} {}.", list(&names)))
    });
    let told: Vec<String> = former_text(clips).into_iter().chain(told).collect();
    (!told.is_empty()).then(|| told.join(" "))
}

/// Что сказать до экспорта: на этих клипах маски и привязки держатся на прежнем видео. Экспорт это не останавливает.
pub(super) fn former_note(project: &Project) -> Option<String> {
    let whole = TimeRange::new(Time::ZERO, project.content_duration()).ok()?;
    let clips = project.former_work_shown(whole);
    let names: Vec<&str> = clips.iter().map(|clip| clip.name()).collect();
    (!names.is_empty()).then(|| {
        format!(
            "Masks or tracking were made for the previous video in {}. Check them before you export.",
            list(&names)
        )
    })
}

/// То же после экспорта.
fn former_text(clips: &[Unimproved]) -> Option<String> {
    let own = clips.iter().filter(|clip| clip.is_from_former_video);
    let names: Vec<&str> = own.map(|clip| clip.name.as_str()).collect();
    (!names.is_empty()).then(|| {
        format!(
            "Masks or tracking are from the previous video in {}: check the picture.",
            list(&names)
        )
    })
}

fn list(names: &[&str]) -> String {
    let (named, rest) = names.split_at(names.len().min(NAMED_AT_MOST));
    let named: Vec<String> = named.iter().map(|name| format!("“{name}”")).collect();
    let named = named.join(", ");
    if rest.is_empty() {
        named
    } else {
        format!("{named} and {} more", rest.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(name: &str, lacks: &[CacheKind]) -> Unimproved {
        Unimproved {
            clip: 1,
            name: name.to_owned(),
            lacks: lacks.to_vec(),
            is_from_former_video: false,
        }
    }

    #[test]
    fn what_was_made_for_the_previous_video_is_told_first() {
        let late = Unimproved {
            is_from_former_video: true,
            ..clip("Street", &[CacheKind::CleanFootage])
        };
        assert_eq!(
            unimproved_text(&[late]).unwrap(),
            "Masks or tracking are from the previous video in “Street”: check the picture. Noise was left in “Street”."
        );
    }

    #[test]
    fn every_lack_is_named_once_with_its_clips() {
        assert_eq!(unimproved_text(&[]), None);
        let both = [CacheKind::CleanFootage, CacheKind::SmoothFrames];
        let clips = [clip("Beach", &both), clip("Night", &both[..1])];
        assert_eq!(
            unimproved_text(&clips).unwrap(),
            "Noise was left in “Beach”, “Night”. Smooth frames were not drawn in “Beach”."
        );
        let many = ["a", "b", "c", "d", "e"].map(|name| clip(name, &[CacheKind::DetailedFootage]));
        assert_eq!(
            unimproved_text(&many).unwrap(),
            "Detail was not restored in “a”, “b”, “c” and 2 more."
        );
    }
}
