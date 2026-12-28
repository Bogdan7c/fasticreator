//! Где работы двух веток встречаются: ключи одной ручки, место на дорожке, убранная цель, общий эффект, ноты одного паттерна,
//! связи и физика. Разное сходится само, одинаковое место — спор, и он назван тем же именем, каким часть зовут чтения.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    branch::everything_of,
    desk::{Client, Desk, MAIN, clips, command, fade, turn},
};
use document::model::project::TrackKind;
use protocol::*;
use serde_json::json;

struct Table {
    window: Client,
    ann: Client,
    clips: Vec<String>,
    /// Имена того, что создала подготовка.
    made: Vec<String>,
}

/// Стол, на котором `prepare` уже сделано в главной ветке, когда ветка заводится.
fn table(prepare: impl FnOnce(&[String]) -> Vec<Command>) -> (Table, VariantId) {
    let desk = Desk::new();
    let (ann, window) = (desk.editor("ann"), desk.owner());
    let clips = clips(&desk.document());
    let commands = prepare(&clips);
    let made = if commands.is_empty() {
        Vec::new()
    } else {
        let done = window.send("prepare", commands).unwrap();
        let made = done.created.iter();
        made.map(|one| one.object.to_string()).collect()
    };
    let branch = ann.branch("branch");
    let table = Table {
        window,
        ann,
        clips,
        made,
    };
    (table, branch)
}

impl Table {
    fn of_kind(&self, kind: &str) -> String {
        let mut made = self.made.iter();
        made.find(|name| name.starts_with(kind)).unwrap().clone()
    }

    /// Обе стороны правят, и ветку принимают.
    fn meet(
        &self,
        branch: VariantId,
        (theirs, ours): (Command, Command),
    ) -> Result<AcceptedWork, Refusal> {
        self.ann.send_in(branch, "theirs", vec![theirs]).unwrap();
        self.window.send("ours", vec![ours]).unwrap();
        let before = self.window.revision_of(MAIN);
        let done = self.window.accept("accept", &everything_of(branch));
        if done.is_err() {
            let same = self.window.revision_of(MAIN);
            assert_eq!(same, before, "документ прежний");
        }
        done
    }
}

/// Объект и часть единственного спора.
fn dispute(refused: Result<AcceptedWork, Refusal>) -> Conflict {
    let refusal = refused.unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Conflict, "{refusal:?}");
    let [one] = refusal.conflicts.as_slice() else {
        panic!("{refusal:?}");
    };
    one.clone()
}

fn key(clip: &str, at: &str, value: f64) -> Command {
    let input = json!({ "clip": clip, "knob": "opacity", "at": at, "value": value });
    command("key.set", input)
}

#[test]
fn keys_of_one_knob() {
    let prepare = |clips: &[String]| vec![key(&clips[0], "0s", 100.0)];
    let (table, branch) = table(prepare);
    let clip = table.clips[0].clone();
    let both = (key(&clip, "0.5s", 40.0), key(&clip, "1s", 60.0));
    table.meet(branch, both).unwrap();
    let view = json!({ "object": clip });
    let page = table.window.read_in(MAIN, "object.get", view).unwrap();
    let keys = page.items["animation"]["opacity"]["keys"].as_array();
    assert_eq!(keys.unwrap().len(), 3);

    let (table, branch) = self::table(prepare);
    let clip = table.clips[0].clone();
    let both = (key(&clip, "0.5s", 40.0), key(&clip, "0.5s", 60.0));
    let one = dispute(table.meet(branch, both));
    assert_eq!(one.object.to_string(), clip);
    assert_eq!(one.part.as_deref(), Some("animation.opacity@0.5s"));
}

/// Клип разрезан, и двое положили его половины на одно и то же место: порознь верно, вместе нельзя.
#[test]
fn a_place_on_a_track() {
    let cut = |clips: &[String]| {
        let input = json!({ "clips": [clips[0]], "at": "0.7s" });
        vec![command("clip.split", input)]
    };
    let (table, branch) = table(cut);
    let halves = [table.clips[0].clone(), table.of_kind("clip:")];
    let view = json!({ "object": halves[0] });
    let page = table.window.read_in(MAIN, "object.get", view).unwrap();
    let track = page.items["track"].clone();
    let [first, second] = [0, 1].map(|at| {
        let input = json!({ "clip": halves[at], "to": track, "start": "60s" });
        command("clip.move", input)
    });
    let one = dispute(table.meet(branch, (first, second)));
    assert_eq!(one.why, Dispute::Together);
    let because_of = one.because_of.map(|own| own.object);
    let named = [Some(one.object), because_of].map(|own| own.map(|own| own.to_string()));
    let mut named: Vec<_> = named.into_iter().flatten().collect();
    named.sort();
    let mut halves = halves.to_vec();
    halves.sort();
    assert_eq!(named, halves);
}

#[test]
fn a_target_that_is_gone() {
    let nothing = |_: &[String]| Vec::new();
    for is_removed_there in [true, false] {
        let (table, branch) = table(nothing);
        let clip = table.clips[1].clone();
        let remove = command("clip.delete", json!({ "clips": [clip] }));
        let edit = fade(&clip, 40.0);
        let both = if is_removed_there {
            (remove, edit)
        } else {
            (edit, remove)
        };
        let one = dispute(table.meet(branch, both));
        assert_eq!(one.object.to_string(), clip);
        let gone = if is_removed_there {
            one.proposed
        } else {
            one.current
        };
        assert_eq!(gone, None, "объекта на той стороне больше нет");
    }
}

