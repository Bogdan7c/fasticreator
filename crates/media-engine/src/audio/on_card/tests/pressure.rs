//! Графы внутри сведения, пока идёт игра, а видеокарта не успевает или узел ломается. Запас проигрывателя один на весь
//! монтаж, поэтому и меряется здесь кусок всего сведения, а не отдельный граф.
use super::{
    lateness::echoing,
    montages::{montage, range, track},
    toil::Toil,
    *,
};
use crate::{
    audio::{AudioMixer, LayerIssue, lookahead},
    test_support::{audio_clip, media},
    time::MediaTime,
    timeline::{AudioClip, AudioEffect, AudioLayer, AudioTrack, Timeline},
};
use std::time::Instant;

const RATE: u32 = 48_000;
/// Столько отсчётов за раз просит проигрыватель.
pub(super) const BLOCK_FRAMES: usize = 512;

/// Сведение, у которого звук просят кусками, как это делает проигрыватель.
pub(super) struct Listening {
    pub(super) mixer: AudioMixer,
    pub(super) next: i64,
    pub(super) told: Vec<f32>,
    /// Самый долгий кусок.
    pub(super) slowest: Duration,
    pub(super) issues: Vec<LayerIssue>,
}

impl Listening {
    pub(super) fn from(start: f64) -> Self {
        let mut mixer = AudioMixer::new();
        mixer.set_urgency(Urgency::Live);
        Self {
            mixer,
            next: place(start),
            told: Vec::new(),
            slowest: Duration::ZERO,
            issues: Vec::new(),
        }
    }

    pub(super) fn hear_one(&mut self, montage: &Timeline) {
        let mut block = vec![0.0; BLOCK_FRAMES * 2];
        let began = Instant::now();
        let issues = self
            .mixer
            .mix(montage, montage.audio, self.next, &mut block);
        self.slowest = self.slowest.max(began.elapsed());
        self.issues.extend(issues);
        self.next += BLOCK_FRAMES as i64;
        self.told.extend(block);
    }

    /// Проигрыватель долго играет из запаса и ничего не готовит: всё время, потраченное на ожидания, окупилось.
    pub(super) fn recover(&self) {
        let enough_for_any_debt = Duration::from_secs(60);
        self.mixer.listener.allowance.earn(enough_for_any_debt);
    }

    /// Слушает монтаж до отсчёта, который звучит на секунде `end`.
    pub(super) fn hear(&mut self, montage: &Timeline, end: f64) {
        while self.next < place(end) {
            self.hear_one(montage);
        }
    }

    /// Слушает, пока `is_enough` не ответит.
    fn hear_until(&mut self, montage: &Timeline, mut is_enough: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !is_enough() {
            assert!(Instant::now() < deadline, "не дождались");
            self.hear_one(montage);
        }
    }
}

fn place(seconds: f64) -> i64 {
    (seconds * f64::from(RATE)).round() as i64
}

/// Клип, который всё время стоит на одном уровне: любой скачок виден сразу.
pub(super) fn steady(id: u64, start: f64, end: f64) -> AudioClip {
    let level = media(
        "graph-steady.wav",
        "-f lavfi -i aevalsrc=0.25|0.25:s=48000:d=5 -c:a pcm_f32le",
    );
    audio_clip(id, level, start, end, 0.0)
}

pub(super) fn on_track(height: usize, show: &TrackGraph) -> AudioTrack {
    track(height, vec![AudioEffect::Graph(show.clone())])
}

/// Обычные сроки, те, с которыми граф играет у человека.
pub(super) fn usual() -> GraphSettings {
    GraphSettings::default()
}

/// Самый долгий кусок, который ещё не опустошит запас проигрывателя: треть секунды звука.
pub(super) const STOCK: Duration = Duration::from_millis(300);

