//! Правила документа после правок: принятое сохраняется и открывается равным, а неверное не принимается.
use super::{
    dice::*,
    pairs::{graphic_with_a_look, met, scene},
    *,
};
use crate::model::{
    clip_style::{ClipStyle, StyleEdit},
    keyframe::Bend,
    knowledge::Knowledge,
    mask::{MaskOwner, MaskShape, MaskTemplate, MaskVector},
    project::{
        ClipFades, GapPolicy, LinkPolicy, MaskEdit, NewRow, NewTrackPlace, PlaceAxes, Rule,
        rules::tests::spoiled,
    },
};

/// Без проверки каждый такой документ был бы принят, а файл его испортил бы: не открылся бы или открылся другим.
#[test]
fn what_the_rules_refuse_does_not_survive_a_file() {
    // Файл читает и то, что правка сделать не вправе: иначе старый проект не открылся бы.
    let kept = [
        Rule::SpotTaken,
        Rule::LayerOnMainTrack,
        Rule::NumberNotIssued,
    ];
    for (rule, before, after) in spoiled() {
        assert_eq!(
            reopened(&before).as_ref(),
            Ok(&before),
            "{rule:?}: верный документ"
        );
        // Круг вложенных монтажей записать и вовсе нельзя: чтение спускалось бы по нему без конца.
        if rule == Rule::CompoundInItself {
            continue;
        }
        let survives = reopened(&after).as_ref() == Ok(&after);
        assert_eq!(survives, kept.contains(&rule), "{rule:?}");
    }
}

fn refused(test: &mut TestDocument, command: EditorCommand) -> Rule {
    let before = test.controller.confirmed_document().clone();
    let revision = test.controller.revision();
    let refused = test.controller.apply(command);
    assert_eq!(*test.controller.confirmed_document(), before);
    assert_eq!(test.controller.revision(), revision);
    assert!(!test.controller.can_undo(), "отказ истории не касается");
    match refused {
        Err(CommandError::Broken(breach)) => breach.rule,
        other => panic!("ожидали нарушенное правило, пришло {other:?}"),
    }
}

/// Команда переноса занятости места не смотрит: её смотрит проверка итога.
#[test]
fn a_clip_does_not_land_on_another_one() {
    let mut test = test_document();
    let (clip, track) = (test.video_clip, test.video_track);
    let split = EditorCommand::SplitClips {
        clips: vec![clip],
        at: seconds(2.0),
        links: LinkPolicy::IgnoreLinks,
    };
    test.controller = Viewer::new({
        apply_ok(&mut test.controller, split);
        test.controller.confirmed_document().clone()
    });
    let right = test.controller.document().tracks()[0].clips()[1].id();
    let over = EditorCommand::MoveClip {
        clip: right,
        to_track: track,
        start: seconds(1.0),
    };
    assert_eq!(refused(&mut test, over), Rule::SpotTaken);
    // Посреди пакета клипы вправе наложиться: меняются местами они по одному.
    let swap = [(right, 0.0), (clip, 2.0)].map(|(clip, start)| EditorCommand::MoveClip {
        clip,
        to_track: track,
        start: seconds(start),
    });
    apply_ok(&mut test.controller, EditorCommand::Group(swap.into()));
    let starts = [clip, right].map(|id| test.controller.document().clip(id).unwrap().start());
    assert_eq!(starts, [seconds(2.0), Time::ZERO]);
}

#[test]
fn a_style_that_is_not_a_number_is_refused() {
    let mut test = test_document();
    let style = ClipStyle {
        opacity: f32::NAN,
        ..ClipStyle::default()
    };
    let clip = test.video_clip;
    let command = EditorCommand::SetClipStyle { clip, style };
    assert_eq!(refused(&mut test, command), Rule::NotANumber);
}

