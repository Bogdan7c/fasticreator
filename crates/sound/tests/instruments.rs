//! Инструменты на слух: высота, длина, чистота и тишина. Меряется сам звук, а не то, из чего он сделан.
mod support;

use sound::*;
use support::*;

const RATES: [u32; 2] = [44_100, 48_000];

/// Один ровный голос: у него легче всего измерить высоту.
fn plain(name: &str) -> Score {
    match name {
        "pad" => Score::default().set(&[
            ("voices", 1.0),
            ("detune", 0.0),
            ("motion", 0.0),
            ("attack", 0.01),
            ("release", 0.1),
        ]),
        "bass" => Score::default().set(&[("sub", 0.0), ("release", 0.1)]),
        "bell" => Score::default().set(&[("decay", 4.0), ("width", 0.0)]),
        _ => Score::default().set(&[("decay", 1.5)]),
    }
}

/// Самая громкая частота каждой ноты — та, что записана в партитуре, до полутора сотых полутона, на обеих частотах
/// звука и на дробной высоте.
#[test]
fn every_instrument_plays_the_pitch_of_the_note() {
    for name in ["pad", "bass", "bell", "drum", "impact"] {
        for rate in RATES {
            for pitch in [43.0, 57.0, 69.5, 81.0] {
                let score = plain(name).plus_notes(KEY, vec![note(1, 0.05, 1.25, pitch)]);
                // Барабан сначала роняет высоту, поэтому слушают после.
                let sound = heard(&alone(name), &score, 1.3, rate).part(0.35, 1.2);
                let expected = Pitch(pitch).hertz();
                let (hertz, _) = sound.spectrum().loudest(expected * 0.7, expected * 1.4);
                let cents = 1200.0 * (hertz / expected).log2();
                assert!(
                    cents.abs() < 1.5,
                    "{name}, {rate} Гц, {pitch}: {cents:.2} сотых"
                );
            }
        }
    }
}

/// До ноты — ни звука, после её хвоста — тоже. Начало и конец стоят на своих отсчётах, на стыке блоков или нет.
#[test]
fn a_note_begins_and_ends_on_time() {
    for (name, ends_after) in [("pad", 0.1), ("bass", 0.1), ("bell", 0.0)] {
        for from in [0.25, 0.256] {
            let to = from + 0.5;
            let score = plain(name).plus_notes(KEY, vec![note(1, from, to, 60.0)]);
            let sound = heard(&alone(name), &score, 6.0, RATE);
            let frame = |seconds: f64| (seconds * f64::from(RATE)).round() as usize;
            let is_silent = |range: &[[f32; 2]]| range.iter().all(|one| *one == [0.0; 2]);
            assert!(
                is_silent(&sound.frames[..frame(from)]),
                "{name}: звук раньше ноты"
            );
            let soon = sound.part(from, from + 0.02).peak();
            assert!(soon > 0.01, "{name}: нота опоздала, {soon}");
            // Колокольчик звенит, сколько умеет: четыре секунды с начала ноты.
            let end = if name == "bell" {
                from + 4.0
            } else {
                to + ends_after
            };
            assert!(
                sound.part(end - 0.05, end).peak() > 0.0,
                "{name}: хвост оборван"
            );
            assert!(
                is_silent(&sound.frames[frame(end) + 2..]),
                "{name}: звук после хвоста"
            );
        }
    }
}

/// Верхние ноты не дают ложных призвуков: всё, что не кратно высоте, тише −100 дБ от самой ноты. На 44,1 кГц края
/// слышимого ближе всего.
#[test]
fn high_notes_have_no_false_tones() {
    for name in ["pad", "bass", "bell"] {
        for pitch in [96.3, 108.0, 115.4] {
            let bright = [("brightness", 100.0), ("metal", 0.0)];
            let own = node(name);
            let known: Vec<_> = bright
                .into_iter()
                .filter(|(knob, _)| own.knob(id(knob)).is_some())
                .collect();
            let score = plain(name).set(&known);
            let score = score.plus_notes(KEY, vec![note(1, 0.0, 1.0, pitch)]);
            let sound = heard(&alone(name), &score, 1.0, 44_100).part(0.2, 0.95);
            let spectrum = sound.spectrum();
            let hertz = Pitch(pitch).hertz();
            let (_, own) = spectrum.loudest(hertz * 0.9, hertz * 1.1);
            let mut alien = 0.0f64;
            for (step, loudness) in spectrum.loudness.iter().enumerate() {
                let here = step as f64 * spectrum.hertz_a_step;
                let from_harmonic = (here / hertz - (here / hertz).round()).abs() * hertz;
                if from_harmonic > 25.0 || here < hertz * 0.5 {
                    alien = alien.max(*loudness);
                }
            }
            let apart = decibels(alien / own);
            assert!(apart < -100.0, "{name}, {pitch}: призвук {apart:.1} дБ");
        }
    }
}

