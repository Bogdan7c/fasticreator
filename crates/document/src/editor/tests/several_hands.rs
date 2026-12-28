//! Несколько клиентов у одного документа.
use super::{
    pairs::{Scene, scene},
    *,
};
use crate::{
    editor::{Author, Conflict, HistoryOutcome, HistoryStep, Operation, Signature, Unprepared},
    model::{
        creative::EffectPlacement,
        difference::DocumentObject,
        dispute::{Part, Unit},
        effects::BuiltInEffect,
        keyframe::StyleParameter,
        project::{Clip, GapPolicy, LinkPolicy, Place},
        text::TextColor,
    },
};

mod gestures;
mod history;
mod late;
mod moved;
mod outside;
mod random;
mod remembering;
mod stale;
mod whole_ties;
mod whole_values;

const ANN: Author = Author::new(1);
const BOB: Author = Author::new(2);
const RED: TextColor = TextColor::rgba(255, 0, 0, 255);

/// Документ и двое, которые его правят.
struct Table {
    scene: Scene,
    editor: EditorController,
}

fn table() -> Table {
    let scene = scene();
    let editor = EditorController::new(scene.document.clone());
    Table { scene, editor }
}

fn by(author: Author) -> Signature {
    Signature::of(author)
}

impl Table {
    /// Правка от версии, которую автор видел. `reads` — на чём он построил решение.
    fn send_reading(
        &mut self,
        author: Author,
        expected: DocumentRevision,
        reads: &[Unit],
        commands: Vec<EditorCommand>,
    ) -> Result<CommandOutcome, Unprepared> {
        let stand = self.editor.standpoint(author, expected).unwrap();
        let (ready, ()) = stand.prepare(Place::MAIN, reads, |batch| {
            for command in &commands {
                batch.run(command.clone())?;
            }
            Ok::<_, CommandError>(())
        })?;
        Ok(self.editor.publish(ready, &by(author)).unwrap())
    }

    fn send(
        &mut self,
        author: Author,
        expected: DocumentRevision,
        command: EditorCommand,
    ) -> Result<CommandOutcome, Unprepared> {
        self.send_reading(author, expected, &[], vec![command])
    }

    fn conflict(
        &mut self,
        author: Author,
        expected: DocumentRevision,
        command: EditorCommand,
    ) -> Conflict {
        let before = self.editor.confirmed_document().clone();
        let refused = self.send(author, expected, command);
        assert_eq!(
            *self.editor.confirmed_document(),
            before,
            "отказ ничего не меняет"
        );
        match refused {
            Err(Unprepared::Conflict(conflict) | Unprepared::Overtaken { conflict, .. }) => {
                *conflict
            }
            other => panic!("ждали спора, а вышло {:?}", other.err()),
        }
    }

    fn edit(&mut self, author: Author, command: EditorCommand) {
        self.editor
            .apply_by(&by(author), Place::MAIN, command)
            .unwrap();
    }

    fn undo(&mut self, author: Author) -> HistoryOutcome {
        self.editor.undo_by(&by(author)).unwrap()
    }

    fn redo(&mut self, author: Author) -> HistoryOutcome {
        self.editor.redo_by(&by(author)).unwrap()
    }

    fn document(&self) -> &Project {
        self.editor.confirmed_document()
    }

    fn title(&self) -> &Clip {
        self.document().clip(self.scene.title).unwrap()
    }

    fn opacity(&self) -> f32 {
        self.title().style().opacity
    }

    fn rotation_of_video(&self) -> f32 {
        let video = self.document().clip(self.scene.video).unwrap();
        video.style().rotation
    }
}

fn delete(clip: ClipId) -> EditorCommand {
    EditorCommand::DeleteClips {
        clips: vec![clip],
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    }
}

fn unit(object: DocumentObject, part: &'static str) -> Unit {
    Unit {
        object,
        place: Place::MAIN,
        part: Part::Named(part),
    }
}

fn blurred(clip: ClipId) -> EditorCommand {
    EditorCommand::AddClipEffect {
        clip,
        kind: BuiltInEffect::GaussianBlur.into(),
        placement: EffectPlacement::Last,
    }
}

fn other_title(table: &Table) -> ClipId {
    let clips = table
        .document()
        .tracks()
        .iter()
        .flat_map(|track| track.clips());
    let mut titles = clips.filter(|clip| clip.text_presentation().is_some());
    titles
        .find(|clip| clip.id() != table.scene.title)
        .unwrap()
        .id()
}

fn unit_of_knob(clip: ClipId, parameter: StyleParameter) -> Unit {
    Unit {
        object: DocumentObject::Clip(clip),
        place: Place::MAIN,
        part: Part::Knob("", parameter.described().knob().id()),
    }
}
