//! Сколько раз звук перекладывают между микшером и картой. Считает это сам тракт, а здесь счёт проверяют: он сходится с тем, что карта
//! сыграла, лишнюю перекладку видит, и мимо него звук не провезти.
use super::{
    lock_free::working_code,
    stand::{StandCard, player_on, ramp_montage, wait_for},
    stock::{MixedBlock, stock},
    *,
};
use crate::audio::Hauled;

/// Играет на подставной карте полсекунды и останавливается.
fn play_a_little(card: &StandCard) -> CardReport {
    let player = player_on(card, ramp_montage());
    player.play(1.0);
    wait_for(|| {
        let run = player.card_report().run;
        run.filter(|run| run.frames > 24_000)
    });
    player.pause();
    // Край звука стихает ещё несколько вызовов.
    let mut before = player.card_report();
    wait_for(|| {
        std::thread::sleep(Duration::from_millis(30));
        let now = player.card_report();
        (std::mem::replace(&mut before, now) == now).then_some(now)
    })
}

/// Каждый сыгранный отсчёт переложили дважды: в запас и в буфер карты. В запасе лежит остаток, и он не больше самого запаса.
#[test]
fn every_sample_is_hauled_twice() {
    let report = play_a_little(&StandCard::default());
    let Hauled {
        into_stock,
        into_card,
    } = report.hauled;
    assert_eq!(into_card, report.run.unwrap().frames);
    assert_eq!(into_stock % BLOCK_FRAMES as u64, 0);
    let left = into_stock - into_card;
    assert!(left as f64 <= STOCK.as_secs_f64() * 48_000.0, "{left}");
    assert_eq!(report.hauled.copies(), into_card * 2 + left);
    assert_eq!(report.named_latency, Some(stand::LATENCY));
}

/// Кусок проходит через лишний запас: звук верный, а счёт показывает четыре перекладки вместо двух. Значит, проверка выше не пустая.
#[test]
fn an_extra_haul_does_not_go_unnoticed() {
    let hauled = |has_detour: bool| {
        let speakers = Speakers::default();
        speakers.set_soft_edge(SoftEdge::NONE);
        let dial = speakers.dial();
        let mut block = MixedBlock::silent();
        block.place().fill(0.25);
        let (mut first, mut intake) = stock(BLOCK_FRAMES, &dial);
        first.put(&block);
        if has_detour {
            let mut again = MixedBlock::silent();
            for frame in again.place().as_chunks_mut::<CHANNELS>().0 {
                *frame = intake.take();
            }
            intake.report();
            let (mut second, end) = stock(BLOCK_FRAMES, &dial);
            second.put(&again);
            intake = end;
        }
        let control = Arc::new(CardControl::new());
        control.set_playing(true);
        let mut callback = Callback::new(control, intake, dial, 48_000, CHANNELS);
        let mut output = [0.0; BLOCK_FRAMES * CHANNELS];
        callback.fill(&mut output, Duration::ZERO);
        assert_eq!(output, [0.25; BLOCK_FRAMES * CHANNELS]);
        speakers.report().hauled.copies() / BLOCK_FRAMES as u64
    };
    assert_eq!(hauled(false), 2);
    assert_eq!(hauled(true), 4);
}

/// Чем отсчёты можно было бы переложить, минуя счёт. Очередь между потоками заводят только [`stock`] и [`Intake`].
const BY_THE_SIDE: [&str; 8] = [
    "copy_from_slice",
    "clone_from_slice",
    "copy_within",
    "extend_from_slice",
    "to_vec",
    "to_owned",
    "clone_from",
    "rtrb",
];

fn detours(source: &str) -> Vec<&'static str> {
    let code = working_code(source);
    let ways = BY_THE_SIDE.into_iter();
    ways.filter(|way| code.contains(way)).collect()
}

/// Код между микшером и картой звука мимо счёта не возит.
#[test]
fn nobody_hauls_the_sound_past_the_count() {
    let sound = include_str!("../../sound.rs");
    for (file, source) in [
        ("sound.rs", sound),
        ("callback.rs", include_str!("../callback.rs")),
        ("card.rs", include_str!("../card.rs")),
    ] {
        assert_eq!(detours(source), Vec::<&str>::new(), "{file}");
    }
    let spoiled =
        format!("{sound}\nfn detour(block: &MixedBlock) -> Vec<f32> {{ block.heard().to_vec() }}");
    assert_eq!(detours(&spoiled), ["to_vec"]);
}