/// Тёмная низкая нота не звучит выше трёх килогерц ни в начале, ни при отпускании, ни когда её вытесняют, ни когда
/// партитуру правят под звуком. Щелчок — это звук всех частот сразу, и здесь его было бы видно.
#[test]
fn notes_never_click() {
    let soft = [
        ("brightness", 0.0),
        ("punch", 0.0),
        ("attack", 0.03),
        ("release", 0.05),
    ];
    for name in ["pad", "bass"] {
        let own = node(name);
        let known: Vec<_> = soft
            .into_iter()
            .filter(|(knob, _)| own.knob(id(knob)).is_some())
            .collect();
        let most = u64::from(own.notes().unwrap().most);
        // Нот в полтора раза больше, чем мест: каждая следующая вытесняет самую старую.
        let crowd = (0..most * 3 / 2).map(|number| {
            let from = 0.1 + number as f64 * 0.013;
            note(number, from, 1.5, 36.0 + (number % 5) as f32)
        });
        let single = vec![note(1, 0.1, 0.9, 38.0)];
        for (about, notes) in [("одна", single), ("толпа", crowd.collect())] {
            let score = Score::default().set(&known).plus_notes(KEY, notes);
            let sound = heard(&alone(name), &score, 2.0, RATE);
            let worst = loudest_moment_above(&sound, 3000.0);
            let allowed = if about == "одна" { -85.0 } else { -68.0 };
            assert!(worst < allowed, "{name}, {about}: щелчок {worst:.1} дБ");
        }
    }
}

/// Громче всего верх звучит вот настолько: звук режут на мгновения по пять миллисекунд и в каждом смотрят, что выше
/// среза.
fn loudest_moment_above(sound: &Sound, hertz: f64) -> f64 {
    let middle = sound.middle();
    let window = 512;
    let moments = middle.windows(window).step_by(window / 4);
    let loud = moments.map(|moment| Spectrum::of(moment, sound.rate).band(hertz, 24_000.0));
    decibels(loud.fold(0.0, f64::max))
}

/// Постоянной составляющей нет: динамик не держат сдвинутым ни долгая нота, ни шум.
#[test]
fn nothing_pushes_the_speaker_aside() {
    for name in ["pad", "bass", "bell", "drum", "impact", "wind"] {
        let own = node(name);
        let mut score = Score::default();
        if own.notes().is_some() {
            score = score.plus_notes(KEY, vec![note(1, 0.0, 3.0, 45.0)]);
        } else if own.hits().is_some() {
            score = score.with_strikes(KEY, vec![strike(1, 0.0)]);
        }
        let sound = heard(&alone(name), &score, 6.0, RATE);
        for channel in [0, 1] {
            let samples = sound.channel(channel);
            let shift = samples.iter().sum::<f64>() / samples.len() as f64;
            let apart = shift.abs() / sound.peak();
            assert!(apart < 1e-3, "{name}, канал {channel}: сдвиг {apart:e}");
        }
    }
}

/// Взял и звучит: на заводских ручках каждый инструмент слышен, не перегружен и живёт в обоих каналах.
#[test]
fn every_instrument_sounds_well_out_of_the_box() {
    for name in ["pad", "bass", "bell", "drum", "impact", "wind"] {
        let own = node(name);
        let mut score = Score::default();
        if own.notes().is_some() {
            score = score.plus_notes(KEY, vec![note(1, 0.0, 2.0, 50.0)]);
        }
        let sound = heard(&alone(name), &score, 2.5, RATE);
        let peak = sound.peak();
        assert!((0.12..0.95).contains(&peak), "{name}: пик {peak:.3}");
        let sides = [0, 1].map(|channel| {
            let samples = sound.channel(channel);
            samples.iter().map(|sample| sample * sample).sum::<f64>()
        });
        let balance = decibels((sides[0] / sides[1]).sqrt());
        assert!(balance.abs() < 3.0, "{name}: перекос {balance:.1} дБ");
        // Бас стоит ровно посередине, остальные расходятся вширь.
        let differs = sound
            .frames
            .iter()
            .any(|[left, right]| (left - right).abs() > 1e-3);
        assert_eq!(differs, name != "bass", "{name}");
    }
}

/// Панорама ноты слышна: нота, поставленная влево, в правом канале молчит.
#[test]
fn a_note_stands_where_its_pan_puts_it() {
    for name in ["bass", "drum", "bell"] {
        let left = note(1, 0.0, 0.5, 50.0).with(id("pan"), -100.0);
        let own = node(name);
        let score = if own.knob(id("width")).is_some() {
            Score::default().set(&[("width", 0.0)])
        } else {
            Score::default()
        };
        let sound = heard(&alone(name), &score.plus_notes(KEY, vec![left]), 1.0, RATE);
        let [left, right] = [0, 1].map(|channel| {
            let samples = sound.channel(channel);
            samples.iter().fold(0.0f64, |top, one| top.max(one.abs()))
        });
        assert!(left > 0.05 && right == 0.0, "{name}: {left} и {right}");
    }
}

