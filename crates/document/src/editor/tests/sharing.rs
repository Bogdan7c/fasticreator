//! Соседние состояния документа держат неизменённое вместе: правка копирует только то, что изменила.
use super::*;
use crate::{
    editor::{FamilyEdit, history::HistoryLimits},
    model::{
        clip_style::StyleEdit,
        creative::{EffectKind, EffectPlacement},
        fixtures::{Fixture, FixtureId},
        keyframe::StyleParameter,
        knowledge::Knowledge,
        project::{Clip, ClipEdge, FrameEdit, GapPolicy, LinkPolicy, MaskEdit, Place, SequenceId},
        settings::FrameAspectPreset,
        shared::parts_copied,
    },
};
use effect_catalog::built_in;
use property::Id;
use std::num::NonZeroUsize;

fn thousands_of_clips() -> Viewer {
    let project = Fixture::load(FixtureId::ManyClips).into_project();
    assert!(project.clip_count() > 3000, "монтаж мал для такой проверки");
    Viewer::new(project)
}

/// Дорожки и клипы, которые правка отделила от прежнего состояния. Заодно проверяет главное: отделена значит
/// изменена, иначе поиск изменённого обходил бы лишнее.
fn parted(before: &Project, after: &Project) -> (usize, usize) {
    let mut parted = (0, 0);
    for (sequence, montage) in after.sequences() {
        let Some(old) = before.montage(sequence) else {
            continue;
        };
        for track in montage.tracks() {
            let known = old.tracks().iter().find(|known| known.id() == track.id());
            let Some(known) = known.filter(|known| !known.is_same(track)) else {
                continue;
            };
            assert_ne!(known, track, "дорожку скопировали зря");
            parted.0 += 1;
            for clip in track.clips() {
                match known.clip(clip.id()) {
                    Some(known) if known.is_same(clip) => {}
                    Some(known) => {
                        assert_ne!(known, clip, "клип скопировали зря");
                        parted.1 += 1;
                    }
                    None => parted.1 += 1,
                }
            }
        }
    }
    parted
}

fn effect(name: &str) -> EffectKind {
    let effect = built_in::effect(Id::new(name).unwrap()).unwrap();
    EffectKind::Catalog(effect_catalog::Settings::new(std::sync::Arc::clone(effect)))
}

/// В другом формате правка раскладывает заново только свой клип — и в хранимом документе, и в показанном. Ползунок ведут именно там, глядя на
/// вертикальный кадр.
#[test]
fn an_edit_in_another_format_lays_out_one_clip_out_of_thousands() {
    let mut controller = thousands_of_clips();
    let add = FrameEdit::Add {
        size: FrameAspectPreset::Portrait.frame_size(),
        name: String::new(),
    };
    let added = apply_ok(&mut controller, EditorCommand::Frames(add));
    let DocumentChange::FormatAdded { format } = added else {
        panic!("формат не появился: {added:?}");
    };
    controller.wear_format(Some(format)).unwrap();
    let clip = controller.document().tracks()[0].clips()[1500].id();
    for step in 1..=4_u8 {
        let mut style = controller.document().clip(clip).unwrap().style().clone();
        style.opacity = 90.0 - f32::from(step);
        style.pos_x += 10.0;
        let command = EditorCommand::SetClipStyle { clip, style };
        let stored = controller.confirmed_document().clone();
        let shown = controller.document().clone();
        let copied = parts_copied(|| drop(apply_ok(&mut controller, command)));
        assert_eq!(parted(&stored, controller.confirmed_document()), (1, 1));
        let mut now = controller.document().tracks().iter().zip(shown.tracks());
        let laid_anew = now.try_fold(0, |known, (now, was)| {
            let pairs = now.clips().iter().zip(was.clips());
            (now.clips().len() == was.clips().len())
                .then(|| known + pairs.filter(|(now, was)| !now.is_same(was)).count())
        });
        assert_eq!(laid_anew, Some(1), "шаг {step}: разложено заново");
        assert!(copied < 60, "шаг {step}: скопировано частей {copied}");
    }
}

