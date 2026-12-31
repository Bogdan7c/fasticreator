//! Кадр, звук и видео из рабочей ветки: по её документу, под её правами и пока она есть.
use super::{
    exports::{TO_EXPORT, job_of, target, wait_for_start},
    frames::TO_SEE,
    sounds::{TO_HEAR, tone_of},
    *,
};
use crate::export::RunEvent;

/// Заводит ветку и правит в ней первый клип.
fn branch_with(program: &Program, bench: &Bench, command: &str, change: Value) -> VariantId {
    let made = program
        .act("make", "variant.make", json!({ "name": "Beside" }))
        .unwrap();
    let made: Variant = serde_json::from_value(made).unwrap();
    let clip = bench.document().tracks()[0].clips()[0].id().value();
    let mut input = change;
    input["clip"] = json!(format!("clip:{clip}"));
    edit_in(program, (made.id, made.revision), command, input);
    made.id
}

fn edit_in(
    program: &Program,
    (variant, expected): (VariantId, Revision),
    command: &str,
    input: Value,
) {
    let edit = json!({
        "operation": "beside",
        "place": { "variant": variant },
        "expected": expected,
        "commands": [{ "op": command, "input": input }],
    });
    match program.ask(Request::Edit(serde_json::from_value(edit).unwrap())) {
        ServerMessage::Receipt { .. } => {}
        other => panic!("ждали квитанции: {other:?}"),
    }
}

fn brightest(program: &Program, lease: &Lease) -> u8 {
    let pixels = program.bytes(lease);
    let colors = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| &pixel[..3]);
    colors.copied().max().unwrap()
}

/// В ветке прямоугольник спрятали. Кадр ветки чёрный, а кадр главной прежний, какую бы из них ни просили первой.
#[test]
fn a_frame_shows_the_variant_it_was_asked_from() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("watcher", &TO_SEE);
    let hidden = json!({ "look": { "opacity": 0.0 } });
    let beside = branch_with(&program, &bench, "clip.set_look", hidden);
    for variant in [beside, VariantId::MAIN, beside] {
        let place = Place::root(variant);
        let lease = program.lease_at("project.frame", json!({ "at": "1s" }), place);
        let lease = lease.unwrap();
        assert_eq!(lease.variant, variant);
        let is_dark = brightest(&program, &lease) < 2;
        assert_eq!(is_dark, variant == beside, "{variant:?}");
        program.ask(Request::Release { resource: lease.id });
    }
}

/// В ветке звук подрезали до первой секунды: дальше просить нечего, а в главной там по-прежнему тон.
#[test]
fn a_sound_is_heard_from_the_variant_it_was_asked_from() {
    let bench = Bench::new(tone_of(2));
    let rights = [&TO_HEAR[..], &[Right::EditDirectly]].concat();
    let program = bench.program("listener", &rights);
    let cut = json!({ "edge": "end", "at": "1s" });
    let beside = branch_with(&program, &bench, "clip.trim", cut);
    let loudest = |variant, first_frame| {
        let input = json!({ "first_frame": first_frame, "frames": 4_000 });
        let lease = program.lease_at("project.sound", input, Place::root(variant))?;
        assert_eq!(lease.variant, variant);
        let bytes = program.bytes(&lease);
        let samples = bytes.as_chunks::<4>().0.iter();
        let samples = samples.map(|own| f32::from_le_bytes(*own).abs());
        Ok::<_, Refusal>(samples.fold(0.0, f32::max))
    };
    assert!(loudest(beside, 20_000).unwrap() > 0.05);
    assert!(loudest(VariantId::MAIN, 60_000).unwrap() > 0.05);
    let beyond = loudest(beside, 60_000).unwrap_err();
    assert_eq!(beyond.code, RefusalCode::OutOfRange);
}

/// Видео пишут по документу ветки. Он у работы с собой: ветку убрали, а файл всё равно допишут.
#[test]
fn a_variant_is_exported_and_outlived() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("maker", &TO_EXPORT);
    let hidden = json!({ "look": { "opacity": 0.0 } });
    let beside = branch_with(&program, &bench, "clip.set_look", hidden);
    let frozen = bench
        .host
        .frozen(bench.host.project_turn(), beside)
        .unwrap();
    let (document, seen) = (frozen.document, frozen.revision);
    let input = json!({ "path": target(&bench, "beside.mp4"), "variant": beside });
    let job = job_of(&program.act("export", "export.video", input).unwrap());
    wait_for_start(&bench, 1);
    assert_eq!(bench.runner.script().started[0].project(), &document);
    assert_ne!(document, bench.document());
    let gone = json!({ "variant": beside, "at": seen });
    program.act("remove", "variant.remove", gone).unwrap();
    bench.runner.send(RunEvent::Finished);
    let done = program.wait_for_job(job, JobState::is_over);
    assert!(matches!(done.state, JobState::Done { .. }), "{done:?}");
    assert_eq!(done.input.unwrap().variant, beside);
    let late = json!({ "path": target(&bench, "late.mp4"), "variant": beside });
    let refused = program.act("late", "export.video", late).unwrap_err();
    assert_eq!(reason(&refused), reasons::VARIANT_NOT_FOUND);
}

/// Право выводить одну ветку другой не открывает, хоть бы клиент и показывал разрешённую: спрашивают о названной в просьбе.
#[test]
fn a_right_to_one_variant_does_not_export_another() {
    let bench = Bench::new(drawn_film());
    let maker = bench.program("maker", &TO_EXPORT);
    let hidden = json!({ "look": { "opacity": 0.0 } });
    let beside = branch_with(&maker, &bench, "clip.set_look", hidden);
    let guest = bench.program_in("guest", &TO_EXPORT, beside);
    let chosen = json!({ "variant": beside });
    guest.act("choose", "variant.choose", chosen).unwrap();
    let ask = |key: &str, variant: VariantId| {
        let path = target(&bench, &format!("{key}.mp4"));
        let input = json!({ "path": path, "variant": variant });
        guest.act(key, "export.video", input)
    };
    let refused = ask("main", VariantId::MAIN).unwrap_err();
    assert_eq!(refused.code, RefusalCode::Forbidden);
    assert!(ask("own", beside).is_ok());
    wait_for_start(&bench, 1);
    assert_eq!(bench.runner.script().started.len(), 1);
}
