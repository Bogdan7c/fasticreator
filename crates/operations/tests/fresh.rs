//! Новый клип, о котором сказано только, кто он, — тот же, какой ставит окно, и начинает он с того, что обещал список
//! ручек. Кадр здесь не обычный: в обычном подогнанное под кадр совпало бы с заводским.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Demo, command, read, run};
use document::{
    editor::{EditorCommand, EditorController},
    model::{
        physics::{ForceKind, MatterKind, PhysicsRole},
        project::{ClipSpec, Place, Project},
        settings::{FrameSize, SettingsEdit},
        simulation::ParticlePreset,
        time::{Time, TimeRange},
    },
};
use property::KnobValue;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const WIDTH: u32 = 3840;
const HEIGHT: u32 = 2160;

fn frame() -> FrameSize {
    FrameSize::new(WIDTH, HEIGHT).unwrap()
}

/// Как роль зовётся в ручке `acts`.
fn called(role: PhysicsRole) -> String {
    match role.value() {
        KnobValue::Choice(name) => name.as_str().to_owned(),
        other => panic!("роль названа не словом: {other:?}"),
    }
}

/// Пустой проект с таким кадром.
fn large() -> Project {
    let size = json!({ "width": WIDTH, "height": HEIGHT });
    let input = json!({ "settings": { "frame_size": size } });
    let done = run(&Demo::empty(), &[command("project.set", input)]).unwrap();
    done.document
}

/// Проект с одним клипом, о котором сказано только это.
fn with(content: &Value, acts: Option<&str>, name: &str) -> Project {
    let mut new = json!({
        "content": content, "name": name, "timeline": { "start": "0s", "end": "4s" },
    });
    if let Some(acts) = acts {
        new["physics"] = json!({ "values": { "acts": acts } });
    }
    let done = run(&large(), &[command("clip.connect", json!({ "new": new }))]);
    let done = done.unwrap_or_else(|refusal| panic!("{content} {acts:?}: {refusal:?}"));
    done.document
}

/// Проект, в который такой же клип поставило окно.
fn placed_by_the_window(spec: ClipSpec) -> Project {
    let mut editor = EditorController::new(Demo::empty());
    let edits = vec![SettingsEdit::FrameSize(frame())];
    let resize = EditorCommand::EditProjectSettings { edits };
    editor.apply(Place::MAIN, resize).unwrap();
    editor
        .apply(Place::MAIN, EditorCommand::ConnectClip { spec })
        .unwrap();
    editor.document().clone()
}

#[test]
fn a_clip_named_by_its_role_is_the_one_the_window_puts() {
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(4.0).unwrap()).unwrap();
    let same = |written: Project, spec: ClipSpec, what: &str| {
        assert!(written == placed_by_the_window(spec), "{what} не такой");
    };
    for kind in MatterKind::ALL {
        let role = called(PhysicsRole::Matter(kind));
        let written = with(&json!("matter"), Some(&role), kind.label());
        same(written, ClipSpec::matter(kind, frame(), range), &role);
    }
    for kind in ForceKind::ALL {
        let role = called(PhysicsRole::Force(kind));
        let written = with(&json!("force"), Some(&role), kind.label());
        same(written, ClipSpec::force(kind, range), &role);
    }
    let text = json!({ "text": { "text": "Привет" } });
    let title = ClipSpec::text("Title", "Привет", range).with_text_fitted_to(frame());
    same(with(&text, None, "Title"), title, "титр");
    let text = json!({ "text": { "text": "Привет", "design": { "kind": "subtitle" } } });
    let subtitle = ClipSpec::subtitle("Subtitle", "Привет", range).with_text_fitted_to(frame());
    same(with(&text, None, "Subtitle"), subtitle, "субтитр");
}

