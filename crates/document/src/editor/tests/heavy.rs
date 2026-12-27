//! Тяжёлое под общими указателями — таблицы цвета, клетки масок, контуры рисунков, найденные ведущие — в истории посчитано,
//! и каждое по одному разу.
use super::*;
use crate::editor::Author;
use crate::model::{
    creative::{EffectKind, EffectPlacement},
    ids::EffectId,
    keyframe::{KeyframeParameter, StyleParameter},
    knowledge::Knowledge,
    lead::KnobAddress,
    mask::{
        ClueSide, FixAction, FixFigure, FixStroke, MaskObject, ObjectClue, ObjectEdge, SeenCells,
    },
    project::LinkPolicy,
    shape::Shape,
    weight::Weight,
};
use color::{Domain, Lut, RawStage};
use figures::{Knot, Outlines, Piece, Rule, Track};
use std::sync::Arc;

/// Сторона куба и байты одной такой таблицы.
const SIDE: u32 = 33;
const TABLE: usize = (SIDE * SIDE * SIDE) as usize * size_of::<[f32; 3]>();

fn table(number: usize) -> Arc<Lut> {
    let colors = vec![[number as f32 / 1000.0, 0.5, 0.5]; (SIDE * SIDE * SIDE) as usize];
    let cube = RawStage {
        side: SIDE,
        domain: Domain::UNIT,
        colors,
    };
    Arc::new(Lut::new(format!("Look {number}"), None, Some(cube)).unwrap())
}

struct Graded {
    controller: Viewer,
    clip: ClipId,
    effect: EffectId,
}

impl Graded {
    fn within(bytes: usize) -> Self {
        let mut project = Project::new(ProjectSettings::default());
        let track = project.add_track(TrackKind::Text, "");
        let title = ClipSpec::text("Title", "Anna", range(0.0, 4.0));
        let clip = project.add_clip(track, title).unwrap();
        let limits = HistoryLimits {
            bytes,
            ..HistoryLimits::default()
        };
        let mut controller = Viewer::with_history(project, limits);
        let settings = LutSettings::new(table(0), LutInput::Screen);
        let command = EditorCommand::AddClipEffect {
            clip,
            kind: EffectKind::Lut(settings),
            placement: EffectPlacement::Last,
        };
        apply_ok(&mut controller, command);
        let known = controller.document().clip(clip).unwrap();
        let effect = known.effects().instances()[0].id();
        Self {
            controller,
            clip,
            effect,
        }
    }

    fn wear(&mut self, table: &Arc<Lut>) {
        let settings = LutSettings::new(Arc::clone(table), LutInput::Screen);
        let command = EditorCommand::SetClipEffectKind {
            clip: self.clip,
            effect: self.effect,
            kind: EffectKind::Lut(settings),
        };
        apply_ok(&mut self.controller, command);
    }

    fn size(&self) -> HistorySize {
        self.controller.history_size()
    }
}

/// Каждая правка приносит новую таблицу: предел памяти действует, и лишние состояния забыты.
#[test]
fn new_colour_tables_fill_the_history() {
    const KEPT: usize = 5;
    let mut graded = Graded::within(KEPT * TABLE + TABLE / 2);
    for number in 1..=20 {
        graded.wear(&table(number));
    }
    let size = graded.size();
    assert_eq!(size.states, KEPT, "{size:?}");
    assert!((KEPT * TABLE..KEPT * TABLE + TABLE / 2).contains(&size.bytes));
    for _ in 1..KEPT {
        graded.controller.undo().unwrap();
    }
    assert!(!graded.controller.can_undo());
}

/// Перебирает двадцать таблиц и отвечает, сколько из них ещё держит редактор.
fn held_after_trying(graded: &mut Graded) -> usize {
    let tables: Vec<_> = (1..=20).map(table).collect();
    for table in &tables {
        graded.wear(table);
    }
    let held = tables.iter().filter(|table| Arc::strong_count(table) > 1);
    held.count()
}

/// Окно правит одно, и спросить о прежних версиях некому. Таблицу примерили и отменили — держит её только повтор последней.
#[test]
fn a_lone_window_holds_only_its_history() {
    let mut graded = Graded::within(HistoryLimits::default().bytes);
    let before = graded.size().bytes;
    let tables: Vec<_> = (1..=20).map(table).collect();
    for table in &tables {
        graded.wear(table);
        graded.controller.undo().unwrap();
    }
    let held = tables.iter().filter(|table| Arc::strong_count(table) > 1);
    assert_eq!(held.count(), 1);
    let bytes = graded.size().bytes - before;
    assert!((TABLE..TABLE * 3 / 2).contains(&bytes), "{bytes}");
}

/// Пока к документу подключён кто-то ещё, помнят и версии, но предел памяти один на всё, и показанное число — правда. Он
/// отключился — и версии больше ничего не держат.
#[test]
fn versions_and_history_share_one_limit() {
    const KEPT: usize = 5;
    let mut graded = Graded::within(KEPT * TABLE + TABLE / 2);
    let alone = graded.size().bytes;
    graded.controller.editor_mut().share();
    let first = graded.controller.revision();
    graded.wear(&table(100));
    let client = Author::new(1);
    assert!(graded.controller.standpoint(client, first).is_some());
    let shared = graded.size().bytes;
    assert!(
        (TABLE..TABLE * 3 / 2).contains(&(shared - alone)),
        "одну таблицу держат обе, а посчитана она раз: {alone} → {shared}"
    );
    let held = held_after_trying(&mut graded);
    let size = graded.size();
    assert!(size.bytes <= KEPT * TABLE + TABLE / 2, "{size:?}");
    assert_eq!(held, KEPT, "отмена не уступила версиям: {size:?}");
    assert_eq!(size.states, KEPT);
    let editor = graded.controller.editor_mut();
    let before_last = editor.records().revisions().rev().nth(1).unwrap();
    assert!(editor.standpoint(client, before_last).is_some());
    editor.stop_sharing();
    assert!(editor.standpoint(client, before_last).is_none());
    assert!(editor.standpoint(client, editor.revision()).is_some());
    for _ in 1..KEPT {
        graded.controller.undo().unwrap();
    }
    assert!(!graded.controller.can_undo());
}