#[test]
fn an_edit_of_one_clip_copies_one_clip_out_of_thousands() {
    let mut controller = thousands_of_clips();
    let clip = controller.document().tracks()[0].clips()[1500].clone();
    let (id, middle) = (
        clip.id(),
        Time::from_ticks((clip.start().ticks() + clip.end().ticks()) / 2),
    );
    let links = LinkPolicy::PreserveLinks;
    let mut style = clip.style().clone();
    style.opacity = 40.0;
    let mask = MaskEdit::Add {
        owner: crate::model::mask::MaskOwner::Clip,
        template: crate::model::mask::MaskTemplate::whole_picture(0.5),
    };
    // Команда и сколько клипов она меняет на самом деле.
    let edits = [
        (EditorCommand::SetClipStyle { clip: id, style }, 1),
        (
            EditorCommand::AddClipEffect {
                clip: id,
                kind: effect("correction"),
                placement: EffectPlacement::Last,
            },
            1,
        ),
        (
            EditorCommand::EditClipMask {
                clip: id,
                edit: mask,
            },
            1,
        ),
        // Половин две, но левая — прежний клип.
        (
            EditorCommand::SplitClips {
                clips: vec![id],
                at: middle,
                links,
            },
            2,
        ),
        (
            EditorCommand::TrimClip {
                clip: id,
                edge: ClipEdge::End,
                at: Time::from_ticks((clip.start().ticks() + middle.ticks()) / 2),
            },
            1,
        ),
        (
            EditorCommand::DeleteClips {
                clips: vec![id],
                gap: GapPolicy::Keep,
                links,
            },
            0,
        ),
    ];
    for (command, changed) in edits {
        let words = format!("{command:?}").chars().take(60).collect::<String>();
        let before = controller.document().clone();
        let copied = parts_copied(|| drop(apply_ok(&mut controller, command)));
        assert_eq!(
            parted(&before, controller.document()),
            (1, changed),
            "{words}"
        );
        // Монтаж, дорожка, клип и списки рядом с ними, а не тысячи клипов, вернувшихся потом на место.
        assert!(copied < 12, "{words}: скопировано частей {copied}");
    }
    // Маркер клипов не касается вовсе.
    let before = controller.document().clone();
    apply_ok(&mut controller, EditorCommand::AddMarker { at: middle });
    assert_eq!(parted(&before, controller.document()), (0, 0));
}

/// Кадр за кадром ползунок меняет один клип, а отмена возвращает не равный документ, а тот самый.
#[test]
fn dragging_and_undoing_keep_the_rest_shared() {
    let mut controller = thousands_of_clips();
    let before = controller.document().clone();
    let clip = before.tracks()[0].clips()[7].id();
    controller.begin_gesture().unwrap();
    for step in 0..20 {
        let mut style = before.clip(clip).unwrap().style().clone();
        style.opacity = 10.0 + step as f32;
        let copied = parts_copied(|| {
            let command = EditorCommand::SetClipStyle { clip, style };
            controller.preview(command).unwrap();
        });
        assert!(copied < 6, "за кадр скопировано частей {copied}");
        assert_eq!(parted(&before, controller.document()), (1, 1));
    }
    controller.commit_gesture();
    let copied = parts_copied(|| drop(controller.undo().unwrap()));
    assert_eq!(copied, 0, "отмена берёт готовое состояние");
    assert_eq!(controller.document(), &before);
    assert_eq!(parted(&before, controller.document()), (0, 0));
}

/// Правка внутри графики не трогает монтаж, где она лежит, а правка снаружи — её содержимое.
#[test]
fn montages_are_shared_apart_from_each_other() {
    let mut test = test_document();
    let title = test.controller.document().tracks()[2].clips()[0].id();
    apply_ok(
        &mut test.controller,
        EditorCommand::Compound(crate::editor::CompoundEdit::Fold {
            clips: vec![title],
            links: LinkPolicy::PreserveLinks,
            center: None,
        }),
    );
    let compound = test.controller.document().compounds()[0].id();
    let inside = SequenceId::Compound(compound);
    let before = test.controller.document().clone();
    let mut style = edited_style(&test.controller, test.video_clip);
    style.rotation = 12.0;
    let clip = test.video_clip;
    apply_ok(
        &mut test.controller,
        EditorCommand::SetClipStyle { clip, style },
    );
    assert_eq!(parted(&before, test.controller.document()), (1, 1));

    test.controller.enter_sequence(inside).unwrap();
    let before = test.controller.document().clone();
    apply_ok(
        &mut test.controller,
        EditorCommand::EditClipText {
            clip: title,
            edit: TextEdit::Write("Other".to_owned()),
        },
    );
    let after = test.controller.document();
    let root = |project: &Project| project.montage(SequenceId::Root).unwrap().tracks().to_vec();
    // Снаружи новой стала только сама графика: ей рассказали, какой текст теперь внутри.
    let (before, after) = (root(&before), root(after));
    let same = before
        .iter()
        .zip(&after)
        .filter(|(own, now)| own.is_same(now));
    assert_eq!(same.count(), before.len() - 1);
}

