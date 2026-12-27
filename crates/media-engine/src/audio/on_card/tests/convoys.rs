//! Одна отправка на блоки всех графов: сколько бы дорожек ни звучало, очередь видеокарты этого не замечает.
use super::{
    convoy::{Convoy, Departure, Haste, Patience, Shipper, Tidiness},
    lateness::echoing,
    montages::{montage, range, track},
    pressure::{BLOCK_FRAMES, Listening, STOCK, on_track, steady, usual},
    toil::Toil,
    *,
};
use crate::{
    audio::{SoftEdge, golden::noise},
    test_support::{audio_clip, seconds},
    time::MediaTime,
    timeline::{
        AudioClip, AudioEffect, AudioLayer, AudioTrack, Material, MediaSegment, Pace,
        PlaybackSpeed, Timeline,
    },
};
use gpu::{Draft, Lane, LaneProgress, Purpose, Readiness};
use std::{rc::Rc, sync::Arc, time::Instant};

const CROWDS: [usize; 4] = [1, 8, 32, 64];

/// Удары с эхом поверх тона; у каждой дорожки тон свой, поэтому чужой блок не сойдёт за верный.
fn choir(prepare: impl Fn(&Graph, Score) -> TrackGraph, count: usize) -> Vec<TrackGraph> {
    let voices = (0..count).map(|number| {
        let (nodes, score) = echoing();
        let own = score.with_knob(NodeKey(2), id("frequency"), 200.0 + 13.0 * number as f32);
        prepare(&nodes, own)
    });
    voices.collect()
}

/// Дорожка на каждый граф. Вместе они не громче одной.
fn stand_together(shows: &[TrackGraph]) -> Timeline {
    let tracks = shows.iter().enumerate().map(|(height, show)| {
        let mut track = on_track(height, show);
        track.gain = 1.0 / shows.len() as f32;
        track
    });
    montage(48_000, Vec::new(), tracks.collect())
}

fn sent(gpu: &Gpu) -> u64 {
    gpu.progress(Lane::Sound).unwrap().sent
}

/// Слушает следующий кусок, когда видеокарта доделала прошлые: у проигрывателя на это есть время, пока звук играет, а
/// программной карте на занятой машине его нужно больше. Отвечает, сколько отправок понадобилось.
fn hear_unhurried(listening: &mut Listening, montage: &Timeline, gpu: &Gpu) -> u64 {
    gpu.wait_idle(Duration::from_secs(20)).unwrap();
    let before = sent(gpu);
    listening.hear_one(montage);
    sent(gpu) - before
}

/// Дорожек с графами от одной до шестидесяти четырёх. Все блоки посчитала видеокарта, звук совпал с эталоном, а отправок
/// ровно столько же, сколько у одной дорожки: и в начале, и потом, по одной на кусок.
#[test]
fn any_number_of_tracks_rides_in_one_departure() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    const PIECES: u64 = 40;
    let mut openings = Vec::new();
    for count in CROWDS {
        let shows = choir(
            |nodes, score| on_card(&gpu, settings(), nodes, score),
            count,
        );
        let montage = stand_together(&shows);
        let mut listening = Listening::from(0.5);
        openings.push(hear_unhurried(&mut listening, &montage, &gpu));
        for piece in 0..PIECES {
            let departures = hear_unhurried(&mut listening, &montage, &gpu);
            assert_eq!(departures, 1, "дорожек {count}, кусок {piece}");
            // Блоки уехали вместе с куском, а не ждут следующего: видеокарте нужно время.
            let left = listening.mixer.listener.convoy.depart();
            assert_eq!(left, Departure::NothingLoaded);
        }
        shows.iter().for_each(assert_only_the_card);
        assert_eq!(listening.issues, vec![], "дорожек {count}");
        let reference = choir(|nodes, score| on_processor(settings(), nodes, score), count);
        let end = listening.next as f64 / 48_000.0;
        let expected = stand_together(&reference).as_exported(range(0.5, end));
        assert!(loudest(&expected) > 0.05);
        assert_close(
            &listening.told,
            &expected,
            WARMED,
            &format!("дорожек {count}"),
        );
    }
    // Прогрев длиннее запаса блоков: ответа ждут несколько раз, но все дорожки разом.
    assert_eq!(openings, vec![openings[0]; CROWDS.len()]);
    assert_lawful(&gpu);
}

