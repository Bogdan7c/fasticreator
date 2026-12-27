//! Толпа ударов: физика отдаёт все столкновения одного шага одним мгновением, и их бывают сотни.
use super::*;

/// Сила одного удара. Громкость у узла заводская, половина.
const STRENGTH: f32 = 0.01;
/// Больше ударов разом встроенный узел не слышит: новые вытесняют старые.
const AT_ONCE: usize = 16;

fn crowd(places: impl Iterator<Item = i64>) -> Score {
    let strikes = (0..).zip(places);
    let strikes = strikes.map(|(number, frame)| strike(number, at(frame, 48_000), STRENGTH));
    Score::default().with_strikes(NodeKey(1), strikes.collect())
}

fn left(told: &[f32]) -> Vec<f32> {
    told.iter().step_by(2).copied().collect()
}

/// Сколько бы ударов ни пришлось на один отсчёт, звучат последние шестнадцать, и видеокарта считает то же, что
/// процессор. Таблица чисел при этом не выходит из своего места: соседний проход слышит удары целыми.
#[test]
fn any_crowd_of_strikes_is_heard_alike_by_the_card_and_the_processor() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let clicks = graph(vec![built_in("impulses")], vec![]);
    let echoing = graph(
        vec![built_in("impulses"), built_in("delay")],
        vec![link(node(1), 2, "input")],
    );
    const STRUCK: usize = 300;
    for count in [1, AT_ONCE, AT_ONCE + 1, 40, 700, 800, 2000] {
        let score = crowd(std::iter::repeat_n(STRUCK as i64, count));
        let loudness = count.min(AT_ONCE) as f32 * STRENGTH * 0.5;
        // У эха заводская доля повторов — 40 %: столько же снято с самого удара.
        for (nodes, share) in [(&clicks, 1.0), (&echoing, 0.6)] {
            for passes in [sound::Passes::Separate, sound::Passes::Fused] {
                let mut settings = settings();
                settings.passes = passes;
                let show = on_card(&gpu, settings, nodes, score.clone());
                let told = heard(&show, STEREO, 20_000, SILENCE);
                let reference = on_processor(settings, nodes, score.clone());
                let expected = heard(&reference, STEREO, 20_000, SILENCE);
                let about = format!("ударов {count}, {passes:?}");
                assert_close(&told, &expected, AGREEMENT, &about);
                let told = left(&told);
                assert!(
                    (told[STRUCK] - loudness * share).abs() < AGREEMENT,
                    "{about}: {} вместо {}",
                    told[STRUCK],
                    loudness * share
                );
                assert_eq!(told[..STRUCK], [0.0; STRUCK], "{about}");
                assert_only_the_card(&show);
            }
        }
    }
    assert_lawful(&gpu);
}

/// Удары сыплются на каждый отсчёт, и на каждом их больше, чем узел слышит. Блоки делятся мельче обычного, ни один
/// удар не теряется и у плеера, и у файла.
#[test]
fn a_hail_of_strikes_on_every_sample_loses_none() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let clicks = graph(
        vec![built_in("impulses"), built_in("gain")],
        vec![link(node(1), 2, "input")],
    );
    const FRAMES: usize = 1500;
    let score = crowd((0..FRAMES as i64).flat_map(|frame| std::iter::repeat_n(frame, 20)));
    for passes in [sound::Passes::Separate, sound::Passes::Fused] {
        let mut settings = settings();
        settings.passes = passes;
        let show = on_card(&gpu, settings, &clicks, score.clone());
        for urgency in [Urgency::File, Urgency::Live] {
            let mut bench = Bench::new(&show, STEREO, urgency);
            bench.begin(0, SILENCE);
            let told = left(&bench.take(FRAMES + 100, 128, SILENCE));
            let expected = AT_ONCE as f32 * STRENGTH * 0.5;
            let is_astray = |sample: &f32| (sample - expected).abs() > AGREEMENT;
            assert_eq!(
                told[..FRAMES].iter().position(is_astray),
                None,
                "{urgency:?}"
            );
            assert_eq!(told[FRAMES..], [0.0; 100], "{urgency:?}");
        }
        assert_only_the_card(&show);
    }
    assert_lawful(&gpu);
}