/// Видеокарта всё время опаздывает, а графов несколько. Вместе они отнимают столько же времени, сколько отнял бы один:
/// звук готовится быстрее, чем играет, сколько бы дорожек ни было. Восемь графов заполнили бы очередь драйвера, и тогда
/// ждала бы уже сама отправка, мимо всякого запаса.
#[test]
fn many_graphs_wait_no_longer_than_one() {
    let gpu = card();
    let toil = Toil::new(&gpu);
    let mut settings = usual();
    // Половина времени остаётся сведению: отладочная сборка медленнее настоящей.
    settings.live.waiting_share = 0.5;
    let live = settings.live;
    for count in [1, 2, 4, 8] {
        let shows: Vec<TrackGraph> = (0..count)
            .map(|_| {
                let (nodes, score) = echoing();
                on_card(&gpu, settings, &nodes, score)
            })
            .collect();
        let tracks = shows.iter().enumerate();
        let tracks = tracks.map(|(height, show)| on_track(height, show));
        let montage = montage(RATE, Vec::new(), tracks.collect());
        let mut listening = Listening::from(0.0);
        listening.hear(&montage, 0.1);
        listening.slowest = Duration::ZERO;
        let spent = || -> Duration {
            let reports = shows.iter().map(|show| show.graph().report());
            reports
                .map(|report| report.waited + report.reference_time)
                .sum()
        };
        let (before, began) = (spent(), Instant::now());
        let sounded = Duration::from_secs(2);
        toil.crowd(&gpu, Duration::from_millis(16), || {
            listening.hear(&montage, 2.1);
        });
        let (spent, passed) = (spent() - before, began.elapsed());
        // Запас целиком, долг эталона сверх него и доля сыгранного. Последнее ожидание бывает чуть дольше срока.
        let most = live.patience * 2
            + live.catch_up_patience
            + sounded.mul_f32(live.waiting_share)
            + Duration::from_millis(50);
        assert!(spent < most, "графов {count}: {spent:?}, можно {most:?}");
        assert!(
            passed < sounded,
            "графов {count}: {passed:?} на {sounded:?} звука"
        );
        assert!(
            listening.slowest < STOCK,
            "графов {count}: кусок {:?}",
            listening.slowest
        );
        let late = shows.iter().map(|show| show.graph().report().late_blocks);
        assert!(late.sum::<u64>() > 0, "видеокарта успевала");
        assert_eq!(listening.issues, vec![]);
    }
    assert_lawful(&gpu);
}

/// Граф вступает посреди игры, а видеокарта занята почти на полсекунды: клип начался, с дорожки сняли тишину. Долго
/// ждать разрешено только до пуска, а сейчас звук уже идёт. Блоки подхватывает эталон, и слышно то же самое.
#[test]
fn a_graph_that_joins_while_playing_gets_no_extra_patience() {
    let gpu = card();
    let toil = Toil::new(&gpu);
    let nodes = graph(vec![built_in("gain")], vec![link(ENTRY, 1, "input")]);
    let show = on_card(&gpu, usual(), &nodes, Score::default());
    let first = steady(1, 0.0, 3.0);
    // Дорожки две: одна звучит всё время, вторая вступает на первой секунде.
    let with = |second: AudioClip, gain: f32| {
        let mut second = second;
        second.height = 1;
        let mut own = on_track(1, &show);
        own.gain = gain;
        let tracks = vec![track(0, Vec::new()), own];
        montage(RATE, vec![first.clone(), second], tracks)
    };
    let begins = with(steady(2, 1.0, 3.0), 1.0);
    let (muted, heard) = (
        with(steady(2, 0.0, 3.0), 0.0),
        with(steady(2, 0.0, 3.0), 1.0),
    );
    for (about, before, after) in [("клип", &begins, &begins), ("громкость", &muted, &heard)]
    {
        let covered = show.graph().report().reference_blocks;
        let mut listening = Listening::from(0.5);
        let joins = (place(1.0) - place(0.5)) / BLOCK_FRAMES as i64 * BLOCK_FRAMES as i64;
        let joins = (place(0.5) + joins) as f64 / f64::from(RATE);
        listening.hear(before, joins);
        assert_eq!(loudest(&listening.told), 0.25, "{about}");
        listening.slowest = Duration::ZERO;
        let stuck = toil.occupy(&gpu, Duration::from_millis(450));
        listening.hear(after, 1.5);
        assert!(
            listening.slowest < STOCK / 2,
            "{about}: {:?}",
            listening.slowest
        );
        assert!(show.graph().report().reference_blocks > covered, "{about}");
        assert_eq!(listening.told.last(), Some(&0.5), "{about}");
        gpu.wait(stuck, Duration::from_secs(20)).unwrap();
    }
    assert_lawful(&gpu);
}

/// Узел из папки, который делает звук в пятьдесят раз тише, а на отсчёте 30 000 выдаёт не-число, если ручку не убавить.
fn breaking_node() -> Node {
    let description = "format_version = 1
id = \"breaking\"
version = 1
name = \"Breaking\"
about = \"Quiet at first, not a number later\"
kind = \"effect\"
over = \"frames\"
on_silence = \"sleeps\"
[[input]]
id = \"input\"
[[knob]]
id = \"level\"
name = \"Level\"
about = \"Loudness\"
type = \"float\"
unit = \"percent\"
default = 100
slider = [0, 100]
";
    let shader = "fn sound(frame: u32, channel: u32) -> f32 {
    if moment(frame) == 30000u && level(frame) > 0.5 { return bitcast<f32>(0x7fc00000u + channel); }
    return input(frame, channel) * 0.02 * level(frame);
}";
    Node::from_files(NodeFiles::new(description, shader)).unwrap()
}