/// То же для файла и для длинного куска, которому нужны ответы на блоки из него же самого: отправок столько, сколько
/// раз нужен ответ, а не сколько дорожек его ждёт.
#[test]
fn a_long_piece_and_a_file_do_not_count_the_tracks_either() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let mut told = Vec::new();
    for count in [1, 8, 32] {
        let shows = choir(
            |nodes, score| on_card(&gpu, settings(), nodes, score),
            count,
        );
        let montage = stand_together(&shows);
        let before = sent(&gpu);
        let exported = montage.as_exported(range(0.0, 0.7));
        let file = sent(&gpu) - before;
        let mut listening = Listening::from(0.0);
        hear_unhurried(&mut listening, &montage, &gpu);
        gpu.wait_idle(Duration::from_secs(20)).unwrap();
        let mut long = vec![0.0; 9 * BLOCK_FRAMES * 2];
        let before = sent(&gpu);
        let mixer = &mut listening.mixer;
        let issues = mixer.mix(&montage, montage.audio, listening.next, &mut long);
        assert_eq!(issues, vec![]);
        told.push((file, sent(&gpu) - before));
        let place = listening.next as usize * 2;
        assert_close(
            &long,
            &exported[place..place + long.len()],
            AGREEMENT,
            &format!("дорожек {count}"),
        );
        shows.iter().for_each(assert_only_the_card);
    }
    assert!(told.iter().all(|counts| *counts == told[0]), "{told:?}");
    assert!(told[0].1 > 1, "кусок длиннее запаса блоков: {told:?}");
    assert_lawful(&gpu);
}

/// Графы через фильтр друг за другом, графы на клипах, слой с графом поверх всего. Они ждут друг друга по одному месту
/// звучания, но не по отправкам: каждый работает на свои блоки вперёд, и кусок уезжает одним рейсом.
fn layered(
    rows: usize,
    prepare: &dyn Fn(&Graph, Score) -> TrackGraph,
) -> (Timeline, Vec<TrackGraph>) {
    let echo = || {
        let nodes = graph(vec![built_in("delay")], vec![link(ENTRY, 1, "input")]);
        let score = Score::default()
            .with_knob(NodeKey(1), id("time"), 0.03)
            .with_knob(NodeKey(1), id("feedback"), 40.0);
        prepare(&nodes, score)
    };
    let softened = |level: f32| {
        let nodes = graph(
            vec![built_in("gain"), built_in("soften")],
            vec![link(ENTRY, 1, "input"), link(node(1), 2, "input")],
        );
        prepare(
            &nodes,
            Score::default().with_knob(NodeKey(1), id("level"), level),
        )
    };
    let filter = AudioEffect::LowPass {
        frequency_hz: 9000.0,
    };
    let (mut clips, mut tracks, mut shows) = (Vec::new(), Vec::new(), Vec::new());
    for row in 0..rows {
        let own = [echo(), softened(40.0 + row as f32), softened(90.0)];
        let mut clip = steady(1 + row as u64, 0.0, 3.0);
        clip.height = row;
        clip.effects = vec![AudioEffect::Graph(own[0].clone())].into();
        let chain = vec![
            AudioEffect::Graph(own[1].clone()),
            filter.clone(),
            AudioEffect::Graph(own[2].clone()),
        ];
        let mut track = track(row, chain);
        track.gain = 1.0 / rows as f32;
        clips.push(clip);
        tracks.push(track);
        shows.extend(own);
    }
    let over = echo();
    let mut montage = montage(48_000, clips, tracks);
    montage.audio_layers = vec![AudioLayer {
        id: 90,
        height: rows,
        range: range(0.0, 3.0),
        style: montage.audio_clips[0].style.clone(),
        effects: vec![AudioEffect::Graph(over.clone())].into(),
        fade_in: MediaTime::ZERO,
        fade_out: MediaTime::ZERO,
    }];
    shows.push(over);
    (montage, shows)
}