#[test]
fn a_shared_effect() {
    let share = |clips: &[String]| {
        let kind = json!({ "named": { "name": "gaussian_blur", "values": { "radius": 5.0 } } });
        let input = json!({ "clips": [clips[0], clips[1]], "kind": kind });
        vec![command("effect.add_shared", input)]
    };
    let set = |table: &Table, at: usize, radius: f64| {
        let view = json!({ "object": table.clips[at] });
        let page = table.window.read_in(MAIN, "object.get", view).unwrap();
        let effect = page.items["effects"]["order"][0].clone();
        let values = json!({ "radius": radius });
        let input = json!({ "clip": table.clips[at], "effect": effect, "values": values });
        command("effect.set", input)
    };
    // Эффект один на двоих: крутили его с разных клипов, а спорят всё равно.
    let (table, branch) = table(share);
    let both = (set(&table, 0, 10.0), set(&table, 1, 20.0));
    let refusal = table.meet(branch, both).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Conflict);
    let parts = refusal.conflicts.iter();
    let parts = parts.map(|one| (one.object.kind(), one.part.as_deref()));
    let parts: Vec<_> = parts.collect();
    // Копии общего эффекта лежат на обоих клипах, и спор виден на каждой.
    let settings = parts.iter().filter(|(_, part)| *part == Some("settings"));
    assert_eq!(settings.count(), 2, "{parts:?}");
    assert!(parts.iter().all(|(kind, _)| *kind == ObjectKind::Effect));
}

#[test]
fn notes_of_one_pattern() {
    let track = {
        let document = Desk::new().document();
        let tracks = document.tracks().iter();
        let mut sounds = tracks.filter(|track| track.kind() == TrackKind::Audio);
        format!("track:{}", sounds.next().unwrap().id().value())
    };
    let play = |_: &[String]| {
        let notes = json!([
            { "from": "0q", "to": "1q", "pitch": 60 },
            { "from": "1q", "to": "2q", "pitch": 64 }
        ]);
        let new = json!({
            "timeline": { "start": "20s", "end": "24s" },
            "place": { "track": track },
            "sound": { "name": "bell" },
            "plays": { "notes": { "notes": notes } }
        });
        vec![command("instrument.place", json!({ "new": new }))]
    };
    let pitch = |table: &Table, note: usize, pitch: u32| {
        let mut notes = table.made.iter().filter(|name| name.starts_with("note:"));
        let change = json!({ "note": notes.nth(note).unwrap(), "change": { "pitch": pitch } });
        let input =
            json!({ "pattern": table.of_kind("pattern:"), "notes": [{ "change": change }] });
        command("pattern.edit_notes", input)
    };
    let (table, branch) = table(play);
    let both = (pitch(&table, 0, 62), pitch(&table, 1, 65));
    table.meet(branch, both).unwrap();
    let (table, branch) = self::table(play);
    let both = (pitch(&table, 0, 62), pitch(&table, 0, 65));
    let one = dispute(table.meet(branch, both));
    assert_eq!(one.object.kind(), ObjectKind::Note);
}

/// Связали одни и те же клипы по-разному. А правка связанного и сама связь друг другу не мешают.
#[test]
fn links() {
    let nothing = |_: &[String]| Vec::new();
    let link = |table: &Table, clips: [usize; 2]| {
        let clips = clips.map(|at| table.clips[at].clone());
        command("clip.link", json!({ "clips": clips }))
    };
    let (table, branch) = table(nothing);
    let both = (link(&table, [0, 1]), turn(&table.clips[0], 5.0));
    table.meet(branch, both).unwrap();
    let (table, branch) = self::table(nothing);
    let both = (link(&table, [0, 1]), link(&table, [1, 2]));
    let refusal = table.meet(branch, both).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Conflict);
    let clip = table.clips[1].clone();
    let mut objects = refusal.conflicts.iter().map(|one| one.object.to_string());
    assert!(objects.any(|own| own == clip), "{refusal:?}");
}

#[test]
fn physics() {
    let fall = |clips: &[String]| {
        let physics = json!({ "values": { "acts": "solid" } });
        let input = json!({ "clip": clips[1], "physics": physics });
        vec![command("physics.add", input)]
    };
    let set = |table: &Table, knob: &str, value: f64| {
        let input = json!({ "clip": table.clips[1], "values": { knob: value } });
        command("physics.set", input)
    };
    let (table, branch) = table(fall);
    let both = (set(&table, "bounce", 70.0), fade(&table.clips[1], 20.0));
    table.meet(branch, both).unwrap();
    let (table, branch) = self::table(fall);
    // Свойства тела — одна часть: упругость с одной стороны и трение с другой сложились бы в тело, которого никто не выбирал.
    let both = (set(&table, "bounce", 70.0), set(&table, "grip", 20.0));
    let one = dispute(table.meet(branch, both));
    assert_eq!(one.object.to_string(), table.clips[1]);
    assert_eq!(one.part.as_deref(), Some("physics"));
}