/// Клипы, которые держатся за других, перепроверяют после каждой правки. Терять им нечего — копировать тоже.
#[test]
fn clips_that_lean_on_others_stay_shared() {
    let mut controller = thousands_of_clips();
    let row: Vec<_> = controller.document().tracks()[0].clips()[..3].to_vec();
    let [parent, child, edited] = [row[0].id(), row[1].id(), row[2].id()];
    apply_ok(
        &mut controller,
        EditorCommand::Family(FamilyEdit::SetParent {
            clip: child,
            parent: Some(parent),
            at: row[1].start(),
        }),
    );
    let before = controller.document().clone();
    opacity(&mut controller, edited, 30.0);
    assert_eq!(parted(&before, controller.document()), (1, 1));
    let known = before.clip(child).unwrap();
    assert!(known.is_same(controller.document().clip(child).unwrap()));
    // Звук и ведущие ручки перечитали, а документ остался тем же и в памяти.
    let settled = controller.document().clone();
    let copied = parts_copied(|| {
        let mut tied = settled.clone();
        tied.tie_together(&Knowledge::default());
        assert!(tied.is_same(&settled));
    });
    assert_eq!(copied, 0);
    // А потерянного родителя клип по-прежнему забывает.
    apply_ok(
        &mut controller,
        EditorCommand::DeleteClips {
            clips: vec![parent],
            gap: GapPolicy::Keep,
            links: LinkPolicy::IgnoreLinks,
        },
    );
    let orphan = controller.document().clip(child).unwrap();
    assert!(orphan.belonging().is_none());
}

/// Закрытую графику правят, не входя в неё, и соседнее при этом остаётся общим.
#[test]
fn an_edit_of_a_closed_graphic_copies_only_what_it_changed() {
    let mut controller = thousands_of_clips();
    let row = controller.document().tracks()[0].clips();
    let folded = row[..100].iter().map(Clip::id).collect();
    let inner = row[50].id();
    let fold = crate::editor::CompoundEdit::Fold {
        clips: folded,
        links: LinkPolicy::IgnoreLinks,
        center: None,
    };
    apply_ok(&mut controller, EditorCommand::Compound(fold));
    let compound = controller.document().compounds()[0].id();
    let before = controller.document().clone();
    let inside = Place::of(SequenceId::Compound(compound));
    let command = EditorCommand::EditClipStyle {
        clip: inner,
        edits: vec![StyleEdit::Number(StyleParameter::Rotation, 12.0)],
    };
    let copied = parts_copied(|| drop(controller.editor_mut().apply(inside, command).unwrap()));
    assert_eq!(parted(&before, controller.editor_mut().document()), (1, 1));
    assert!(copied < 12, "скопировано частей {copied}");
}

fn opacity(controller: &mut Viewer, clip: ClipId, opacity: f32) {
    let mut style = edited_style(controller, clip);
    style.opacity = opacity;
    apply_ok(controller, EditorCommand::SetClipStyle { clip, style });
}

/// Двести правок большого монтажа весят меньше, чем одна его копия.
#[test]
fn history_of_a_large_montage_weighs_as_much_as_its_edits() {
    let mut controller = thousands_of_clips();
    let clip = controller.document().tracks()[0].clips()[0].id();
    let whole = controller.history_size().bytes;
    // Три тысячи клипов — это мегабайты, и считать их история обязана.
    assert!(whole > 3000 * 1000, "{whole}");
    for step in 0..199 {
        opacity(&mut controller, clip, (step % 90) as f32);
    }
    let size = controller.history_size();
    assert_eq!(size.states, 200);
    assert!(size.bytes < whole * 5 / 2, "{} против {whole}", size.bytes);
}

/// Предел памяти забывает старое раньше предела числа, но последнюю правку отменить можно всегда.
#[test]
fn history_is_limited_by_memory_too() {
    let project = Fixture::load(FixtureId::ManyClips).into_project();
    let clip = project.tracks()[0].clips()[0].id();
    let whole = Viewer::new(project.clone()).history_size().bytes;
    let states = NonZeroUsize::new(200).unwrap();
    let undo_all = |bytes: usize| {
        let limits = HistoryLimits { states, bytes };
        let mut controller = Viewer::with_history(project.clone(), limits);
        for step in 0..100 {
            opacity(&mut controller, clip, step as f32);
        }
        let size = controller.history_size();
        let mut steps = 0;
        while controller.can_undo() {
            controller.undo().unwrap();
            steps += 1;
        }
        (steps, size)
    };
    let (all, size) = undo_all(usize::MAX);
    assert_eq!(all, 100);
    let edit = (size.bytes - whole) / 100;
    // Места — на документ и десять правок.
    let (some, size) = undo_all(whole + edit * 10 + edit / 2);
    assert_eq!(some, 10);
    assert!(size.bytes <= whole + edit * 11, "{size:?}");
    let (least, _) = undo_all(0);
    assert_eq!(least, 1, "последнюю правку отменить нельзя");
}

/// Новый проект открывается с той же историей, какую просили у прежнего.
#[test]
fn limits_outlive_the_document() {
    let limits = HistoryLimits {
        states: NonZeroUsize::new(3).unwrap(),
        ..HistoryLimits::default()
    };
    let test = test_document();
    let project = test.controller.document().clone();
    let mut controller = Viewer::with_history(Project::new(Default::default()), limits);
    controller.replace_document(project, DocumentOrigin::New);
    for step in 0..9 {
        opacity(&mut controller, test.video_clip, step as f32);
    }
    assert_eq!(controller.history_size().states, 3);
}