/// Узел без эталона сломался посреди игры. Вместо него звучит объявленная политика, а не голый клип на полной
/// громкости: ни скачка, ни пропущенного счётчика. Причина названа один раз. После прыжка и с другими ручками узел
/// пробуют снова.
#[test]
fn a_node_that_breaks_while_playing_gives_way_to_the_policy() {
    let gpu = card();
    let nodes = graph(vec![breaking_node()], vec![link(ENTRY, 1, "input")]);
    const QUIET: f32 = 0.005;
    for (policy, settles_at) in [(LatePolicy::Silence, 0.0), (LatePolicy::Unprocessed, 0.25)] {
        let mut settings = settings();
        settings.late = policy;
        let show = on_card(&gpu, settings, &nodes, Score::default());
        let montage_of = |show| montage(RATE, vec![steady(1, 0.0, 3.0)], vec![on_track(0, show)]);
        let montage = montage_of(&show);
        let mut listening = Listening::from(0.0);
        for turn in ["сначала", "после прыжка"] {
            listening.mixer.begin_playing(1.0);
            (listening.next, listening.told) = (0, Vec::new());
            listening.hear(&montage, 1.0);
            let told = &listening.told;
            assert!(
                (told[40_000] - QUIET).abs() < AGREEMENT,
                "{turn}: {}",
                told[40_000]
            );
            assert_eq!(told.last(), Some(&settles_at), "{turn}: {policy:?}");
            let report = show.graph().report();
            assert!(
                report.missed_blocks > 50 && report.is_card_gone,
                "{report:?}"
            );
        }
        let score = Score::default().with_knob(NodeKey(1), id("level"), 40.0);
        let fixed = TrackGraph::new(show.graph().clone(), score).unwrap();
        listening.hear(&montage_of(&fixed), 1.5);
        let last = listening.told.last().unwrap();
        assert!((last - QUIET * 0.4).abs() < AGREEMENT, "{policy:?}: {last}");
        let glide = f64::from(RATE) * settings.seam.as_secs_f64();
        let most = 0.25 / glide as f32 * 1.01;
        let worst = steepest(&listening.told);
        assert!(worst <= most, "{policy:?}: {worst}");
        let [issue] = &listening.issues[..] else {
            panic!("ждали одну причину: {:?}", listening.issues);
        };
        assert!(issue.error.to_string().contains("breaking"), "{issue:?}");
    }
    assert_lawful(&gpu);
}

/// Граф тяжёлый, и догнать опоздавшую видеокарту процессору не по силам. Кусок звука от этого не растягивается: звучит
/// спад, а потом видеокарта возвращается.
#[test]
fn a_heavy_reference_never_empties_the_stock_of_the_player() {
    let gpu = card();
    let toil = Toil::new(&gpu);
    let nodes = graph(
        vec![built_in("sine"), built_in("gain"), built_in("delay")],
        vec![link(node(1), 2, "input"), link(node(2), 3, "input")],
    );
    let score = Score::default().with_knob(NodeKey(1), id("voices"), 1024.0);
    let show = on_card(&gpu, usual(), &nodes, score);
    let montage = montage(RATE, Vec::new(), vec![on_track(0, &show)]);
    let mut listening = Listening::from(3.0);
    listening.hear(&montage, 3.2);
    listening.slowest = Duration::ZERO;
    let stuck = toil.occupy(&gpu, Duration::from_millis(400));
    let report = || show.graph().report();
    listening.hear_until(&montage, || gpu.is_finished(stuck).unwrap());
    assert!(listening.slowest < STOCK, "{:?}", listening.slowest);
    assert!(report().late_blocks > 0, "{:?}", report());
    assert_eq!(listening.issues, vec![]);
    assert_lawful(&gpu);
}