/// Одна таблица остаётся одной, сколько бы раз клип с ней ни правили, ни копировали и ни возвращали к прежней.
#[test]
fn one_table_is_counted_once() {
    let mut graded = Graded::within(HistoryLimits::default().bytes);
    let clip = graded.clip;
    for turn in 1..=30_u8 {
        let mut style = graded
            .controller
            .document()
            .clip(clip)
            .unwrap()
            .style()
            .clone();
        style.opacity = f32::from(turn);
        apply_ok(
            &mut graded.controller,
            EditorCommand::SetClipStyle { clip, style },
        );
    }
    let split = EditorCommand::SplitClips {
        clips: vec![clip],
        at: seconds(2.0),
        links: LinkPolicy::PreserveLinks,
    };
    apply_ok(&mut graded.controller, split);
    let bytes = graded.size().bytes;
    assert!((TABLE..TABLE * 3 / 2).contains(&bytes), "{bytes}");

    // Копия нетронутого клипа держит ту же таблицу: нового в документе только сам клип.
    let before = graded.controller.confirmed_document();
    let mut copied = before.clone();
    let fragment = copied.copy_clip_fragment(&[clip]).unwrap();
    let links = LinkPolicy::PreserveLinks;
    copied
        .paste_clip_fragment(&fragment, seconds(20.0), links)
        .unwrap();
    assert!(copied.weight_apart(before).parts.is_empty());

    let [first, second] = [table(1), table(2)];
    for _ in 0..10 {
        graded.wear(&first);
        graded.wear(&second);
    }
    let added = graded.size().bytes - bytes;
    assert!((2 * TABLE..TABLE * 5 / 2).contains(&added), "{added}");
    // Отменённое и забытое новой правкой больше не занимает ничего.
    for _ in 0..20 {
        graded.controller.undo().unwrap();
    }
    let marker = EditorCommand::AddMarker { at: seconds(1.0) };
    apply_ok(&mut graded.controller, marker);
    let left = graded.size().bytes - bytes;
    assert!(left < TABLE / 2, "{left}");
}

/// Клетки поправленной маски, контуры рисунка и найденная ведущая тоже в счёте.
#[test]
fn everything_heavy_is_counted() {
    let mut project = Project::new(ProjectSettings::default());
    let [first, second] = [0, 1].map(|_| {
        let track = project.add_track(TrackKind::Text, "");
        let title = ClipSpec::text("Title", "Anna", range(0.0, 4.0));
        project.add_clip(track, title).unwrap()
    });
    let nothing = Knowledge::default();
    let grown = |project: &Project, edit: &dyn Fn(&mut Project)| {
        let mut after = project.clone();
        edit(&mut after);
        let own = after.weight_apart(project);
        own.parts.iter().map(|part| part.bytes).sum::<usize>()
    };

    let turn = KeyframeParameter::Style(StyleParameter::Rotation);
    let address = |clip| KnobAddress { clip, knob: turn };
    let led = grown(&project, &|project| {
        let lead = project.usual_lead(address(first), address(second)).unwrap();
        project.lead_clip_knob(second, turn, Some(lead)).unwrap();
        project.tie_together(&nothing);
    });
    assert!(led > 0, "найденная ведущая");

    const CELLS: u32 = 64;
    let shape = SeenCells::new(CELLS, vec![0; (CELLS * CELLS) as usize]).unwrap();
    let mut object = MaskObject {
        shown_at: Time::ZERO,
        frame: None,
        clues: vec![ObjectClue {
            at: [0.5, 0.5],
            side: ClueSide::Object,
        }],
        reading: None,
        edge: ObjectEdge::default(),
        fixes: Vec::new(),
    };
    let stroke = FixStroke {
        action: FixAction::Add,
        figure: FixFigure::Brush { reach: 0.1 },
        points: vec![[0.2, 0.2]],
    };
    object.add_stroke(range(0.0, 1.0), shape, stroke);
    let shared = |part: &dyn Weight| {
        let mut found = Vec::new();
        part.note_shared(&mut found);
        found.iter().map(|part| part.bytes).sum::<usize>()
    };
    assert_eq!(shared(&object), (CELLS * CELLS) as usize, "клетки маски");

    const KNOTS: usize = 500;
    let knots = (0..KNOTS).map(|at| Knot {
        at: [at as f64, (at % 7) as f64],
        before: [0.0; 2],
        after: [0.0; 2],
        lifts: false,
    });
    let track = Track {
        knots: knots.collect(),
        is_closed: true,
    };
    let piece = Piece {
        tracks: vec![track],
        rule: Rule::Winding,
    };
    let (outlines, _) = Outlines::centered(vec![piece]).unwrap();
    let drawn = shared(&Shape::traced(outlines));
    assert!(
        drawn >= KNOTS * size_of::<Knot>(),
        "контуры рисунка: {drawn}"
    );
}
