//! Узлы из папок: подключаются без правки ядра, а сломанные не доходят до звука.
use super::*;
use std::fs;

/// Генератор и эффект из папок в одном графе со встроенным сведением: удар слышен там, где ударили.
#[test]
fn a_generator_and_an_effect_from_folders_just_play() {
    let gpu = card();
    let chain = graph(
        vec![
            from_folder("knock"),
            from_folder("drive"),
            built_in("mixer"),
        ],
        vec![
            link(node(1), 2, "input"),
            link(node(2), 3, "first"),
            link(ENTRY, 3, "second"),
        ],
    );
    let struck = 5_000;
    let strikes = vec![strike(1, at(struck, 48_000), 1.0)];
    let score = Score::default().with_strikes(NodeKey(1), strikes);
    let show = on_card(&gpu, settings(), &chain, score);
    assert!(show.graph().sounds_by_itself());
    let told = heard(&show, STEREO, 20_000, SILENCE);
    let first = told.iter().position(|sample| *sample != 0.0).unwrap() / 2;
    // Синус стука начинается с нуля, поэтому слышен он со следующего отсчёта; шум — с того же.
    assert!(
        (struck as usize..=struck as usize + 1).contains(&first),
        "{first}"
    );
    let body = &told[struck as usize * 2..(struck as usize + 4000) * 2];
    assert!((0.05..1.0).contains(&loudest(body)), "{}", loudest(body));
    // Стук длится 0,12 с, фильтр перегрузки — ещё чуть-чуть.
    assert!(loudest(&told[(struck as usize + 8_000) * 2..]) < 1e-4);
    assert_lawful(&gpu);
}

const DESCRIPTION: &str = "format_version = 1
id = \"mine\"
version = 1
name = \"Mine\"
about = \"Written a minute ago\"
kind = \"effect\"
over = \"frames\"
on_silence = \"sleeps\"
[[input]]
id = \"input\"
[[knob]]
id = \"amount\"
name = \"Amount\"
about = \"How much\"
type = \"float\"
default = 0.5
slider = [0, 1]
";

fn mine(body: &str) -> Node {
    let shader = format!(
        "fn sound(frame: u32, channel: u32) -> f32 {{
{body}
}}
"
    );
    Node::from_files(NodeFiles::new(DESCRIPTION, &shader)).unwrap()
}

/// Каждая поломка отвергается до звука и называет себя: что не так и где.
#[test]
fn broken_nodes_are_refused_before_anyone_hears_them() {
    let gpu = card();
    let mut settings = settings();
    settings.file.patience = std::time::Duration::from_secs(5);
    let workshop = SoundWorkshop::on_card(gpu.clone(), settings);
    let refusal = |body: &str| {
        let alone = graph(vec![mine(body)], vec![link(ENTRY, 1, "input")]);
        workshop.prepare(&alone).unwrap_err()
    };
    let told = |body: &str| refusal(body).to_string();
    let GraphFailure::Node(NodeFault { node, reason }) =
        refusal("let half = input(frame, channel) * 0.5;\nreturn half + missing;")
    else {
        panic!("ждали отказ узла");
    };
    assert_eq!(node, id("mine"));
    let FaultReason::Compile { line, summary, .. } = reason else {
        panic!("{reason:?}");
    };
    assert_eq!(line, Some(3), "{summary}");
    let nan = told("return input(frame, channel) / (amount(frame) - amount(frame));");
    assert!(nan.contains("NaN"), "{nan}");
    let loud = told("return input(frame, channel) * 1000.0;");
    assert!(loud.contains("full scale"), "{loud}");
    let foreign = told("return host_told[0];");
    assert!(foreign.contains("not allowed"), "{foreign}");
    // Цикл без конца останавливает ограничитель, а вместо звука выходит не-число.
    let endless = told("var sum = 0.0; loop { sum += amount(frame); } return sum;");
    assert!(endless.contains("NaN"), "{endless}");
    assert!(gpu.lost().is_none());
    assert_lawful(&gpu);
}

/// Шейдер просит отсчёт далеко за пределами своего буфера: соседей он не слышит и ничего не портит.
#[test]
fn a_node_cannot_hear_beyond_its_own_input() {
    let gpu = card();
    let peeking = mine("return input_at(i32(frame) + 1000000, channel) * amount(frame);");
    let alone = graph(vec![peeking], vec![link(ENTRY, 1, "input")]);
    let show = on_card(&gpu, settings(), &alone, Score::default());
    let told = heard(&show, STEREO, 1000, |_, _| 0.25);
    assert!(loudest(&told) <= 0.125);
    assert_lawful(&gpu);
}

/// Автор правит узел прямо на диске. Удачная версия принимается, сломанная — нет: играет прежняя.
#[test]
fn a_broken_new_version_leaves_the_previous_one_in_place() {
    let gpu = card();
    let folder = std::env::temp_dir().join(format!("fasticreator-node-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let write = |body: &str| {
        fs::write(folder.join(NodeFiles::DESCRIPTION), DESCRIPTION).unwrap();
        let shader = format!("fn sound(frame: u32, channel: u32) -> f32 {{ {body} }}");
        fs::write(folder.join(NodeFiles::SHADER), shader).unwrap();
        Node::from_files(NodeFiles::read(&folder).unwrap()).unwrap()
    };
    let workshop = SoundWorkshop::on_card(gpu.clone(), settings());
    let mut shelf = NodeShelf::default();
    let play = |shelf: &NodeShelf| {
        let node = shelf.node(id("mine")).unwrap().clone();
        let graph = graph(vec![node], vec![link(ENTRY, 1, "input")]);
        TrackGraph::new(workshop.prepare(&graph).unwrap(), Score::default()).unwrap()
    };
    shelf
        .offer(
            &workshop,
            write("return input(frame, channel) * amount(frame);"),
        )
        .unwrap();
    let first = play(&shelf);
    let mut bench = Bench::new(&first, STEREO, Urgency::Live);
    let steady = |_, _| 0.4;
    bench.begin(0, steady);
    assert!(
        bench
            .take(2000, 100, steady)
            .iter()
            .all(|sample| *sample == 0.2)
    );

    let broken = shelf.offer(&workshop, write("return input(frame, channel) * nothing;"));
    assert!(matches!(broken, Err(GraphFailure::Node(_))), "{broken:?}");
    bench.show(&play(&shelf));
    assert!(
        bench
            .take(2000, 100, steady)
            .iter()
            .all(|sample| *sample == 0.2)
    );

    shelf
        .offer(
            &workshop,
            write("return input(frame, channel) * -amount(frame);"),
        )
        .unwrap();
    bench.show(&play(&shelf));
    let told = bench.take(3000, 100, steady);
    // Замена встаёт на границе блока и сшивается со старым звуком: ни щелчка, ни старого звука после неё.
    let steepest = told.windows(3).map(|three| (three[2] - three[0]).abs());
    assert!(steepest.fold(0.0, f32::max) < 0.4 / 200.0);
    assert!(told[2000..].iter().all(|sample| *sample == -0.2));
    fs::remove_dir_all(&folder).unwrap();
    assert_lawful(&gpu);
}

/// Без видеокарты играют только узлы с процессорным эталоном, и отказ называет, какому её не хватает.
#[test]
fn a_foreign_node_without_a_card_is_named() {
    let workshop = SoundWorkshop::on_processor(settings());
    let chain = graph(
        vec![from_folder("knock"), built_in("gain")],
        vec![link(node(1), 2, "input")],
    );
    let refusal = workshop.prepare(&chain).unwrap_err();
    assert_eq!(refusal, GraphFailure::NeedsCard(NodeKey(1)));
}