/// Скольжение слышно: к концу ноты её высота — уже высота следующей.
#[test]
fn a_sliding_bass_arrives_at_the_next_note() {
    let sliding = note(1, 0.0, 1.0, 38.0).with(id("slide"), 50.0);
    let score = Score::default().set(&[("sub", 0.0)]);
    let score = score.plus_notes(KEY, vec![sliding, note(2, 2.0, 2.5, 50.0)]);
    let sound = heard(&alone("bass"), &score, 2.0, RATE);
    let pitch = |from: f64, to: f64| {
        let (hertz, _) = sound.part(from, to).spectrum().loudest(50.0, 160.0);
        Pitch::from_hertz(hertz).unwrap().0
    };
    assert!((pitch(0.05, 0.45) - 38.0).abs() < 0.1);
    let middle = pitch(0.68, 0.82);
    assert!((42.0..48.0).contains(&middle), "{middle}");
    assert!(
        (pitch(0.98, 1.08) - 50.0).abs() < 0.7,
        "{}",
        pitch(0.98, 1.08)
    );
}

/// Барабан: высота падает, шум превращает его в тарелочку, а ноту он играет на её высоте.
#[test]
fn a_drum_falls_in_pitch_and_turns_into_a_hat() {
    let kick = Score::default().with_strikes(KEY, vec![strike(1, 0.0)]);
    let sound = heard(&alone("drum"), &kick, 0.6, RATE);
    let early = sound.part(0.0, 0.03).spectrum().loudest(30.0, 1000.0).0;
    let late = sound.part(0.2, 0.42).spectrum().loudest(30.0, 1000.0).0;
    assert!(early > 2.0 * late, "{early:.0} Гц и {late:.0} Гц");
    assert!((late - 52.0).abs() < 4.0, "{late:.1}");
    let hat = kick.set(&[("hiss", 100.0), ("brightness", 100.0), ("decay", 0.08)]);
    let hat = heard(&alone("drum"), &hat, 0.3, RATE).spectrum();
    let share = decibels(hat.band(4000.0, 24_000.0) / hat.band(20.0, 2000.0));
    assert!(share > 25.0, "{share:.1} дБ");
}

/// Большой удар: внизу долгий гул, сверху осыпь, и после них — тишина точно в объявленный срок.
#[test]
fn an_impact_has_a_low_end_and_a_shower_of_splinters() {
    let score = Score::default().set(&[("decay", 3.0)]);
    let score = score.with_strikes(KEY, vec![strike(1, 0.1)]);
    let sound = heard(&alone("impact"), &score, 3.5, RATE);
    let body = sound.part(0.5, 1.5).spectrum();
    let low = decibels(body.band(25.0, 90.0));
    let splinters = decibels(body.band(1500.0, 12_000.0));
    assert!(
        low > -20.0 && splinters > -50.0,
        "{low:.1} и {splinters:.1} дБ"
    );
    let bare = score.set(&[("debris", 0.0), ("rumble", 0.0)]);
    let bare = heard(&alone("impact"), &bare, 3.5, RATE)
        .part(0.5, 1.5)
        .spectrum();
    let without = decibels(bare.band(1500.0, 12_000.0));
    assert!(without < splinters - 20.0, "{without:.1} дБ без осыпи");
    assert_eq!(sound.part(3.11, 3.5).peak(), 0.0);
}

/// Порыв ветра слышен: ручка ведёт и громкость, и высоту.
#[test]
fn a_gust_makes_the_wind_louder_and_higher() {
    let still = [("wander", 0.0), ("howl", 60.0)];
    let wind = |gust: f32| {
        let score = Score::default().set(&still).set(&[("gust", gust)]);
        heard(&alone("wind"), &score, 3.0, RATE).part(0.5, 3.0)
    };
    let (weak, strong) = (wind(20.0), wind(100.0));
    assert!(strong.loudness_db() - weak.loudness_db() > 12.0);
    let center = |sound: &Sound| {
        let spectrum = sound.spectrum();
        let steps = spectrum.loudness.iter().enumerate().skip(50);
        let (sum, weight) = steps.fold((0.0, 0.0), |(sum, weight), (step, loudness)| {
            let power = loudness * loudness;
            (
                sum + power * step as f64 * spectrum.hertz_a_step,
                weight + power,
            )
        });
        sum / weight
    };
    assert!(
        center(&strong) > 1.8 * center(&weak),
        "{} и {}",
        center(&strong),
        center(&weak)
    );
    assert_eq!(
        heard(
            &alone("wind"),
            &Score::default().set(&[("gust", 0.0)]),
            0.5,
            RATE
        )
        .peak(),
        0.0
    );
}
