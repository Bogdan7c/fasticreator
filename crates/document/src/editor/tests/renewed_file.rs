//! Файл переписали под прежним именем: что становится другим, что остаётся и как это уживается с отменой.
#![allow(clippy::unwrap_used)]
use super::*;
use crate::file_stamp::ContentMark;
use crate::model::{
    ids::MediaId,
    media::{FileContent, MadeFrom, MediaContentKey, MediaSource, MediaStreams},
    project::{Clip, GapPolicy, LinkPolicy, Place, Sides},
    source_color::SourceColor,
};
use crate::test_support::TempDir;

/// Двадцатисекундный ролик, из которого монтаж берёт секунды со второй по шестую.
struct Desk {
    editor: EditorController,
    film: MediaId,
    clip: ClipId,
}

fn desk() -> Desk {
    let TestDocument {
        controller,
        video_source,
        video_clip,
        ..
    } = test_document();
    Desk {
        editor: EditorController::new(controller.document().clone()),
        film: video_source,
        clip: video_clip,
    }
}

fn content(length: f64) -> FileContent {
    FileContent::new(MediaStreams::only(MediaKind::Video), seconds(length)).unwrap()
}

impl Desk {
    fn edit(&mut self, command: EditorCommand) {
        self.editor.apply(Place::MAIN, command).unwrap();
    }

    /// Так об этом рассказывает служба: новая версия есть, а записи в истории нет.
    fn renew(&mut self, found: Option<FileContent>) {
        let media = self.film;
        let stand = self
            .editor
            .standpoint(Author::OWNER, self.editor.revision());
        let prepared = stand.unwrap().prepare(Place::MAIN, &[], |batch| {
            batch.take(EditorCommand::RenewMediaSource { media, found })?;
            Ok::<_, CommandError>(())
        });
        let (ready, ()) = prepared.unwrap();
        let outcome = self
            .editor
            .release_beside_history(ready, &Signature::OWNER)
            .unwrap();
        let renewed = DocumentChange::MediaSourceRenewed { media };
        assert_eq!(outcome.change(), &renewed);
    }

    fn source(&self) -> &MediaSource {
        self.editor.document().media_source(self.film).unwrap()
    }

    fn content(&self) -> MediaContentKey {
        self.source().content_key()
    }

    fn clip(&self) -> Clip {
        self.editor.document().clip(self.clip).unwrap().clone()
    }

    fn trim_to(&mut self, length: f64) {
        self.edit(EditorCommand::TrimClipsTo {
            clips: vec![self.clip],
            edge: ClipEdge::End,
            at: seconds(length),
            gap: GapPolicy::Keep,
            links: LinkPolicy::IgnoreLinks,
        });
    }

    fn undo(&mut self) {
        let done = self.editor.undo().unwrap();
        assert!(done.is_restored(), "{done:?}");
    }

    fn redo(&mut self) {
        let done = self.editor.redo().unwrap();
        assert!(done.is_restored(), "{done:?}");
    }
}

/// Длина та же, содержимое другое. Посчитанное по прежнему файлу больше не о нём, а сохранять в проекте нечего.
#[test]
fn a_rewritten_file_is_another_content_and_the_same_project() {
    let mut desk = desk();
    let (before, clip) = (desk.content(), desk.clip());
    desk.renew(Some(content(20.0)));
    assert_ne!(desk.content(), before);
    assert_eq!(desk.clip(), clip);
    assert_eq!(desk.editor.has_unsaved(), Some(false));
    // Прочесть не вышло — содержимое всё равно не прежнее, а описание остаётся.
    let (known, described) = (desk.content(), desk.source().clone());
    desk.renew(None);
    assert_ne!(desk.content(), known);
    assert_eq!(*desk.source(), described);
}

/// Переписал файл не тот, кто жмёт `Ctrl+Z`: отменяется сделанное рукой, а файл остаётся таким, какой он на диске. Отменённое до этого можно вернуть.
#[test]
fn undo_goes_around_a_rewritten_file() {
    let mut desk = desk();
    let whole = desk.clip();
    desk.trim_to(3.0);
    let trimmed = desk.clip();
    assert_ne!(trimmed, whole);
    desk.edit(EditorCommand::SetSourceColor {
        sources: vec![desk.film],
        color: SourceColor::Profile(color::Profile::SLog3),
    });
    desk.undo();
    let before = desk.content();
    desk.renew(Some(content(9.0)));
    let after = desk.content();
    assert_ne!(after, before);
    desk.redo();
    assert_ne!(desk.source().color(), SourceColor::AsRecorded);
    assert_eq!(
        (desk.content(), desk.source().duration()),
        (after, seconds(9.0))
    );
    desk.undo();
    assert_eq!(desk.source().color(), SourceColor::AsRecorded);
    desk.undo();
    assert_eq!(desk.clip(), whole);
    assert_eq!(
        (desk.content(), desk.source().duration()),
        (after, seconds(9.0))
    );
    assert!(!desk.editor.can_undo());
    desk.redo();
    assert_eq!(desk.clip(), trimmed);
    assert_eq!(desk.content(), after);
}

