//! Клип, который один правит, пока другой его увозит, сворачивает или обрезает.
use super::{
    super::pairs::{fold, key, lift, text, turn},
    *,
};
use crate::{
    editor::{Cause, HistoryOutcome},
    model::{
        keyframe::StyleParameter,
        project::{SequenceId, Track},
    },
};

/// Титр, где бы он ни лежал: в главном монтаже или уже внутри составного клипа.
fn title_anywhere(table: &Table) -> &Clip {
    let montages = table.document().sequences();
    let mut clips = montages.flat_map(|(_, montage)| montage.clips());
    clips.find(|clip| clip.id() == table.scene.title).unwrap()
}

fn words(clip: &Clip) -> &str {
    match clip.content() {
        ClipContent::Text { text } => text,
        _ => unreachable!("титр остаётся титром"),
    }
}

/// Анна свернула титр и передумала. Пока он лежал развёрнутым, Боб его переписал: повтор вернул бы прежний текст.
#[test]
fn folding_again_does_not_bring_back_the_old_clip() {
    let mut table = table();
    let title = table.scene.title;
    let effects = table.title().effects().instances().len();
    table.edit(ANN, fold(title));
    assert!(table.undo(ANN).is_restored());
    let long = TextEdit::Write("Bob wrote a long text".to_owned());
    table.edit(BOB, text(title, long));
    table.edit(BOB, blurred(title));
    let HistoryOutcome::Disputed(conflict) = table.redo(ANN) else {
        panic!("повтор свернул бы прежний титр");
    };
    let written = conflict.contested[0].written.as_ref();
    assert_eq!(written.unwrap().author, BOB);
    assert_eq!(words(table.title()), "Bob wrote a long text");
    assert_eq!(table.title().effects().instances().len(), effects + 1);
    assert!(table.undo(BOB).is_restored(), "своё Боб отменяет и дальше");
}

/// Титр Анны Боб унёс внутрь составного клипа. Отменить ей нечего: ответ «отменено» был бы неправдой.
#[test]
fn undo_does_not_say_done_about_a_folded_clip() {
    let mut table = table();
    let title = table.scene.title;
    for edit in [turn(title, StyleParameter::Opacity, 40.0), blurred(title)] {
        table.edit(ANN, edit);
        table.edit(BOB, fold(title));
        let inside = title_anywhere(&table).clone();
        assert!(matches!(table.undo(ANN), HistoryOutcome::Disputed(_)));
        assert_eq!(*title_anywhere(&table), inside);
        // Боб развернул — но писал он туда всё равно последним.
        assert!(table.undo(BOB).is_restored());
        assert!(matches!(table.undo(ANN), HistoryOutcome::Disputed(_)));
        table = super::table();
    }
}

/// Анна обрезала начало, Боб поставил ключ на кадр, который видит. Верни она начало — ключ оказался бы на другом кадре.
#[test]
fn a_key_set_after_a_trim_keeps_the_trim() {
    let mut table = table();
    let title = table.scene.title;
    let trim = EditorCommand::TrimClip {
        clip: title,
        edge: ClipEdge::Start,
        at: seconds(0.75),
    };
    let opacity = key(title, StyleParameter::Opacity, 1.0, 40.0);
    table.edit(ANN, trim.clone());
    table.edit(BOB, opacity.clone());
    let trimmed = table.document().clone();
    assert!(matches!(table.undo(ANN), HistoryOutcome::Disputed(_)));
    assert_eq!(*table.document(), trimmed);

    // То же от прежней версии: ключ ставили на кадр, который стоит теперь под другим числом.
    let mut table = super::table();
    let seen = table.editor.revision();
    table.send(BOB, seen, trim).unwrap();
    let conflict = table.conflict(ANN, seen, opacity);
    let clock = unit(DocumentObject::Clip(title), "clock");
    let contested = conflict.contested.iter();
    let mut contested = contested.filter(|one| one.current == clock);
    assert_eq!(contested.next().unwrap().cause, Cause::Written);
}

/// Титр лежал на дорожке один, и вместе с ним она ушла. Непрозрачности это не касается.
#[test]
fn undo_reaches_a_clip_that_left_its_track() {
    let mut table = table();
    let (title, track) = (table.scene.title, table.scene.text_track);
    let seen = table.editor.revision();
    table.edit(ANN, turn(title, StyleParameter::Opacity, 40.0));
    table.edit(BOB, lift(title, track, 6.0));
    assert!(table.document().track(track).is_none());
    assert!(table.undo(ANN).is_restored());
    assert_eq!(table.opacity(), 100.0);
    assert_eq!(table.title().start(), seconds(6.0));
    // И правка от версии, в которой титр ещё лежал на прежней дорожке.
    let turned = turn(title, StyleParameter::Rotation, 30.0);
    let refused = table.send(ANN, seen, turned).err();
    assert!(refused.is_none(), "{refused:?}");
    // А то, что переехавший клип отменяют вместе с его новой дорожкой, другому не мешает.
    assert!(table.undo(BOB).is_restored());
    assert_eq!(table.title().style().rotation, 30.0);
}

/// Титров в проекте ещё не было, и каждый видел, что дорожку для них заведут. Завёл её первый, а второму она уже готова.
#[test]
fn two_first_titles_share_the_new_track() {
    let scene = scene();
    let mut editor = EditorController::new(scene.document.clone());
    for title in [scene.title, scene.other_title] {
        editor.apply(Place::MAIN, delete(title)).unwrap();
    }
    let editor = EditorController::new(editor.confirmed_document().clone());
    let mut table = Table { scene, editor };
    let is_text = |track: &&Track| track.kind() == TrackKind::Text;
    assert_eq!(table.document().tracks().iter().filter(is_text).count(), 0);
    let title = |start| EditorCommand::ConnectClip {
        spec: ClipSpec::text("New", "New", range(start, start + 1.0)),
    };
    let seen = table.editor.revision();
    table.send(ANN, seen, title(1.0)).unwrap();
    table.send(BOB, seen, title(5.0)).unwrap();
    let tracks = table.document().tracks().iter().filter(is_text);
    let clips = tracks.map(|track| track.clips().len()).collect::<Vec<_>>();
    assert_eq!(clips, [2], "оба титра на одной дорожке");
    // Третий лёг бы на занятое время: ему и сейчас нужна своя дорожка, и видел он то же самое.
    table.send(BOB, seen, title(1.5)).unwrap();
    let tracks = table.document().tracks().iter().filter(is_text);
    assert_eq!(tracks.count(), 2);
}

/// Место на прежней дорожке клиент видел свободным, а его тем временем заняли. Новая дорожка вместо неё — уже другая правка.
#[test]
fn a_taken_place_is_still_a_conflict() {
    let mut table = table();
    let title = |start| EditorCommand::ConnectClip {
        spec: ClipSpec::text("New", "New", range(start, start + 1.0)),
    };
    let seen = table.editor.revision();
    table.send(ANN, seen, title(5.0)).unwrap();
    let conflict = table.conflict(BOB, seen, title(5.5));
    assert_eq!(conflict.contested[0].cause, Cause::Differs);
    let montage = table.document().montage(SequenceId::Root).unwrap();
    let new = montage.clips().filter(|clip| clip.start() == seconds(5.5));
    assert_eq!(new.count(), 0);
}