/// Слой эффектов на самой нижней дорожке ничего бы не менял.
#[test]
fn a_layer_does_not_go_under_everything() {
    let mut test = test_document();
    let layer = EditorCommand::AddEffectLayer {
        effect: crate::model::effects::BuiltInEffect::GaussianBlur.into(),
        range: range(5.0, 6.0),
        place: crate::model::project::MediaPlace::NewTrack(NewTrackPlace::Above(test.video_track)),
    };
    // Под слоем обязано что-то лежать, поэтому он приходит на время ролика.
    let layer = match layer {
        EditorCommand::AddEffectLayer { effect, place, .. } => EditorCommand::AddEffectLayer {
            effect,
            range: range(0.0, 1.0),
            place,
        },
        other => other,
    };
    apply_ok(&mut test.controller, layer);
    test.controller = Viewer::new(test.controller.confirmed_document().clone());
    let layer = clips_where(test.controller.document(), |clip| clip.is_adjustment())[0];
    let command = EditorCommand::MoveClip {
        clip: layer,
        to_track: test.video_track,
        start: seconds(6.0),
    };
    assert_eq!(refused(&mut test, command), Rule::LayerOnMainTrack);
}

/// Титр положили на дорожку его же пары. Файл связи одной дорожки не хранит, поэтому кончается она сразу, на глазах.
#[test]
fn a_link_ends_when_its_clips_meet_on_one_track() {
    let mut test = test_document();
    let title = clips_where(test.controller.document(), |clip| {
        clip.text_presentation().is_some()
    })[0];
    let lifted = EditorCommand::MoveToNewTrack(NewRow {
        kind: TrackKind::Text,
        place: NewTrackPlace::Above(test.text_track),
        clips: vec![(title, seconds(4.0))],
    });
    let spec = ClipSpec::text("Other", "Other", range(0.0, 2.0));
    apply_ok(&mut test.controller, EditorCommand::ConnectClip { spec });
    apply_ok(&mut test.controller, lifted);
    let titles = clips_where(test.controller.document(), |clip| {
        clip.text_presentation().is_some()
    });
    let link = EditorCommand::LinkClips {
        clips: titles.clone(),
    };
    apply_ok(&mut test.controller, link);
    let other = *titles.iter().find(|clip| **clip != title).unwrap();
    let home = test.controller.document().track_of_clip(other).unwrap();
    let meet = EditorCommand::MoveClip {
        clip: title,
        to_track: home.id(),
        start: seconds(4.0),
    };
    apply_ok(&mut test.controller, meet);
    let document = test.controller.confirmed_document();
    assert_eq!(document.clip(title).unwrap().link(), None);
    assert_eq!(reopened(document).as_ref(), Ok(document));
    test.controller.undo().unwrap();
    assert!(
        test.controller.document().has_link(title),
        "отмена вернула и связь"
    );
}

/// Маркеры разной частоты кадров: понижение законно, а новый в занятый кадр не встаёт.
#[test]
fn close_markers_stay_after_the_rate_is_lowered() {
    let mut test = test_document();
    let rate = |frames| EditorCommand::EditProjectSettings {
        edits: vec![SettingsEdit::FrameRate(FrameRate::new(frames, 1).unwrap())],
    };
    apply_ok(&mut test.controller, rate(50));
    for at in [0.0, 0.02] {
        let at = seconds(at);
        apply_ok(&mut test.controller, EditorCommand::AddMarker { at });
    }
    apply_ok(&mut test.controller, rate(25));
    let document = test.controller.confirmed_document();
    assert_eq!(document.markers().len(), 2);
    assert_eq!(reopened(document).as_ref(), Ok(document));
}

/// Проект со старым наложением открыт таким, и чинить его ни одна правка не бралась: она о нём молчит.
#[test]
fn an_old_breach_does_not_block_other_edits() {
    let (_, _, overlaid) = spoiled()
        .into_iter()
        .find(|(rule, ..)| *rule == Rule::SpotTaken)
        .unwrap();
    let mut controller = Viewer::new(overlaid);
    let clip = clips_where(controller.document(), |_| true)[2];
    let turn = EditorCommand::EditClipStyle {
        clip,
        edits: vec![crate::model::clip_style::StyleEdit::Stabilize(true)],
    };
    apply_ok(&mut controller, turn);
    let delete = EditorCommand::DeleteClips {
        clips: vec![clip],
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    };
    apply_ok(&mut controller, delete);
}

