use super::*;
use crate::{library::built_in_node, time::SampleRate};

const SHADER: &str = "fn sound(frame: u32, channel: u32) -> f32 { return input(frame, channel); }";

/// Описание простого эффекта; `extra` встаёт перед первой таблицей.
fn effect(extra: &str, tables: &str) -> String {
    format!(
        "format_version = 1
id = \"test\"
version = 1
name = \"Test\"
about = \"Only for a test\"
kind = \"effect\"
over = \"frames\"
on_silence = \"sleeps\"
{extra}
[[input]]
id = \"input\"
{tables}"
    )
}

fn read(description: &str) -> Result<Node, NodeError> {
    Node::from_files(NodeFiles::new(description, SHADER))
}

fn refusal(description: &str) -> String {
    read(description).unwrap_err().to_string()
}

const TIME_KNOB: &str = "
[[knob]]
id = \"time\"
name = \"Time\"
about = \"Seconds\"
type = \"float\"
unit = \"seconds\"
default = 0.5
slider = [0, 1]";

#[test]
fn a_folder_becomes_a_node_with_its_ports_and_limits() {
    let samples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
    let knock = Node::from_files(NodeFiles::read(&samples.join("knock")).unwrap()).unwrap();
    assert_eq!((knock.kind(), knock.version()), (NodeKind::Generator, 1));
    assert!(knock.is_foreign() && !knock.has_reference());
    let port = knock.hits().unwrap();
    assert_eq!(port.most, 32);
    let rate = SampleRate::new(48_000).unwrap();
    assert_eq!(
        port.reach.lasting(rate, &|_| 0.12, 1e-3),
        Lasting::Frames(5760)
    );
    let missing = NodeFiles::read(&samples.join("nothing")).unwrap_err();
    assert!(missing.to_string().contains("node.toml"), "{missing}");
}

#[test]
fn wrong_descriptions_say_what_and_where() {
    for (description, expected) in [
        (effect("latencey = 3", ""), "line 9"),
        (
            effect("latency = { frames = 3, seconds = 1 }", ""),
            "`latency`",
        ),
        (
            effect("tail = { knob = \"time\" }", ""),
            "`time` is not a number knob",
        ),
        (effect("accumulate = [\"time\"]", TIME_KNOB), "hertz"),
        (
            effect("", "[[memory]]\nid = \"line\"\nframes = 4"),
            "over = \"channels\"",
        ),
        (
            effect("", "[[input]]\nid = \"input_at\""),
            "two things called `input_at`",
        ),
        (
            effect("", &TIME_KNOB.replace("\"time\"", "\"frames\"")),
            "reserved",
        ),
        (
            effect(
                "",
                "[[knob]]\nid = \"c\"\nname = \"C\"\nabout = \"C\"\ntype = \"color\"\nspace = \"screen\"\ndefault = \"#ffffff\"",
            ),
            "cannot drive a sound node",
        ),
        (
            effect("", "").replace("format_version = 1", "format_version = 7"),
            "format 7",
        ),
        (
            effect("", "").replace("\"effect\"", "\"generator\""),
            "a generator has no audio inputs",
        ),
    ] {
        let told = refusal(&description);
        assert!(told.contains(expected), "{told}\nдолжно быть: {expected}");
    }
}

/// Узел не выбирает точность и не объявляет себя «только живым»: промолчать и посчитать по-своему было бы хуже отказа.
#[test]
fn a_node_cannot_ask_for_another_precision_or_for_live_only() {
    for field in ["precision = \"double\"", "offline = false"] {
        let told = refusal(&effect(field, ""));
        let name = field.split(' ').next().unwrap();
        assert!(told.contains(name), "{told}");
    }
    read(&effect("", "")).unwrap();
}

#[test]
fn any_change_makes_another_node() {
    let original = read(&effect("", "")).unwrap();
    assert_eq!(original, read(&effect("", "")).unwrap());
    let other = NodeFiles::new(&effect("", ""), &format!("{SHADER} "));
    assert_ne!(original, Node::from_files(other).unwrap());
}

#[test]
fn knobs_reach_the_shader_in_their_own_units() {
    let delay = built_in_node(Id::new("delay").unwrap()).unwrap();
    let knob = |name| delay.knob(Id::new(name).unwrap()).unwrap();
    let number = |value| KnobValue::Number(value);
    assert_eq!(signal(knob("feedback"), &number(50.0)), Some(0.5));
    assert_eq!(signal(knob("feedback"), &number(500.0)), Some(0.95));
    assert_eq!(signal(knob("time"), &number(0.5)), Some(0.5));
    assert_eq!(signal(knob("time"), &number(f32::NAN)), None);
    assert_eq!(signal(knob("time"), &KnobValue::Flag(true)), None);
}