/// На весь прогрев у эталона времени нет, а видеокарта застряла надолго. Звук всё равно есть сразу: эталон проходит конец
/// прогрева и ведёт дальше, а точным становится сам, ещё до возвращения видеокарты.
#[test]
fn a_reference_takes_over_at_once_and_grows_exact_by_itself() {
    let gpu = card();
    let toil = Toil::new(&gpu);
    let (nodes, score) = echoing();
    let score = score.with_knob(NodeKey(2), id("voices"), 256.0);
    let montage_of = |show: &TrackGraph| montage(RATE, Vec::new(), vec![on_track(0, show)]);
    let reference = montage_of(&on_processor(usual(), &nodes, score.clone()));
    // Машины бывают разные: сразу эталону дают малую часть времени, которое догонять придётся этой.
    let whole = (0..5).map(|_| {
        let began = Instant::now();
        reference.as_exported(range(1.0, 1.7));
        began.elapsed()
    });
    let mut settings = usual();
    settings.live.patience = Duration::from_millis(10);
    settings.live.catch_up_patience = whole.min().unwrap() / 8;
    let show = on_card(&gpu, settings, &nodes, score);
    let montage = montage_of(&show);
    let mut listening = Listening::from(2.0);
    listening.hear(&montage, 2.1);
    let stuck = toil.occupy(&gpu, Duration::from_millis(2500));
    let report = || show.graph().report();
    let (rough, exact) = (report().rough_blocks, report().exact_returns);
    listening.hear_until(&montage, || report().reference_blocks > 0);
    let taken_over = listening.told.len();
    listening.hear_until(&montage, || report().exact_returns > exact);
    assert!(
        !gpu.is_finished(stuck).unwrap(),
        "видеокарта вернулась раньше"
    );
    let told = report();
    assert!(told.rough_blocks > rough, "прошёл весь прогрев: {told:?}");
    let end = listening.next as f64 / f64::from(RATE);
    let expected = reference.as_exported(range(2.0, end));
    // Последний кусок уже точен целиком.
    let last = expected.len() - BLOCK_FRAMES * 2;
    assert_close(
        &listening.told[last..],
        &expected[last..],
        WARMED,
        "эталон догнал",
    );
    // А до этого в звуке не хватало только эха старых ударов: тон, который слышен всё время, никуда не пропадал.
    let ends = |sound: &[f32]| loudest(&sound[taken_over..taken_over + 9600]);
    let (heard, wanted) = (ends(&listening.told), ends(&expected));
    assert!(heard > wanted * 0.5, "{heard} вместо {wanted}");
    gpu.wait(stuck, Duration::from_secs(20)).unwrap();
    assert_lawful(&gpu);
}

/// Клип кончился, звучит эхо, и тут на то же место ставят ещё один эффект. Эхо не обрывается: дальше слышно то же, что
/// получит файл. На дорожке, на слое и на самом клипе, до графа и после него.
#[test]
fn a_new_neighbour_does_not_cut_the_echo() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let echo = graph(vec![built_in("delay")], vec![link(ENTRY, 1, "input")]);
    let score = Score::default()
        .with_knob(NodeKey(1), id("time"), 0.1)
        .with_knob(NodeKey(1), id("feedback"), 70.0);
    let show = on_card(&gpu, settings(), &echo, score);
    let echo = AudioEffect::Graph(show.clone());
    // Срез выше слышимого: сам он звука почти не меняет.
    let cut = AudioEffect::LowPass {
        frequency_hz: 20_000.0,
    };
    let beep = || {
        let sound = media(
            "graph-beep.wav",
            "-f lavfi -i aevalsrc=exprs='0.5*sin(2*PI*440*t)*lt(t\\,0.1)|0.5*sin(2*PI*440*t)*lt(t\\,0.1)':s=48000:d=5 -c:a pcm_f32le",
        );
        audio_clip(1, sound, 0.0, 3.0, 0.0)
    };
    let on_track = |effects: Vec<AudioEffect>| montage(RATE, vec![beep()], vec![track(0, effects)]);
    let on_clip = |effects: Vec<AudioEffect>| {
        let mut clip = beep();
        clip.effects = effects.into();
        montage(RATE, vec![clip], Vec::new())
    };
    let on_layer = |effects: Vec<AudioEffect>| {
        let mut montage = montage(RATE, vec![beep()], Vec::new());
        montage.audio_layers = vec![AudioLayer {
            id: 90,
            height: 1,
            range: range(0.0, 3.0),
            style: montage.audio_clips[0].style.clone(),
            effects: effects.into(),
            fade_in: MediaTime::ZERO,
            fade_out: MediaTime::ZERO,
        }];
        montage
    };
    type Place<'a> = (&'a str, &'a dyn Fn(Vec<AudioEffect>) -> Timeline);
    let places: [Place<'_>; 3] = [
        ("дорожка", &on_track),
        ("клип", &on_clip),
        ("слой", &on_layer),
    ];
    for (about, place_on) in places {
        let before = place_on(vec![echo.clone()]);
        for effects in [
            vec![echo.clone(), cut.clone()],
            vec![cut.clone(), echo.clone()],
        ] {
            let after = place_on(effects);
            let mut listening = Listening::from(0.0);
            listening.hear(&before, 0.62);
            // Правку слышно чуть позже: лимитер уже прочитал звук на свой запас вперёд.
            let changed = listening.told.len() + lookahead(RATE) * 2;
            listening.hear(&after, 1.5);
            let end = listening.next as f64 / f64::from(RATE);
            let mut expected = before.as_exported(range(0.0, end));
            expected[changed..].copy_from_slice(&after.as_exported(range(0.0, end))[changed..]);
            assert!(
                loudest(&expected[changed..changed + 9600]) > 0.01,
                "{about}: эхо ещё звучит"
            );
            assert_close(&listening.told, &expected, WARMED, about);
            assert_eq!(listening.issues, vec![], "{about}");
        }
    }
    assert_only_the_card(&show);
    assert_lawful(&gpu);
}