/// Чтобы избавиться от старого наложения, клипы режут и вырезают из них кусок. Пары у разрезанных уже другие, а
/// наложенного не прибавилось; прибавить его по-прежнему нельзя.
#[test]
fn an_old_overlap_may_be_cut_but_not_made_longer() {
    let spoiled = spoiled().into_iter();
    let mut spoiled = spoiled.filter(|(rule, ..)| *rule == Rule::SpotTaken);
    let mut controller = Viewer::new(spoiled.next().unwrap().2);
    let main = controller.document().main_track().unwrap();
    let clips = |document: &Project| -> Vec<ClipId> {
        let clips = document.track(main).unwrap().clips();
        clips.iter().map(|clip| clip.id()).collect()
    };
    // Первый клип стоит на 0–4 с, второй на 2–6 с.
    for clip in clips(controller.document()) {
        let split = EditorCommand::SplitClips {
            clips: vec![clip],
            at: seconds(3.0),
            links: LinkPolicy::IgnoreLinks,
        };
        apply_ok(&mut controller, split);
    }
    let cut = EditorCommand::RemoveRanges {
        ranges: vec![range(2.5, 3.0)],
        gap: GapPolicy::Keep,
        spared: Vec::new(),
    };
    apply_ok(&mut controller, cut);
    let document = controller.confirmed_document().clone();
    assert_eq!(reopened(&document).as_ref(), Ok(&document));
    let last = *clips(&document).last().unwrap();
    let deeper = EditorCommand::MoveClip {
        clip: last,
        to_track: main,
        start: seconds(1.0),
    };
    let refused = controller.apply(deeper).unwrap_err();
    let CommandError::Broken(breach) = refused else {
        panic!("наложения стало больше: {refused:?}");
    };
    assert_eq!(breach.rule, Rule::SpotTaken);
}

/// Клип с силуэтом копируют две команды: стоп-кадр и титр за предметом. Номера масок у копии свои, иначе проект больше не
/// открылся бы.
#[test]
fn a_copy_gets_its_own_silhouette() {
    let add = |test: &mut TestDocument, owner, template| {
        let edit = MaskEdit::Add { owner, template };
        let clip = test.video_clip;
        apply_ok(
            &mut test.controller,
            EditorCommand::EditClipMask { clip, edit },
        );
    };
    let ellipse = || MaskTemplate::centered(MaskShape::Ellipse, (1920.0, 1080.0));
    let opens = |test: &TestDocument| {
        let document = test.controller.confirmed_document();
        assert_eq!(document.breaches(), []);
        assert_eq!(reopened(document).as_ref(), Ok(document));
    };

    let mut test = test_document();
    add(&mut test, MaskOwner::Silhouette, ellipse());
    let freeze = EditorCommand::FreezeFrame {
        clip: test.video_clip,
        at: seconds(1.0),
        duration: seconds(1.0),
        links: LinkPolicy::IgnoreLinks,
    };
    apply_ok(&mut test.controller, freeze);
    opens(&test);

    let mut test = test_document();
    add(&mut test, MaskOwner::Silhouette, ellipse());
    let clip = test.controller.document().clip(test.video_clip).unwrap();
    let object = MaskTemplate::cut_out(shown_object(clip));
    add(&mut test, MaskOwner::Clip, object);
    let clip = test.controller.document().clip(test.video_clip).unwrap();
    let behind = EditorCommand::PutTitleBehind {
        clip: test.video_clip,
        mask: clip.masks().masks()[0].id(),
        text: "Behind".to_owned(),
    };
    apply_ok(&mut test.controller, behind);
    opens(&test);
}

/// Звук затихал две секунды, а клип укоротили до одной. Растянут обратно — затихание вернётся, и файл этого не забывает.
#[test]
fn a_fade_longer_than_its_clip_survives_a_file() {
    let mut test = test_document();
    let clip = test.audio_clip;
    let fades = ClipFades::new(Time::ZERO, seconds(2.0));
    apply_ok(
        &mut test.controller,
        EditorCommand::SetClipFades { clip, fades },
    );
    let trim = |at| EditorCommand::TrimClip {
        clip,
        edge: ClipEdge::End,
        at: seconds(at),
    };
    apply_ok(&mut test.controller, trim(1.0));
    let document = test.controller.confirmed_document();
    let opened = reopened(document).unwrap();
    assert_eq!(opened, *document);
    let faded = |document: &Project| document.clip(clip).unwrap().fades().fade_out();
    assert_eq!(faded(&opened), seconds(1.0));
    let mut controller = Viewer::new(opened);
    apply_ok(&mut controller, trim(4.0));
    assert_eq!(faded(controller.document()), seconds(2.0));
}