#[test]
fn chains_clips_and_layers_share_the_departure_in_the_right_order() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let on_card = |nodes: &Graph, score| on_card(&gpu, settings(), nodes, score);
    let on_processor = |nodes: &Graph, score| on_processor(settings(), nodes, score);
    let mut openings = Vec::new();
    for rows in [1, 6] {
        let (montage, shows) = layered(rows, &on_card);
        let mut listening = Listening::from(0.4);
        openings.push(hear_unhurried(&mut listening, &montage, &gpu));
        for piece in 0..30 {
            let departures = hear_unhurried(&mut listening, &montage, &gpu);
            assert_eq!(departures, 1, "рядов {rows}, кусок {piece}");
        }
        shows.iter().for_each(assert_only_the_card);
        let end = listening.next as f64 / 48_000.0;
        let expected = layered(rows, &on_processor).0.as_exported(range(0.4, end));
        assert!(loudest(&expected) > 0.05);
        assert_close(&listening.told, &expected, WARMED, &format!("рядов {rows}"));
    }
    assert_eq!(openings[0], openings[1], "вступление рядов не считает");
    assert_lawful(&gpu);
}

/// Составные клипы читаются каждый своим кадром, и рейс им нужен посреди куска, у каждого свой. Но каждый такой рейс
/// дожидаются тут же, поэтому в пути их больше не становится.
#[test]
fn compound_clips_never_pile_departures_up() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let build = |prepare: &dyn Fn(&Graph, Score) -> TrackGraph| {
        let compounds = (0..12).map(|number| {
            let shows = choir(prepare, 2);
            let mut clip: AudioClip = steady(1 + number as u64, 0.0, 2.0);
            clip.height = number;
            let inner = stand_together(&shows);
            clip.segment = MediaSegment::new(Material::Montage(Arc::new(inner)), MediaTime::ZERO);
            (clip, shows)
        });
        let (clips, shows): (Vec<_>, Vec<_>) = compounds.unzip();
        let tracks = (0..clips.len()).map(|height| AudioTrack {
            gain: 1.0 / 12.0,
            ..track(height, Vec::new())
        });
        let tracks = tracks.collect();
        (montage(48_000, clips, tracks), shows.concat())
    };
    let (montage, shows) = build(&|nodes, score| on_card(&gpu, settings(), nodes, score));
    let mut listening = Listening::from(0.0);
    for _ in 0..30 {
        hear_unhurried(&mut listening, &montage, &gpu);
        let progress = gpu.progress(Lane::Sound).unwrap();
        assert!(progress.in_flight() <= 2, "{progress:?}");
    }
    shows.iter().for_each(assert_only_the_card);
    let end = listening.next as f64 / 48_000.0;
    let (reference, _) = build(&|nodes, score| on_processor(settings(), nodes, score));
    let expected = reference.as_exported(range(0.0, end));
    assert_close(&listening.told, &expected, WARMED, "составные клипы");
    assert_lawful(&gpu);
}

