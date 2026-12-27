//! Ноты, удары и движение ручек. Места — в шестнадцатых от начала наброска.
use super::{BUILD, CUT, HIT, Part, sixteenth, tempo};
use sound::*;

/// Шестнадцатых в четверти и в такте.
const QUARTER: i64 = 4;
const BAR: i64 = 16;
/// Самых мелких мест в четверти: меньше миллисекунды каждое.
const MOMENTS: i64 = 1024;

/// Созвучия нарастания: место, длина, голоса аккорда снизу вверх и нота баса.
const CHORDS: [(i64, i64, [f32; 4], f32); 7] = [
    (0, 16, [50.0, 57.0, 64.0, 65.0], 38.0),
    (16, 16, [46.0, 53.0, 57.0, 62.0], 34.0),
    (32, 16, [53.0, 60.0, 67.0, 69.0], 41.0),
    (48, 16, [52.0, 60.0, 62.0, 67.0], 40.0),
    (64, 8, [55.0, 58.0, 62.0, 69.0], 43.0),
    (72, 8, [57.0, 62.0, 64.0, 69.0], 45.0),
    (80, 8, [57.0, 64.0, 67.0, 73.0], 33.0),
];
/// Ре мажор с ноной: последний аккорд.
const LIGHT: [f32; 7] = [38.0, 45.0, 50.0, 57.0, 64.0, 66.0, 74.0];

pub(super) fn written() -> Score {
    let score = Writer::default()
        .settings()
        .intro()
        .chords()
        .bass()
        .bells()
        .drums()
        .finale()
        .movement();
    score.score
}

#[derive(Default)]
struct Writer {
    score: Score,
    /// Номер следующей ноты или удара: у каждого свой.
    next: u64,
}

fn id(name: &str) -> Id {
    Id::new(name).expect("имя ручки написано по правилам")
}

/// Начало наброска, от которого считается нарастание, и обрыв, в шестнадцатых.
const START: i64 = BUILD * QUARTER;
const END: i64 = CUT * QUARTER;
const BLOW: i64 = HIT * QUARTER;

impl Writer {
    fn knobs(mut self, part: Part, knobs: &[(&str, f32)]) -> Self {
        for (knob, value) in knobs {
            self.score = self.score.with_knob(part.key(), id(knob), *value);
        }
        self
    }

    /// Ручка идёт по прямым между точками: место в шестнадцатых и значение.
    fn curve(mut self, part: Part, knob: &str, points: &[(i64, f32)]) -> Self {
        let map = tempo();
        let points = points.iter().map(|(at, value)| Point {
            at: map.time_of(sixteenth(*at)),
            value: *value,
            course: Course::Line,
        });
        let points = points.collect();
        self.score = self.score.with_curve(part.key(), id(knob), points);
        self
    }