/// В виде графики титр ведут по пути, а в основе его осям дают по своей дорожке. Файл помнит что-то одно, поэтому и у вида
/// остаётся одно: то, что в нём сделали.
#[test]
fn a_look_keeps_one_way_to_move() {
    let scene = scene();
    let (document, [base, look]) = graphic_with_a_look(&scene);
    let clip = scene.title;
    let point = |at, x| EditorCommand::SetClipPathPoint {
        clip,
        at: seconds(at),
        place: MaskVector::new(x, 0.0),
        bend: Bend::default(),
    };
    let apart = EditorCommand::SetClipPlaceAxes {
        clip,
        axes: PlaceAxes::Apart,
    };
    let moves = |document: &Project| {
        let seen = document.seen_from(look, &Knowledge::default()).unwrap();
        let clip = seen.clip(clip).unwrap();
        let style = clip.evaluated_style_at(clip.key_on_timeline(seconds(1.0)));
        (style.pos_x, clip.style().separate_axes)
    };
    // Подряд у одного автора: у основы был путь, у вида он стал другим, а потом оси основы развели.
    let mut editor = EditorController::new(document.clone());
    let edits = [
        (base, point(0.0, 0.0)),
        (base, point(1.0, 100.0)),
        (look, point(1.0, 300.0)),
        (base, apart.clone()),
    ];
    for (place, edit) in edits {
        editor.apply(place, edit).unwrap();
    }
    let done = editor.confirmed_document();
    assert_eq!(moves(done), (300.0, false));
    assert_eq!(done.breaches(), []);
    assert_eq!(reopened(done).as_ref(), Ok(done));
    // То же двое порознь.
    let merged = met(&document, [(look, point(1.0, 300.0)), (base, apart)]).unwrap();
    assert_eq!(moves(&merged), (300.0, false));
    assert_eq!(merged.breaches(), []);
    assert_eq!(reopened(&merged).as_ref(), Ok(&merged));
}

/// Развести оси, оставив путь, вправе только [`EditorCommand::SetClipPlaceAxes`]: она переносит ключи.
#[test]
fn axes_are_not_split_over_a_path() {
    let mut test = test_document();
    let clip = test.video_clip;
    let point = EditorCommand::SetClipPathPoint {
        clip,
        at: seconds(1.0),
        place: MaskVector::new(40.0, 0.0),
        bend: Bend::default(),
    };
    apply_ok(&mut test.controller, point);
    test.controller = Viewer::new(test.controller.confirmed_document().clone());
    let edits = vec![StyleEdit::SeparateAxes(true)];
    let split = EditorCommand::EditClipStyle { clip, edits };
    assert_eq!(refused(&mut test, split), Rule::PathAndAxes);
}

/// Что бы ни приняли, файл возвращает это равным, а правила о нём молчат.
#[test]
fn random_accepted_documents_open_equal() {
    let mut accepted = 0;
    for run in runs() {
        let mut dice = Dice::new(run);
        let mut controller = Viewer::new(rich_document());
        for step in 0..60 {
            let place = random_place(&mut dice, controller.confirmed_document());
            let _ = controller.go_to(place);
            let Some(command) = random_command(&mut dice, controller.document()) else {
                continue;
            };
            let told = format!(
                "прогон {run}, шаг {step}, {:?}, {command:?}",
                controller.place()
            );
            if controller.apply(command).is_err() {
                continue;
            }
            accepted += 1;
            let document = controller.confirmed_document();
            assert_eq!(document.breaches(), [], "{told}");
            match reopened(document) {
                Ok(opened) if opened == *document => {}
                Ok(opened) => panic!("{told}: {}", told_apart(document, &opened)),
                Err(error) => panic!("{told}: {error}"),
            }
        }
        while controller.undo().unwrap().is_restored() {}
    }
    assert!(
        accepted > 100,
        "принято всего {accepted}: проверять было нечего"
    );
}