/// Видеокарта занята, а дорожек шестьдесят четыре. Кусок готовится быстрее, чем звучит, и очередь драйвера не полнеет:
/// в пути столько же отправок, сколько у одной дорожки.
#[test]
fn a_busy_card_never_sees_a_queue_of_tracks() {
    let gpu = card();
    let toil = Toil::new(&gpu);
    /// Свои два блока на кусок и мест у графа восемь: больше стольких рейсов одного графа не бывает. Ещё два держит
    /// сама нагрузка.
    const MOST: u64 = 8 + 2;
    let mut settings = usual();
    // Половина времени остаётся сведению: отладочная сборка медленнее настоящей.
    settings.live.waiting_share = 0.5;
    for count in [1, 64] {
        let shows = choir(|nodes, score| on_card(&gpu, settings, nodes, score), count);
        let montage = stand_together(&shows);
        let mut listening = Listening::from(0.0);
        listening.hear(&montage, 0.1);
        listening.slowest = Duration::ZERO;
        let (mut busiest, began) = (LaneProgress::default(), Instant::now());
        const SOUNDED: Duration = Duration::from_secs(1);
        toil.crowd(&gpu, Duration::from_millis(16), || {
            while listening.next < 48_000 + 4800 {
                listening.hear_one(&montage);
                let now = gpu.progress(Lane::Sound).unwrap();
                if now.in_flight() > busiest.in_flight() {
                    busiest = now;
                }
            }
        });
        let passed = began.elapsed();
        assert!(passed < SOUNDED, "дорожек {count}: {passed:?}");
        assert!(listening.slowest < STOCK, "{:?}", listening.slowest);
        assert!(
            (1..=MOST).contains(&busiest.in_flight()),
            "дорожек {count}: {busiest:?}"
        );
        assert_eq!(listening.issues, vec![]);
    }
    assert_lawful(&gpu);
}

/// У одного графа блок не записался на полпути. Сосед по отправке этого не слышит: его блоки уехали и посчитаны
/// видеокартой, а отказавшего подхватил эталон, и причина названа.
#[test]
fn a_block_that_fails_to_record_stays_ashore() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let (nodes, score) = echoing();
    let listener = listener(Urgency::Live);
    let shows = [(); 2].map(|()| on_card(&gpu, settings(), &nodes, score.clone()));
    let mut benches = [0, 1].map(|number: usize| Bench::beside(&shows[number], STEREO, &listener));
    let mut told = [Vec::new(), Vec::new()];
    benches.iter_mut().for_each(|bench| bench.begin(0, hiss));
    for piece in 0..60 {
        if piece == 20 {
            benches[0].run.refuse_next_block();
        }
        for (bench, told) in benches.iter_mut().zip(&mut told) {
            // Рейс у соседей общий: блоки первого ждут в нём, пока второй грузит свои.
            told.extend(bench.gather(512, 128, hiss));
        }
        listener.allowance.earn(Duration::from_millis(10));
        listener.convoy.depart();
    }
    let reference = on_processor(settings(), &nodes, score);
    let expected = heard(&reference, STEREO, told[0].len() / 2, hiss);
    for told in &told {
        assert_close(told, &expected, WARMED, "после отказа");
    }
    assert_only_the_card(&shows[1]);
    let refused = shows[0].graph().report();
    assert!(
        refused.is_card_gone && refused.reference_blocks > 50,
        "{refused:?}"
    );
    assert!(matches!(
        benches[0].run.take_complaint(),
        Some(GraphFailure::Card(_))
    ));
    assert_eq!(benches[1].run.take_complaint(), None);
    assert_lawful(&gpu);
}

/// Граф вступает и прогревается, пока сосед звучит. Прогрев едет отдельно и после: звучащий блок его не ждёт, хотя
/// погружен позже.
#[test]
fn a_warm_up_rides_behind_the_sounding_blocks() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let (nodes, score) = echoing();
    let show = on_card(&gpu, settings(), &nodes, score);
    let listener = listener(Urgency::Live);
    let [mut sounding, mut joining] = [(); 2].map(|()| Bench::beside(&show, STEREO, &listener));
    sounding.begin(0, hiss);
    sounding.take(512, 128, hiss);
    let warm_up = settings().file.block_frames as usize;
    joining.run.begin(0, 100_000);
    let before = sent(&gpu);
    let mut ready = Vec::new();
    joining
        .run
        .process(&vec![0.1; 2 * warm_up * 2], &mut ready)
        .unwrap();
    sounding.gather(512, 128, hiss);
    assert_eq!((sent(&gpu), ready.len()), (before, 0), "оба ещё грузятся");
    assert_eq!(listener.convoy.depart(), Departure::Left);
    assert_eq!(sent(&gpu) - before, 2);
    assert_lawful(&gpu);
}