/// Файл стал короче, чем берёт клип: клип не двигается и не режется, а документ остаётся верным. Вернуть клипу прежнюю длину тоже можно.
#[test]
fn a_shorter_file_leaves_its_clips_alone() {
    let mut desk = desk();
    let start = desk.editor.document().clone();
    let whole = desk.clip();
    desk.trim_to(1.0);
    desk.renew(Some(content(3.5)));
    assert_eq!(desk.source().duration(), seconds(3.5));
    desk.undo();
    assert_eq!(desk.clip(), whole);
    assert_eq!(desk.source().duration(), seconds(6.0));
    desk.renew(Some(content(2.5)));
    assert_eq!(desk.clip(), whole);
    assert_eq!(desk.source().duration(), seconds(6.0));
    assert_eq!(desk.editor.document().breaches_since(&start), []);
    // А свободный ролик говорит о себе правду.
    desk.edit(EditorCommand::DeleteClips {
        clips: vec![desk.clip],
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    });
    desk.renew(Some(content(2.5)));
    assert_eq!(desk.source().duration(), seconds(2.5));
    desk.undo();
    assert_eq!(desk.clip(), whole);
    assert_eq!(desk.source().duration(), seconds(6.0));
}

/// Ролик пересохранили без картинки: клип своего потока не теряет.
#[test]
fn a_lost_stream_stays_promised_to_its_clips() {
    let mut desk = desk();
    let sound = MediaStreams::only(MediaKind::Audio);
    desk.renew(Some(FileContent::new(sound, seconds(20.0)).unwrap()));
    let streams = desk.source().streams();
    assert!(streams.video && streams.audio);
    assert!(FileContent::new(sound, Time::ZERO).is_err());
}

/// Нашли другой файл, и его тоже переписали. Отмена возвращает прежний, вместе со всем, что о нём знали.
#[test]
fn undoing_a_relink_returns_the_former_file() {
    let mut desk = desk();
    desk.edit(EditorCommand::RelinkMediaSource {
        media: desk.film,
        path: "/films/first.mp4".to_owned(),
    });
    let first = desk.content();
    desk.edit(EditorCommand::RelinkMediaSource {
        media: desk.film,
        path: "/films/second.mp4".to_owned(),
    });
    desk.renew(Some(content(12.0)));
    desk.undo();
    assert_eq!(desk.source().asset_path(), Some("/films/first.mp4"));
    assert_eq!(
        (desk.content(), desk.source().duration()),
        (first, seconds(20.0))
    );
}

/// Две ветки застали один и тот же файл порознь: после их слияния он такой, каким его видели позже.
#[test]
fn branches_that_both_saw_it_agree_on_the_later_look() {
    let base = desk();
    let see = || {
        let mut own = Desk {
            editor: EditorController::new(base.editor.document().clone()),
            ..desk()
        };
        own.renew(Some(content(20.0)));
        own.editor.document().clone()
    };
    let (earlier, later) = (see(), see());
    let key = |document: &Project| document.media_source(base.film).unwrap().content_key();
    assert_ne!(key(&earlier), key(&later));
    for (ours, theirs) in [(&earlier, &later), (&later, &earlier)] {
        let base = base.editor.document();
        let merged = Sides { base, ours, theirs }.merge(&Default::default());
        assert_eq!(key(&merged.unwrap()), key(&later));
    }
}

/// Примета файла, в котором лежит это.
fn mark(content: &str) -> ContentMark {
    let folder = TempDir::new("content-of-a-source");
    let file = folder.file("film.mp4");
    std::fs::write(&file, content).unwrap();
    ContentMark::at(&file).unwrap()
}

impl Desk {
    /// Так примету старого проекта дописывает служба.
    fn recognize(&mut self, mark: ContentMark) {
        let media = self.film;
        let stand = self
            .editor
            .standpoint(Author::OWNER, self.editor.revision());
        let prepared = stand.unwrap().prepare(Place::MAIN, &[], |batch| {
            batch.take(EditorCommand::RecognizeMediaSource { media, mark })?;
            Ok::<_, CommandError>(())
        });
        let (ready, ()) = prepared.unwrap();
        let released = self.editor.release_beside_history(ready, &Signature::OWNER);
        released.unwrap();
    }