/// Ручки единственного клипа, у которых имя начинается так, без этого начала.
fn stands(project: &Project, family: &str) -> BTreeMap<String, Value> {
    let clip = read(project, "clip.list", &json!({}))[0]["clip"].clone();
    let knobs = read(project, "clip.knobs", &json!({ "clip": clip }));
    let own = knobs.as_array().unwrap().iter().filter_map(|knob| {
        let name = match &knob["knob"] {
            Value::String(name) => name.strip_prefix(family)?.strip_prefix('.')?,
            // Ручку маски называют вместе с маской.
            rich => rich.get(family)?.as_str().and(rich["knob"].as_str())?,
        };
        Some((name.to_owned(), knob["constant"].clone()))
    });
    own.collect()
}

#[test]
fn a_new_clip_starts_as_the_knob_list_says() {
    let families = read(&large(), "knob.list", &json!({}));
    let families = families.as_array().unwrap();
    let mut compared = 0;
    let mut check = |project: &Project, family: &str, part: &str, name: &str| {
        let of_family = |own: &&Value| own["family"] == family;
        let known = families.iter().find(of_family).unwrap();
        let promised = |knob: &str| {
            let mut knobs = known["knobs"].as_array().unwrap().iter();
            let own = knobs.find(|own| own["name"] == knob).unwrap();
            own["starts"].get(name).unwrap_or(&own["default"]).clone()
        };
        let stands = stands(project, part);
        assert!(!stands.is_empty(), "у «{name}» нет ручек «{family}»");
        for (knob, value) in stands {
            // Кем клип участвует, сказала сама команда.
            if knob != "acts" {
                assert_eq!(value, promised(&knob), "{family}.{knob} у «{name}»");
                compared += 1;
            }
        }
    };
    let acts = families.iter().find(|own| own["family"] == "physics");
    let acts = &acts.unwrap()["knobs"].as_array().unwrap()[0];
    assert_eq!(acts["name"], "acts");
    for role in acts["shape"]["choice"]["options"].as_array().unwrap() {
        let role = role["name"].as_str().unwrap();
        let content = match PhysicsRole::named(role) {
            PhysicsRole::Matter(_) => json!("matter"),
            PhysicsRole::Force(_) | PhysicsRole::Joint(_) => json!("force"),
            PhysicsRole::Link(_) => json!({ "shape": { "kind": "line" } }),
            // Так участвует только графика, а у неё ещё нет клипов.
            PhysicsRole::Inside => continue,
            _ => json!({ "shape": { "kind": "rectangle" } }),
        };
        check(
            &with(&content, Some(role), "клип"),
            "physics",
            "physics",
            role,
        );
    }
    for (kind, name) in [
        ("title", "title"),
        ("subtitle", "subtitle"),
        ("automatic_subtitle", "automatic_subtitle"),
    ] {
        let content = json!({ "text": { "text": "Привет", "design": { "kind": kind } } });
        check(&with(&content, None, "клип"), "text", "text", name);
    }
    for family in families {
        let family = family["family"].as_str().unwrap();
        let Some(kind) = family
            .strip_prefix("shape.")
            .filter(|kind| *kind != "drawing")
        else {
            continue;
        };
        let content = json!({ "shape": { "kind": kind } });
        check(&with(&content, None, "клип"), family, "shape", kind);
    }
    check(
        &with(&json!({ "particles": {} }), None, "клип"),
        "particles",
        "particles",
        "",
    );
    for preset in ParticlePreset::all() {
        let name = preset.id().as_str();
        let content = json!({ "particles": { "preset": name } });
        check(
            &with(&content, None, "клип"),
            "particles",
            "particles",
            name,
        );
    }
    for shape in ["ellipse", "rectangle", "line"] {
        let project = with(&json!({ "shape": { "kind": "rectangle" } }), None, "клип");
        let clip = read(&project, "clip.list", &json!({}))[0]["clip"].clone();
        let input = json!({ "clip": clip, "owner": "clip", "mask": { "shape": shape } });
        let done = run(&project, &[command("mask.add", input)]).unwrap();
        check(&done.document, "mask", "mask", shape);
    }
    assert!(compared > 1000, "сверено всего {compared}");
}