/// Клип правят прямо под головкой. С графом, который ничего не меняет, слышно то же, что и без него: подача входа вперёд
/// не путает, какой клип здесь обрывается, какой нарастает, а какой просто звучит дальше.
#[test]
fn an_edit_under_the_head_sounds_the_same_with_a_graph() {
    let gpu = card();
    let nodes = graph(vec![built_in("gain")], vec![link(ENTRY, 1, "input")]);
    let show = on_card(&gpu, settings(), &nodes, Score::default());
    let clip = |id| audio_clip(id, noise(48_000, 1), 0.0, 2.0, 0.5);
    let paced = |numerator, denominator| {
        let mut clip = clip(1);
        clip.segment.pace = Pace::Steady(PlaybackSpeed {
            numerator,
            denominator,
        });
        clip
    };
    let moved = |mut clip: AudioClip| {
        clip.segment.source_start = seconds(0.8);
        clip
    };
    let trimmed = audio_clip(1, noise(48_000, 1), 0.0, 0.2, 0.5);
    let edits = [
        ("место в файле", clip(1), moved(clip(1))),
        ("другой клип", clip(1), clip(2)),
        ("скорость", clip(1), paced(1, 2)),
        ("обрезан", clip(1), trimmed),
        // Цепочка скорости после прыжка входит в ход заново: обрыв обязан дочитать её с того же места.
        ("место ускоренного", paced(3, 2), moved(paced(3, 2))),
    ];
    for (about, before, after) in edits {
        let heard = |effects: Vec<AudioEffect>| {
            let with = |mut clip: AudioClip| {
                clip.effects = effects.clone().into();
                // Соседняя дорожка звучит всё время: правка её не касается.
                let mut neighbour = steady(9, 0.0, 2.0);
                neighbour.height = 1;
                montage(48_000, vec![clip, neighbour], Vec::new())
            };
            let mut listening = Listening::from(0.1);
            listening.mixer.set_soft_edge(SoftEdge::default());
            listening.hear(&with(before.clone()), 0.4);
            listening.hear(&with(after.clone()), 0.8);
            assert_eq!(listening.issues, vec![], "{about}");
            listening.told
        };
        let plain = heard(Vec::new());
        let graphed = heard(vec![AudioEffect::Graph(show.clone())]);
        assert_close(&graphed, &plain, AGREEMENT, about);
    }
    assert_only_the_card(&show);
    assert_lawful(&gpu);
}

const PATIENT: Patience = Patience {
    now: Duration::from_secs(20),
    since_departure: None,
};
const HURRIED: Patience = Patience {
    now: Duration::ZERO,
    since_departure: None,
};

/// Порядок рейсов: звучащее раньше догоняющего, но собственный прогрев граф не обгоняет. Снятый груз не едет.
#[test]
fn the_convoy_keeps_the_order_that_matters() {
    let gpu = card();
    let store = gpu.create_storage(Purpose::Sound, 64).unwrap();
    let draft = || {
        let mut draft = Draft::default();
        draft.clear(&store);
        draft
    };
    let convoy = Convoy::default();
    let [first, second, third] = [(); 3].map(|()| Shipper::default());
    assert_eq!(convoy.depart(), Departure::NothingLoaded);
    let warming = convoy.load(&gpu, &first, Haste::CatchingUp, draft());
    let sounding = convoy.load(&gpu, &second, Haste::Sounding, draft());
    let after_warming = convoy.load(&gpu, &first, Haste::Sounding, draft());
    assert!(Rc::ptr_eq(&warming, &after_warming));
    assert!(!Rc::ptr_eq(&warming, &sounding));
    let dropped = convoy.load(&gpu, &third, Haste::Sounding, draft());
    assert!(Rc::ptr_eq(&sounding, &dropped), "рейс на всех один");
    convoy.unload(&third);
    // Ждать некогда — ради одного блока отправлять незачем.
    let answer = convoy.wait(&gpu, &sounding, HURRIED).unwrap();
    assert_eq!((answer, sent(&gpu)), (Readiness::Late, 0));
    let answer = convoy.wait(&gpu, &sounding, PATIENT).unwrap();
    assert_eq!((answer, sent(&gpu)), (Readiness::Ready, 2));
    let mark = |voyage: &convoy::Voyage| voyage.departed().unwrap().unwrap().mark.number();
    assert_eq!((mark(&sounding), mark(&warming)), (1, 2));
    // Только снятый груз — это пустой рейс, и он не уходит.
    convoy.load(&gpu, &third, Haste::Sounding, draft());
    convoy.unload(&third);
    assert_eq!(convoy.depart(), Departure::NothingLoaded);
    gpu.wait_idle(PATIENT.now).unwrap();
    assert_eq!(convoy.tidy_up(), Tidiness::Done);
    assert_lawful(&gpu);
}

