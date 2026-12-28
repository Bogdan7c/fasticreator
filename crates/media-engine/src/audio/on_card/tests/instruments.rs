//! Инструменты и эффекты: видеокарта играет то же, что процессорный эталон, при любой длине блока.
use super::*;
use sound::{Course, Note, NoteId, Pitch};

/// Допуск узлов, у которых фаза складывается из падающей высоты или подвижной задержки: −90 дБ, последний бит
/// 16-битного звука. Лишние обороты там — дробное число, и его последние разряды драйвер вправе округлить по-своему.
/// У зала они к тому же ходят по кругу и складываются: на Radeon набегает 1,1e-5.
/// Остальным узлам хватает общего допуска, он в пятнадцать раз строже.
const SWEPT: f32 = 3e-5;
const SWEPT_NODES: [&str; 5] = ["bell", "drum", "impact", "chorus", "reverb"];

fn allowed(name: &str) -> f32 {
    if SWEPT_NODES.contains(&name) {
        SWEPT
    } else {
        AGREEMENT
    }
}

/// Допуск, пока ручки ведут. Длина эха округлена до целого отсчёта, и на самой границе видеокарта и процессор изредка округляют
/// в разные стороны. Лишний отсчёт достаётся ленте малой долей, через миг она сходится снова, но на шуме это видно: 5e-4.
/// Просмотр и экспорт считает одна видеокарта, и между ними такой разницы нет.
fn allowed_in_motion(name: &str) -> f32 {
    if name == "echo" { 1e-3 } else { allowed(name) }
}

fn alone(name: &str) -> Graph {
    let node = built_in(name);
    let ports: Vec<_> = node.inputs().iter().map(|port| port.id).collect();
    let links = ports.into_iter().map(|port| Link {
        port,
        ..link(ENTRY, 1, "input")
    });
    graph(vec![node], links.collect())
}

/// Ноты и удары на стыках блоков и между ними, со скольжением и панорамой.
fn phrase(rate: u32, name: &str) -> Score {
    let node = built_in(name);
    let mut score = Score::default();
    let places = [0i64, 255, 256, 3000, 4096, 9000];
    if let Some(port) = node.notes() {
        let low = if name == "bell" { 72.0 } else { 40.0 };
        let notes = (0u8..).zip(places).map(|(number, frame)| {
            let pitch = Pitch(low + f32::from(number) * 4.5);
            let ends = at(frame + 1500 * i64::from(number) + 400, rate);
            let id = NoteId::once(u64::from(number));
            let mut note = Note::new(id, at(frame, rate), ends, pitch)
                .with_strength(0.4 + f32::from(number) * 0.15);
            for knob in &port.expression {
                note = note.with(knob.id(), f32::from(number) * 20.0 - 40.0);
            }
            note
        });
        score = score.plus_notes(NodeKey(1), notes.collect());
    }
    if node.hits().is_some() {
        let strikes = (0..).zip(places);
        let strikes = strikes.map(|(number, frame)| strike(number, at(frame + 700, rate), 0.7));
        score = score.with_strikes(NodeKey(1), strikes.collect());
    }
    score
}

/// Каждая плавная ручка едет от заводского значения к краю ползунка и обратно, каждая — в своём темпе.
fn moving(mut score: Score, rate: u32, name: &str) -> Score {
    let node = built_in(name);
    for (number, knob) in (1i64..).zip(node.knobs()) {
        let property::KnobKind::Number(range) = knob.kind() else {
            continue;
        };
        let (usual, slider) = (range.default(), range.slider());
        let points = (0..12).map(|turn| {
            let value = match turn % 4 {
                1 => usual + (slider.most - usual) * 0.6,
                3 => usual + (slider.least - usual) * 0.6,
                _ => usual,
            };
            point(at(turn * (900 + 170 * number), rate), value, Course::Line)
        });
        score = score.with_curve(NodeKey(1), knob.id(), points.collect());
    }
    score
}

const NEW_NODES: [&str; 13] = [
    "pad", "bass", "bell", "drum", "impact", "wind", "filter", "reverb", "echo", "chorus",
    "saturate", "stereo", "duck",
];

/// Сверяет узел в этом формате. `block` — длина блока файла.
#[track_caller]
fn compare(gpu: &Gpu, name: &str, score: Score, (format, block): (AudioFormat, u32), allowed: f32) {
    const FRAMES: usize = 16_000;
    let mut settings = settings();
    settings.file.block_frames = block;
    let nodes = alone(name);
    let reference = on_processor(settings, &nodes, score.clone());
    let expected = heard(&reference, format, FRAMES, hiss);
    let show = on_card(gpu, settings, &nodes, score);
    let told = heard(&show, format, FRAMES, hiss);
    let about = format!("{name}, {format:?}, блок {block}");
    let top = loudest(&expected);
    assert!((0.02..4.0).contains(&top), "{about}: громкость {top}");
    assert_close(&told, &expected, allowed, &about);
    assert_only_the_card(&show);
}