    fn numbered(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Общая громкость: начало вполголоса, нарастание — до полного звука, а перед ударом почти ничего. Мест здесь надо
    /// мельче шестнадцатых: удар приходит из тишины сразу, без разбега.
    fn crescendo(mut self) -> Self {
        let map = tempo();
        let points = [
            (0, 0, 62.0),
            (START, 0, 46.0),
            (START + 48, 0, 60.0),
            (END, 0, 74.0),
            (END, 192, 9.0),
            (BLOW - 2, 0, 1.0),
            (BLOW - 1, 252, 1.0),
            (BLOW, 0, 80.0),
        ];
        let points = points.map(|(at, moments, value)| Point {
            at: map.time_of(sixteenth(at).plus(Beat::new(0, moments, MOMENTS))),
            value,
            course: Course::Line,
        });
        let master = Part::Master.key();
        self.score = self.score.with_curve(master, id("level"), points.to_vec());
        self
    }

    /// Ноты: место, длина, высота, сила и место между колонками.
    fn play(mut self, part: Part, notes: &[(i64, i64, f32, f32, f32)]) -> Self {
        let map = tempo();
        let mut list = Vec::with_capacity(notes.len());
        for (at, length, pitch, strength, pan) in notes {
            let from = sixteenth(*at);
            let [from, to] = [from, from.plus(sixteenth(*length))].map(Anchor::Beat);
            let number = NoteId::once(self.numbered());
            let note = Note::between(number, from, to, &map, Pitch(*pitch));
            list.push(note.with_strength(*strength).with(id("pan"), *pan));
        }
        self.score = self.score.plus_notes(part.key(), list);
        self
    }

    fn strike(mut self, part: Part, strikes: &[(i64, f32)]) -> Self {
        let map = tempo();
        let list = strikes.iter().map(|(at, strength)| Strike {
            id: self.numbered(),
            at: map.time_of(sixteenth(*at)),
            strength: *strength,
        });
        let list = list.collect();
        self.score = self.score.with_strikes(part.key(), list);
        self
    }

    /// Характер каждого голоса и громкости сведения.
    fn settings(self) -> Self {
        self.knobs(
            Part::Chords,
            &[
                ("level", 34.0),
                ("attack", 0.35),
                ("release", 1.1),
                ("detune", 45.0),
                ("width", 90.0),
            ],
        )
        .knobs(
            Part::Drone,
            &[
                ("level", 24.0),
                ("brightness", 16.0),
                ("attack", 1.6),
                ("release", 2.2),
                ("voices", 3.0),
                ("detune", 18.0),
                ("width", 40.0),
            ],
        )
        .knobs(
            Part::Bass,
            &[
                ("level", 34.0),
                ("brightness", 40.0),
                ("punch", 55.0),
                ("sub", 14.0),
            ],
        )
        .knobs(
            Part::Drops,
            &[
                ("level", 42.0),
                ("decay", 0.55),
                ("metal", 0.0),
                ("drop", 75.0),
                ("brightness", 12.0),
                ("width", 30.0),
            ],
        )
        .knobs(
            Part::Bells,
            &[
                ("level", 24.0),
                ("decay", 2.6),
                ("metal", 30.0),
                ("brightness", 42.0),
            ],
        )
        .knobs(
            Part::Kick,
            &[("level", 74.0), ("pitch", 49.0), ("decay", 0.42)],
        )
        .knobs(
            Part::Knocks,
            &[
                ("level", 30.0),
                ("drop", 22.0),
                ("decay", 0.22),
                ("hiss", 12.0),
                ("brightness", 30.0),
            ],
        )
        .knobs(
            Part::Hats,
            &[
                ("level", 13.0),
                ("decay", 0.07),
                ("hiss", 100.0),
                ("brightness", 100.0),
                ("width", 90.0),
            ],
        )
        .knobs(
            Part::Blow,
            &[
                ("level", 78.0),
                ("pitch", 36.7),
                ("decay", 6.5),
                ("rumble", 95.0),
                ("debris", 75.0),
                ("brightness", 85.0),
                ("width", 100.0),
            ],
        )
        .knobs(
            Part::Wind,
            &[
                ("level", 48.0),
                ("howl", 50.0),
                ("wander", 45.0),
                ("brightness", 35.0),
            ],
        )
        .knobs(Part::Opening, &[("resonance", 22.0)])
        .knobs(
            Part::Breath,
            &[
                ("amount", 55.0),
                ("sensitivity", 20.0),
                ("attack", 0.015),
                ("release", 0.38),
            ],
        )
        .knobs(
            Part::Echo,
            &[("damping", 40.0), ("width", 85.0), ("mix", 36.0)],
        )
        .knobs(Part::Warmth, &[("amount", 28.0), ("level", 84.0)])
        .knobs(
            Part::Sends,
            &[
                ("first_level", 26.0),
                ("second_level", 62.0),
                ("third_level", 45.0),
                ("fourth_level", 30.0),
            ],
        )
        .knobs(
            Part::Hall,
            &[
                ("size", 88.0),
                ("delay", 0.03),
                ("damping", 38.0),
                ("mix", 100.0),
                ("low_cut", 160.0),
            ],
        )
        .knobs(Part::Whole, &[("third_level", 75.0)])
        .knobs(Part::Glue, &[("amount", 9.0)])
        .echo_in_time()
    }

    /// Эхо отстаёт на восьмую с точкой: повторы ложатся между долями.
    fn echo_in_time(mut self) -> Self {
        let echo = Part::Echo.key();
        self.score = self
            .score
            .with_beats(echo, id("time"), sixteenth(3), &tempo());
        self
    }

    /// Три капли, два вздоха низкого тона. Между ними тихо.
    fn intro(self) -> Self {
        self.play(
            Part::Drops,
            &[
                (2, 1, 81.0, 0.9, -25.0),
                (26, 1, 76.0, 0.7, 30.0),
                (40, 1, 86.0, 0.8, -10.0),
                (43, 1, 81.0, 0.45, 20.0),
            ],
        )
        .play(
            Part::Drone,
            &[
                (8, 12, 38.0, 0.8, 0.0),
                (12, 8, 45.0, 0.45, 0.0),
                (38, 34, 38.0, 0.9, 0.0),
                (42, 30, 45.0, 0.5, 0.0),
            ],
        )
    }

    /// Аккорды: в первом такте два голоса, дальше все четыре, а под конец — ещё и верхняя октава.
    fn chords(self) -> Self {
        let mut notes = Vec::new();
        for (at, length, voices, _) in CHORDS {
            let heard = if at == 0 { 1..3 } else { 0..4 };
            for pitch in &voices[heard] {
                notes.push((START + at, length, *pitch, 0.62 + at as f32 / 260.0, 0.0));
            }
            if at >= 48 {
                notes.push((START + at, length, voices[3] + 12.0, 0.42, 0.0));
                notes.push((START + at, length, voices[2] + 12.0, 0.36, 0.0));
            }
        }
        self.play(Part::Chords, &notes)
    }

    /// Бас вступает со второго аккорда. Последняя нота такта съезжает к следующему.
    fn bass(mut self) -> Self {
        let map = tempo();
        let mut list = Vec::new();
        for (at, length, _, root) in CHORDS.into_iter().skip(1) {
            for (step, held, strength) in [
                (0, 5, 1.0),
                (6, 2, 0.75),
                (8, 3, 0.9),
                (11, 2, 0.6),
                (14, 2, 0.8),
            ] {
                if step >= length {
                    continue;
                }
                let from = sixteenth(START + at + step);
                let to = from.plus(sixteenth(held));
                let number = NoteId::once(self.numbered());
                let [from, to] = [from, to].map(Anchor::Beat);
                let note = Note::between(number, from, to, &map, Pitch(root));
                let slides = if step == 14 { 70.0 } else { 0.0 };
                list.push(note.with_strength(strength).with(id("slide"), slides));
            }
        }
        self.score = self.score.plus_notes(Part::Bass.key(), list);
        self
    }

    /// Колокольчики бегут восьмыми по голосам аккорда, с третьего такта нарастания, и расходятся по сторонам.
    fn bells(self) -> Self {
        let mut notes = Vec::new();
        for (at, length, voices, _) in CHORDS.into_iter().filter(|chord| chord.0 >= 32) {
            let climb = [voices[1], voices[3], voices[2], voices[3] + 12.0];
            for step in (0..length).step_by(2) {
                let turn = (step / 2) as usize;
                let pitch = climb[turn % 4] + 12.0;
                let strength = if turn.is_multiple_of(4) { 0.85 } else { 0.55 } + at as f32 / 300.0;
                let pan = if turn.is_multiple_of(2) { -55.0 } else { 55.0 };
                notes.push((START + at + step, 1, pitch, strength, pan));
            }
        }
        self.play(Part::Bells, &notes)
    }

    /// Ритм прибывает такт за тактом: сначала пульс, под конец — дробь.
    fn drums(self) -> Self {
        let bars: [&[(i64, f32)]; 5] = [
            &[(0, 0.55), (8, 0.45)],
            &[(0, 0.7), (8, 0.6), (14, 0.35)],
            &[(0, 0.8), (6, 0.5), (8, 0.7)],
            &[(0, 0.95), (6, 0.6), (8, 0.85), (14, 0.5)],
            &[(0, 1.0), (4, 0.7), (8, 1.0), (12, 0.8), (14, 0.6)],
        ];
        let mut kicks = Vec::new();
        for (bar, beats) in (0..).zip(bars) {
            kicks.extend(
                beats
                    .iter()
                    .map(|(at, force)| (START + bar * BAR + at, *force)),
            );
        }
        kicks.extend((0..4).map(|beat| (START + 80 + beat * 2, 0.8 + beat as f32 * 0.08)));
        // Главный удар и бочка под ним.
        kicks.push((BLOW, 1.1));
        let mut hats = Vec::new();
        for step in (32..88).filter(|step| *step >= 64 || step % 2 == 0) {
            let accent = if step % 4 == 2 { 1.0 } else { 0.5 };
            hats.push((START + step, accent * (0.55 + (step - 32) as f32 / 110.0)));
        }
        // Удары букв: каждый на своей высоте из лада и не совсем по сетке бочки.
        let knocks = [
            (19, 62.0, 0.5, -40.0),
            (27, 57.0, 0.55, 35.0),
            (35, 65.0, 0.6, -20.0),
            (39, 60.0, 0.55, 50.0),
            (45, 69.0, 0.65, -55.0),
            (51, 64.0, 0.7, 25.0),
            (55, 60.0, 0.6, -35.0),
            (59, 67.0, 0.7, 45.0),
            (62, 62.0, 0.65, -15.0),
        ];
        let mut knocks: Vec<_> = knocks
            .map(|(at, pitch, force, pan)| (START + at, 1, pitch, force, pan))
            .to_vec();
        // Дробь перед обрывом: том поднимается и крепнет.
        knocks.extend((66..88).map(|step| {
            let grown = (step - 66) as f32 / 22.0;
            let pitch = 45.0 + (grown * 5.0).floor() * 3.0;
            let side = if step % 2 == 0 { -45.0 } else { 45.0 };
            (START + step, 1, pitch, 0.35 + grown * 0.85, side)
        }));
        self.strike(Part::Kick, &kicks)
            .strike(Part::Hats, &hats)
            .play(Part::Knocks, &knocks)
    }

    /// Удар, свет ре мажора, три редких колокольчика и последняя нота.
    fn finale(self) -> Self {
        let light: Vec<_> = LIGHT
            .into_iter()
            .map(|pitch| (BLOW, 14, pitch, 1.3, 0.0))
            .collect();
        self.strike(Part::Blow, &[(BLOW, 1.15)])
            .play(Part::Chords, &light)
            .play(
                Part::Drone,
                &[(BLOW, 14, 38.0, 1.0, 0.0), (BLOW, 10, 45.0, 0.6, 0.0)],
            )
            .play(
                Part::Bells,
                &[
                    (BLOW + 8, 1, 81.0, 0.8, -40.0),
                    (BLOW + 13, 1, 78.0, 0.65, 40.0),
                    (BLOW + 17, 1, 76.0, 0.55, -20.0),
                    // Последняя нота — ровно посередине.
                    (BLOW + 24, 1, 74.0, 1.0, 0.0),
                ],
            )
    }

    /// Что движется само: ветер, фильтр, яркость и тишина перед ударом.
    fn movement(self) -> Self {
        self.curve(
            Part::Wind,
            "gust",
            &[
                (0, 0.0),
                (12, 0.0),
                (24, 52.0),
                (34, 0.0),
                (START, 0.0),
                (START + 48, 34.0),
                (END - 2, 96.0),
                (END, 0.0),
                (BLOW, 0.0),
                (BLOW + 1, 95.0),
                (BLOW + 12, 24.0),
                (BLOW + 26, 0.0),
            ],
        )
        .curve(
            Part::Opening,
            "cutoff",
            &[
                (START, 320.0),
                (START + 32, 900.0),
                (START + 64, 3200.0),
                (END, 13_000.0),
                (BLOW, 16_000.0),
                (BLOW + 20, 1400.0),
            ],
        )
        .curve(
            Part::Chords,
            "brightness",
            &[(START, 34.0), (END, 78.0), (BLOW, 88.0), (BLOW + 20, 38.0)],
        )
        // Перед ударом стихают и зал, и эхо: доминанта не должна гудеть под ре мажором.
        .curve(
            Part::Hall,
            "decay",
            &[(END - 1, 4.2), (END + 1, 0.4), (BLOW - 1, 0.4), (BLOW, 4.6)],
        )
        .curve(
            Part::Echo,
            "feedback",
            &[
                (END - 1, 52.0),
                (END + 1, 0.0),
                (BLOW - 1, 0.0),
                (BLOW, 52.0),
            ],
        )
        .crescendo()
    }
}
