use super::*;
use crate::model::{
    clip_style::ClipStyle,
    media::{MediaKind, MediaRemovalPolicy, MediaSourceSpec, MediaStreams},
    project::{Caption, CaptionDress},
    settings::ProjectSettings,
    text::{SubtitleOrigin, TextPresentation, WordTime, WordTimes, words_of},
};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn range(start: f64, end: f64) -> TimeRange {
    TimeRange::new(seconds(start), seconds(end)).unwrap()
}

/// Субтитр, где каждое слово звучит секунду.
fn caption(text: &str, start: f64) -> Caption {
    let words = words_of(text).enumerate().map(|(place, text)| WordTime {
        text,
        start: seconds(place as f64),
        end: seconds(place as f64 + 1.0),
    });
    let words: Vec<_> = words.collect();
    Caption {
        text: text.to_owned(),
        timeline: range(start, start + words.len() as f64),
        words: WordTimes::restore(words, text).unwrap(),
    }
}

fn captioned() -> (Project, MediaId) {
    let mut project = Project::new(ProjectSettings::default());
    let spec = MediaSourceSpec::new("talk", MediaStreams::only(MediaKind::Audio), seconds(20.0));
    let media = project.add_source(spec).unwrap();
    let captions = vec![caption("привет меня\nзовут", 0.0), caption("аня", 3.0)];
    let dress = CaptionDress {
        text: TextPresentation::subtitle(SubtitleOrigin::Automatic),
        place: ClipStyle::default(),
        motions: Default::default(),
    };
    project
        .place_captions(captions, &dress, &Knowledge::default())
        .unwrap();
    (project, media)
}

fn fix(start: f64, end: f64, text: &str) -> SpeechFix {
    SpeechFix::new(seconds(start), seconds(end), text).unwrap()
}

fn texts(project: &Project) -> Vec<&str> {
    project.visible_subtitles().map(|(_, text)| text).collect()
}

#[test]
fn a_fixed_word_changes_in_the_captions_too() {
    let (mut project, media) = captioned();
    let anna = fix(13.0, 14.0, "Анна");
    let heard = range(3.0, 4.0);
    let outcome = project
        .fix_speech(media, anna.clone(), heard, &Knowledge::default())
        .unwrap();
    assert_eq!(outcome, EditOutcome::Changed);
    assert_eq!(texts(&project), ["привет меня\nзовут", "Анна"]);
    assert_eq!(
        project.speech_fixes().of(media),
        std::slice::from_ref(&anna)
    );
    let again = project
        .fix_speech(media, anna, heard, &Knowledge::default())
        .unwrap();
    assert_eq!(again, EditOutcome::Unchanged);
    // Время слова осталось прежним: подсветка идёт за голосом.
    let caption = project.captions().last().unwrap();
    let words = caption.text_presentation().unwrap().words().as_slice();
    assert_eq!((words[0].start, words[0].end), (seconds(0.0), seconds(1.0)));
}

#[test]
fn a_fix_across_two_captions_is_shared_between_them() {
    let (mut project, media) = captioned();
    let both = fix(12.0, 14.0, "звать Анна");
    project
        .fix_speech(media, both, range(2.0, 4.0), &Knowledge::default())
        .unwrap();
    assert_eq!(texts(&project), ["привет меня\nзвать", "Анна"]);
    let one = fix(12.0, 14.0, "Анна");
    let (mut project, _) = captioned();
    project
        .fix_speech(media, one, range(2.0, 4.0), &Knowledge::default())
        .unwrap();
    // Слово досталось одному субтитру, а опустевший ушёл.
    let left = texts(&project).join(" ");
    assert_eq!(left.matches("Анна").count(), 1, "{left}");
    assert!(!left.contains("аня") && !left.contains("зовут"), "{left}");
}

#[test]
fn nothing_is_remembered_for_an_unknown_file() {
    let (mut project, media) = captioned();
    let gone = fix(13.0, 14.0, "Анна");
    project
        .remove_media_source(media, MediaRemovalPolicy::RefuseWhenInUse)
        .unwrap();
    let refused = project.fix_speech(media, gone, range(8.0, 9.0), &Knowledge::default());
    assert_eq!(refused, Err(ClipOpError::MediaSourceNotFound));
    assert!(project.speech_fixes().iter().next().is_none());
}