/// Видеокарта рейс не приняла. Об этом узнаёт каждый, кто на нём ехал, а места блоков снова свободны.
#[test]
fn a_refused_voyage_tells_everyone_aboard() {
    let gpu = card();
    let convoy = Convoy::default();
    let shippers = [(); 2].map(|()| Shipper::default());
    let voyages = shippers
        .each_ref()
        .map(|shipper| convoy.load(&gpu, shipper, Haste::Sounding, Draft::default()));
    let refusal = gpu::GpuError::Lost("проверка".into());
    voyages[0].settle(Err(refusal.clone()));
    for voyage in &voyages {
        assert_eq!(convoy.wait(&gpu, voyage, PATIENT), Err(refusal.clone()));
    }
    let mut slots = slots::Slots::new(1);
    let slot = slots.claim().unwrap();
    slots.send(
        slot,
        slots::Sent {
            block: sound::Block {
                first_frame: 0,
                frames: 64,
                rate: SampleRate::new(48_000).unwrap(),
                layout: sound::Layout::interleaved(2),
                direction: sound::Direction::Forward,
                generation: sound::Generation::default(),
            },
            patience: Duration::ZERO,
            voyage: voyages[1].clone(),
            is_stale: false,
        },
    );
    assert!(slots.claim().is_none());
    slots.start_over();
    slots
        .reclaim(|_| unreachable!("видеокарта такого рейса не видела"))
        .unwrap();
    assert!(slots.claim().is_some());
}

/// Очередь драйвера полна чужой работой. Отправка не встаёт вместе с потоком звука: груз остаётся и уезжает, когда
/// место появится, в том же порядке.
#[test]
fn a_full_queue_leaves_the_load_for_the_next_time() {
    let gpu = card();
    let toil = Toil::new(&gpu);
    let store = gpu.create_storage(Purpose::Sound, 64).unwrap();
    let (convoy, shipper) = (Convoy::default(), Shipper::default());
    let load = |haste| {
        let mut draft = Draft::default();
        draft.clear(&store);
        convoy.load(&gpu, &shipper, haste, draft)
    };
    let stuck = toil.occupy(&gpu, Duration::from_millis(400));
    while gpu.has_room(Lane::Sound).unwrap() {
        gpu.sound_computation().unwrap().submit().unwrap();
    }
    let (sounding, warming) = (load(Haste::Sounding), load(Haste::CatchingUp));
    let began = Instant::now();
    assert_eq!(convoy.depart(), Departure::NoRoom);
    assert_eq!(convoy.tidy_up(), Tidiness::CardIsBusy);
    assert!(sounding.is_loading() && warming.is_loading());
    assert!(!gpu.is_finished(stuck).unwrap(), "никто не ждал");
    assert!(began.elapsed() < Duration::from_millis(200));
    let answer = convoy.wait(&gpu, &warming, PATIENT).unwrap();
    assert_eq!(answer, Readiness::Ready);
    let mark = |voyage: &convoy::Voyage| voyage.departed().unwrap().unwrap().mark.number();
    assert_eq!(mark(&sounding) + 1, mark(&warming));
    assert_lawful(&gpu);
}
