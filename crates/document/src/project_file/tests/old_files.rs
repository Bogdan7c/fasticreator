//! Настоящие файлы прежних версий формата открываются такими же, какими их записали, и переживают пересохранение.
//!
//! Файлы в `old/` записала прежняя программа, а не нынешняя: дерево коммита доставали из истории репозитория и тем кодом
//! печатали его же сценарий «видео, аудио и текст вместе». Свежая печать нынешним кодом для этого не годится: она знает
//! всё, чего в прежних файлах не было.
//!
//! | Файл | Коммит | Что это за время |
//! | --- | --- | --- |
//! | `version-1.ocut` | `1964da91` | первый настоящий файл проекта, приложение звалось OpenCut |
//! | `version-21.fcut` | `99056ea7` | Fasticut: ручки с типами, связи клипов |
//! | `version-51.fcreator` | `6103a3c9` | Fasticreator до инструментов и веток нынешнего вида |
use crate::{
    model::{
        clip_style::ClipStyle,
        project::{ClipContent, Project},
    },
    project_file::{AtomicProjectWriter, load_document, save_document},
    test_support::TempDir,
};
use std::fs;

/// Расширение, под которым файл лежал у человека, его байты и связаны ли в нём картинка и голос.
const FILES: [(&str, &[u8], bool); 3] = [
    (
        "version-1.ocut",
        include_bytes!("old/version-1.ocut"),
        false,
    ),
    (
        "version-21.fcut",
        include_bytes!("old/version-21.fcut"),
        true,
    ),
    (
        "version-51.fcreator",
        include_bytes!("old/version-51.fcreator"),
        true,
    ),
];

/// Монтаж словами: по строке на дорожку и на клип, чтобы расхождение читалось глазами.
fn told(project: &Project) -> Vec<String> {
    let settings = project.settings();
    let size = settings.material_frame();
    let rate = settings.frame_rate().ratio();
    let mut lines = vec![format!(
        "{}x{} {}/{}",
        size.width(),
        size.height(),
        rate.numerator(),
        rate.denominator()
    )];
    for track in project.tracks() {
        let muted = if track.muted() {
            " без звука"
        } else {
            ""
        };
        lines.push(format!("{:?} {}{muted}", track.kind(), track.name()));
        for clip in track.clips() {
            let content = match clip.content() {
                ClipContent::Text { text } => format!("текст «{text}»"),
                ClipContent::Media(media) => {
                    let sources = project.media_sources().iter();
                    let source = sources.into_iter().find(|source| source.id() == *media);
                    let source = source.expect("источник клипа есть в документе");
                    format!("файл {}", source.name())
                }
                other => format!("{other:?}"),
            };
            let range = clip.timeline();
            let linked = if clip.link().is_some() {
                " связан"
            } else {
                ""
            };
            lines.push(format!(
                "  {} {}..{} {content}{linked}",
                clip.name(),
                range.start().ticks(),
                range.end().ticks(),
            ));
        }
    }
    lines
}

fn expected(is_linked: bool) -> Vec<String> {
    let link = if is_linked { " связан" } else { "" };
    [
        "1920x1080 30/1",
        "Text T1",
        "  Title 0..158760000 текст «Title»",
        "Text T2",
        "  Subtitle 176400000..282240000 текст «Subtitle»",
        "Video V1",
        &format!("  Interview.mp4 0..423360000 файл Interview.mp4{link}"),
        "Audio A1",
        &format!("  Voice.wav 0..423360000 файл Voice.wav{link}"),
        "Audio A2 без звука",
        "  Music.wav 0..423360000 файл Music.wav",
    ]
    .map(str::to_owned)
    .into()
}

#[test]
fn files_of_former_versions_open_look_the_same_and_survive_saving() {
    let folder = TempDir::new("former-versions");
    for (name, bytes, is_linked) in FILES {
        let path = folder.path().join(name);
        fs::write(&path, bytes).unwrap();
        let opened = load_document(&path).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let project = opened.document;
        assert_eq!(told(&project), expected(is_linked), "{name}");
        // Вид тот же: чего прежний файл не знал, то читается нейтральным и картинки не меняет.
        for clip in project.tracks().iter().flat_map(|track| track.clips()) {
            assert_eq!(
                clip.style(),
                &ClipStyle::default(),
                "{name}: {}",
                clip.name()
            );
        }
        // Пересохранённое нынешним форматом открывается тем же самым документом.
        save_document(&project, &path, &AtomicProjectWriter::new())
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let again = load_document(&path).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        assert_eq!(again.document, project, "{name}");
        assert_ne!(fs::read(&path).unwrap(), bytes, "{name}: записан заново");
    }
}