/// Стоячие и подвижные ручки, 44,1 и 48 кГц, крупные и мелкие блоки.
#[test]
fn the_card_plays_every_instrument_like_the_processor() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    for name in NEW_NODES {
        compare(
            &gpu,
            name,
            phrase(48_000, name),
            (STEREO, 4096),
            allowed(name),
        );
        for (sample_rate, block) in [(44_100, 4096), (48_000, 256)] {
            let format = AudioFormat {
                sample_rate,
                ..STEREO
            };
            let score = moving(phrase(sample_rate, name), sample_rate, name);
            compare(&gpu, name, score, (format, block), allowed_in_motion(name));
        }
    }
    assert_lawful(&gpu);
}

/// Каналов не обязательно два: в моно и в шести каналах видеокарта считает то же, что эталон.
#[test]
fn the_card_plays_other_layouts_like_the_processor() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    for name in NEW_NODES.into_iter().filter(|name| *name != "stereo") {
        for channels in [1, 6] {
            let format = AudioFormat { channels, ..STEREO };
            compare(
                &gpu,
                name,
                phrase(48_000, name),
                (format, 4096),
                allowed(name),
            );
        }
    }
    assert_lawful(&gpu);
}

/// Встроенный узел — такая же папка, как у любого автора: его файлы проходят обычную пробу чужого узла со всеми её
/// крайними ручками.
#[test]
fn the_files_of_built_in_nodes_pass_the_trial_of_a_stranger() {
    let gpu = card();
    let workshop = SoundWorkshop::on_card(gpu.clone(), settings());
    for node in sound::built_in() {
        let stranger = Node::from_files(node.files().clone()).unwrap();
        assert!(stranger.is_foreign());
        let trial = workshop.prove(&stranger);
        assert!(
            trial.is_ok_and(|trial| trial.loudest > 0.0),
            "{}",
            node.id()
        );
    }
    assert_lawful(&gpu);
}

/// Аккорд с эхом и залом, который слушают вживую: прыгнули в середину ноты, потом поправили её под звуком. С середины
/// слышно то же, что при сплошной игре, правка приходит без щелчка, а после неё звучит новая партитура.
#[test]
fn a_jump_and_an_edit_inside_a_note_stay_smooth() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let song = graph(
        vec![built_in("pad"), built_in("echo"), built_in("reverb")],
        vec![link(node(1), 2, "input"), link(node(2), 3, "input")],
    );
    let chord = |top: f32| {
        let notes = [(1, 45.0), (2, 52.0), (3, top)];
        let notes = notes.map(|(number, pitch)| {
            let [from, to] = [0, 400_000].map(|frame| at(frame, 48_000));
            Note::new(NoteId::once(number), from, to, Pitch(pitch))
        });
        let still = [("brightness", 20.0), ("attack", 0.05)];
        let score = still
            .into_iter()
            .fold(Score::default(), |score, (knob, value)| {
                score.with_knob(NodeKey(1), id(knob), value)
            });
        score
            .with_knob(NodeKey(2), id("time"), 0.05)
            .with_knob(NodeKey(3), id("decay"), 0.5)
            .plus_notes(NodeKey(1), notes.to_vec())
    };
    let prepared = SoundWorkshop::on_card(gpu.clone(), settings())
        .prepare(&song)
        .unwrap();
    let show = |top: f32| TrackGraph::new(prepared.clone(), chord(top)).unwrap();
    let start = 120_000;
    let whole = heard(&show(61.0), STEREO, start as usize + 30_000, SILENCE);
    let fresh = heard(&show(64.0), STEREO, start as usize + 80_000, SILENCE);
    let mut bench = Bench::new(&show(61.0), STEREO, Urgency::Live);
    bench.begin(start, SILENCE);
    let mut told = bench.take(20_000, 256, SILENCE);
    let from = start as usize * 2;
    assert_close(
        &told,
        &whole[from..from + told.len()],
        WARMED,
        "после прыжка",
    );
    let usual = steepest(&told);
    bench.show(&show(64.0));
    told.extend(bench.take(50_000, 256, SILENCE));
    assert!(
        steepest(&told) < usual * 1.6,
        "{} при обычных {usual}",
        steepest(&told)
    );
    // Старая нота ещё гуляет в эхе и в зале, а через секунду от неё ничего не остаётся.
    let settled = 60_000 * 2;
    let after = &told[settled..settled + 8000];
    let expected = &fresh[from + settled..from + settled + 8000];
    assert_close(after, expected, WARMED, "после правки");
    assert_only_the_card(&show(64.0));
    assert_lawful(&gpu);
}