    fn known(&self) -> [Option<ContentMark>; 2] {
        let source = self.source();
        [source.content_mark(), source.first_content_mark()]
    }
}

/// Примета дописана старому проекту: он тот же, сохранять нечего, и посчитанное по файлу верно. Отмена правок её не трогает, а известную вторым взглядом не сменить.
#[test]
fn an_old_project_learns_the_content_of_its_file_silently() {
    let mut desk = desk();
    assert_eq!(desk.known(), [None; 2]);
    desk.trim_to(3.0);
    let content = desk.content();
    let (film, other) = (mark("film"), mark("other"));
    desk.recognize(film);
    assert_eq!(desk.known(), [Some(film); 2]);
    assert_eq!(desk.content(), content);
    desk.undo();
    assert_eq!(desk.known(), [Some(film); 2]);
    desk.redo();
    assert_eq!(desk.known(), [Some(film); 2]);
    desk.recognize(other);
    assert_eq!(desk.known(), [Some(film); 2]);
    let untouched = self::desk();
    let mut seen = self::desk();
    seen.recognize(film);
    assert_eq!(seen.editor.document(), untouched.editor.document());
    assert_eq!(seen.editor.has_unsaved(), Some(false));
}

/// Файл переписали: нынешняя примета новая, а каким его увидели впервые, помнят. Прочесть не вышло — нынешнюю не знают. И то и другое переживает отмену и файл проекта.
#[test]
fn another_content_is_remembered_beside_the_first_one() {
    let mut desk = desk();
    let (film, other) = (mark("film"), mark("other"));
    desk.recognize(film);
    desk.trim_to(3.0);
    desk.renew(Some(content(20.0).with_mark(Some(other))));
    assert_eq!(desk.known(), [Some(other), Some(film)]);
    desk.undo();
    assert_eq!(desk.known(), [Some(other), Some(film)]);
    let written = crate::project_file::encode(desk.editor.document()).unwrap();
    let read = crate::project_file::decode(&written).unwrap();
    let source = read.media_source(desk.film).unwrap();
    assert_eq!(source.content_mark(), Some(other));
    assert_eq!(source.first_content_mark(), Some(film));
    desk.renew(None);
    assert_eq!(desk.known(), [None, Some(film)]);
    desk.renew(Some(content(20.0).with_mark(Some(film))));
    assert_eq!(desk.known(), [Some(film); 2]);
}

/// Указали другой файл: что в нём, ещё не знают. Отмена возвращает прежний вместе с приметой.
#[test]
fn a_relinked_file_is_unknown_until_it_is_read() {
    let mut desk = desk();
    let film = mark("film");
    desk.recognize(film);
    desk.edit(EditorCommand::RelinkMediaSource {
        media: desk.film,
        path: "/films/moved.mp4".to_owned(),
    });
    assert_eq!(desk.known(), [None, Some(film)]);
    desk.undo();
    assert_eq!(desk.known(), [Some(film); 2]);
}

/// Старый проект: файл переписали раньше, чем успели на него посмотреть. Посчитанное в нём точно не об этом видео, и это помнит и файл проекта. А переехавшему верят.
#[test]
fn a_file_rewritten_before_the_first_look_was_another_one() {
    let other = mark("other");
    let mut desk = desk();
    assert_eq!(desk.source().made_from(None), MadeFrom::Unknown);
    desk.renew(Some(content(20.0).with_mark(Some(other))));
    assert_eq!(desk.known(), [Some(other), None]);
    assert_eq!(desk.source().made_from(None), MadeFrom::Former);
    assert_eq!(desk.source().made_from(Some(other)), MadeFrom::Current);
    let written = crate::project_file::encode(desk.editor.document()).unwrap();
    let read = crate::project_file::decode(&written).unwrap();
    let source = read.media_source(desk.film).unwrap();
    assert_eq!(source.made_from(None), MadeFrom::Former);

    let mut moved = self::desk();
    moved.edit(EditorCommand::RelinkMediaSource {
        media: moved.film,
        path: "/films/moved.mp4".to_owned(),
    });
    moved.renew(Some(content(20.0).with_mark(Some(other))));
    assert_eq!(moved.known(), [Some(other); 2]);
    assert_eq!(moved.source().made_from(None), MadeFrom::Current);
}
