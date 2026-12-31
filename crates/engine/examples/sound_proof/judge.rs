//! Из увиденного — строки отчёта: что вышло, откуда это известно и не вышло ли за предел.
//!
//! Пределы §10 требований: запоздавший блок и лишняя копия между узлами обязаны быть видны, то есть их не бывает вовсе. Остальных чисел там
//! нет: каждое предложенное здесь объяснено рядом.
use crate::{
    drift::{Beat, Drift, drift_of},
    listener::{Answer, Piece},
    play::Observed,
    rows::{Row, number},
    scenes::Pressure,
    spread::{Spread, milliseconds, share},
};
use gpu::{Purpose, TransferDirection, TransferReason};
use media_engine::{
    audio::GraphReport,
    playback::{SOUND_PIECE, SOUND_STOCK},
};

const BY_REQUIREMENT: &str = "§10: запоздавший блок и пропуск обязаны быть видны";
const NO_EXTRA_COPY: &str = "§10: лишней копии между узлами быть не должно";
const TWO_HAULS: &str = "в запас и из запаса: третья была бы лишней";

impl Observed {
    /// Куски обычного хода: пуск в счёт не идёт.
    fn pieces(&self) -> impl Iterator<Item = &Piece> {
        let settled = self.settled;
        self.heard
            .pieces
            .iter()
            .filter(move |piece| piece.began >= settled)
    }

    fn answers(&self) -> impl Iterator<Item = &Answer> {
        let settled = self.settled;
        self.heard
            .answers
            .iter()
            .filter(move |answer| answer.at >= settled)
    }

    fn sum(&self, count: impl Fn(&GraphReport) -> u64) -> f64 {
        self.graphs.iter().map(count).sum::<u64>() as f64
    }

    /// Столько звучит один кусок.
    fn piece_lasts(&self) -> f64 {
        SOUND_PIECE as f64 / f64::from(self.sample_rate) * 1e3
    }

    pub fn rows(&self, pressure: Pressure) -> Vec<Row> {
        let mut rows = Vec::new();
        rows.extend(self.times());
        rows.extend(self.stock(pressure));
        rows.extend(self.troubles(pressure));
        rows.extend(self.clocks(pressure));
        rows.extend(self.copies());
        rows.extend(self.around());
        rows
    }

    fn times(&self) -> Vec<Row> {
        let lasts = self.piece_lasts();
        let mut rows = vec![
            Row::measured("played", "сыграно звука", self.seconds, "с"),
            Row::measured(
                "opening",
                "от «играть» до первого отсчёта",
                milliseconds(self.opening),
                "мс",
            )
            .noted("человек ждёт звука столько; прогрев и чтение файлов входят"),
        ];
        rows.push(match Spread::of(self.pieces().map(|piece| piece.took)) {
            Some(spread) => Row::measured(
                "piece",
                format!("расчёт куска, {} мс звука", number(lasts)),
                spread.ninety_nine(),
                "мс",
            )
            .spread(&spread)
            .at_most(
                lasts,
                "предложен: дольше, чем кусок звучит, — запас убывает; судят по p99",
            ),
            None => Row::unknown("piece", "расчёт куска", "кусков обычного хода не было"),
        });
        if self.graphs.is_empty() {
            return rows;
        }
        rows.push(
            match Spread::of(self.answers().map(|answer| answer.waited)) {
                Some(spread) => Row::measured(
                    "card_wait",
                    "из него поток звука стоял и ждал видеокарту, на блок графа",
                    spread.ninety_nine(),
                    "мс",
                )
                .spread(&spread)
                .at_most(lasts, "предложен: ожидание длиннее куска съедает запас"),
                None => Row::unknown(
                    "card_wait",
                    "ожидание видеокарты",
                    "после пуска видеокарта не отдала ни одного блока",
                ),
            },
        );
        let queued = Spread::of(self.errands.iter().map(|errand| errand.queued));
        let busy = Spread::of(self.errands.iter().map(|errand| errand.busy));
        rows.push(match queued {
            Some(spread) => Row::measured("queue", "отправка стояла в очереди видеокарты", spread.ninety_nine(), "мс")
                .spread(&spread)
                .noted("отдельный прогон с отметками времени: их чтение у некоторых драйверов ждёт очередь"),
            None => Row::unknown("queue", "очередь видеокарты", "драйвер не связывает свои часы с процессорными"),
        });
        if let Some(spread) = busy {
            rows.push(
                Row::measured(
                    "shaders",
                    "сами шейдеры, на отправку",
                    spread.ninety_nine(),
                    "мс",
                )
                .spread(&spread),
            );
        }
        rows
    }

    fn stock(&self, pressure: Pressure) -> Vec<Row> {
        let full = SOUND_STOCK.as_secs_f64() * f64::from(self.sample_rate);
        let mut stock: Vec<f64> = self.pieces().map(|piece| piece.stock as f64).collect();
        stock.sort_unstable_by(f64::total_cmp);
        let Some(least) = stock.first() else {
            return vec![Row::unknown(
                "stock",
                "запас готового звука",
                "кусков обычного хода не было",
            )];
        };
        let to_time = 1e3 / f64::from(self.sample_rate);
        let below = stock.iter().filter(|frames| **frames < full / 2.0).count();
        let below = below as f64 / stock.len() as f64 * 100.0;
        let half = Row::measured("stock_half", "запас был ниже половины", below, "% кусков");
        let mut rows = vec![
            Row::measured(
                "stock",
                format!(
                    "наименьший запас из {} мс",
                    number(milliseconds(SOUND_STOCK))
                ),
                least * to_time,
                "мс",
            )
            .at_least(
                self.piece_lasts(),
                "предложен: меньше куска — следующая заминка уже слышна",
            ),
            match pressure {
                Pressure::Usual => half.at_most(
                    1.0,
                    "предложен: досыпают каждые 10 мс, половина запаса — уже происшествие",
                ),
                Pressure::Deliberate => half.noted("звуку мешают нарочно: предела нет"),
            },
        ];
        let ready: Option<Vec<u64>> = self.answers().map(|answer| answer.ready).collect();
        if self.graphs.is_empty() {
            return rows;
        }
        rows.push(match ready.filter(|ready| !ready.is_empty()) {
            Some(ready) => {
                let least = ready.iter().min().copied().unwrap_or(0);
                let empty = ready.iter().filter(|blocks| **blocks == 0).count();
                let empty = empty as f64 / ready.len() as f64 * 100.0;
                Row::measured(
                    "graph_ready",
                    "готовых блоков графа впереди, наименьшее",
                    least as f64,
                    "",
                )
                .told(format!(
                    "{least}; ни одного — в {} % случаев",
                    number(empty)
                ))
                .noted("само по себе не беда: опоздание считают отдельно")
            }
            None => Row::unknown(
                "graph_ready",
                "готовых блоков графа впереди",
                "видеокарта на вопрос не ответила",
            ),
        });
        rows
    }

    fn troubles(&self, pressure: Pressure) -> Vec<Row> {
        let report = &self.report;
        let mut rows = vec![
            Row::measured(
                "starved",
                "карта просила звук, а его не было",
                report.missing_frames as f64,
                "отсчётов",
            )
            .told(format!(
                "{} отсчётов за {} раз",
                report.missing_frames, report.shortages
            ))
            .at_most(0.0, BY_REQUIREMENT),
            Row::measured(
                "xrun",
                "пропуски, о которых сказала сама карта",
                report.xruns as f64,
                "",
            )
            .at_most(0.0, BY_REQUIREMENT),
        ];
        let slow = self.heard.count("sound.late");
        let slow = Row::measured(
            "slow_pieces",
            "кусков готовили дольше, чем они звучат",
            slow as f64,
            "",
        )
        .told(format!("{slow} из {}", self.heard.pieces.len()));
        rows.push(match pressure {
            Pressure::Usual => slow.noted("запас их прячет, пока он есть"),
            Pressure::Deliberate => slow.noted("звуку мешают нарочно"),
        });
        if self.graphs.is_empty() {
            return rows;
        }
        let late = Row::measured(
            "late_blocks",
            "блоков графа опоздало",
            self.sum(|own| own.late_blocks),
            "",
        )
        .told(format!(
            "{} из {}",
            self.sum(|own| own.late_blocks),
            self.sum(|own| own.card_blocks + own.late_blocks)
        ));
        let covered = Row::measured(
            "covered",
            "переходов на запасной путь: блок посчитал процессор",
            self.sum(|own| own.reference_blocks),
            "",
        );
        rows.extend(match pressure {
            Pressure::Usual => [
                late.at_most(0.0, BY_REQUIREMENT),
                covered.at_most(0.0, BY_REQUIREMENT),
            ],
            Pressure::Deliberate => [late, covered]
                .map(|row| row.noted("звуку мешают нарочно: блоки обязаны опаздывать")),
        });
        rows.push(
            Row::measured(
                "missed",
                "блоков не посчитал никто: тишина или звук без обработки",
                self.sum(|own| own.missed_blocks),
                "",
            )
            .at_most(0.0, BY_REQUIREMENT),
        );
        rows.push(
            Row::measured(
                "rough",
                "блоков прозвучало без старых хвостов",
                self.sum(|own| own.rough_blocks),
                "",
            )
            .noted("после пуска посреди долгого эха это обычное дело, см. «Долгий хвост вживую»"),
        );
        rows
    }

    fn clocks(&self, pressure: Pressure) -> Vec<Row> {
        vec![
            card_against_system(&self.card),
            offset(&self.picture),
            farthest_offset(&self.picture, pressure),
            sound_against_picture(&self.picture),
        ]
    }

    /// Перекладки по участкам. Каждая посчитана там, где она происходит.
    fn copies(&self) -> Vec<Row> {
        let moved = |direction| {
            self.transfers
                .of(direction, TransferReason::Resource(Purpose::Sound))
        };
        let mut rows = Vec::new();
        if !self.graphs.is_empty() {
            let told = moved(TransferDirection::ToCard);
            rows.push(
                Row::measured(
                    "copies_to_card",
                    "процессор → видеокарта: вход и таблицы чисел",
                    told.count as f64,
                    "копий",
                )
                .told(format!("{} копий, {} КиБ", told.count, told.bytes >> 10)),
            );
            let snapshots = self.sum(|own| own.snapshots_taken + own.snapshots_recalled);
            let within = moved(TransferDirection::WithinCard);
            rows.push(
                Row::measured(
                    "copies_within_card",
                    "между проходами графа внутри видеокарты",
                    (within.count as f64 - snapshots).max(0.0),
                    "копий",
                )
                .exactly(0.0, NO_EXTRA_COPY)
                .noted(format!(
                    "заказанные снимки состояния вычтены: их {snapshots}"
                )),
            );
            let taken = moved(TransferDirection::FromCard);
            // Опоздавший блок дочитывают ради одного отсчёта: по нему сшивают стык.
            let expected = self.sum(|own| own.card_blocks + own.late_blocks);
            let from_card = Row::measured(
                "copies_from_card",
                "видеокарта → микшер: лишних чтений ответа",
                (taken.count as f64 - expected).max(0.0),
                "копий",
            )
            .told(format!(
                "{} копий на {expected} блоков, {} КиБ",
                taken.count,
                taken.bytes >> 10
            ));
            rows.push(if self.sum(|own| own.handovers) > 0.0 {
                from_card.noted(
                    "один ход сменял другой, и часть блоков читали дважды: предела здесь нет",
                )
            } else {
                from_card.at_most(0.0, "предложен: ответ блока забирают один раз")
            });
        }
        rows.extend(self.hauls());
        rows.push(Row::unknown(
            "copies_system",
            "карта → система → динамик",
            "что делают сервер звука и устройство, отсюда не видно",
        ));
        rows.push(Row::unknown(
            "copies_driver",
            "внутри драйвера видеокарты",
            "где на самом деле лежит общая память, драйвер не говорит",
        ));
        rows
    }

    fn hauls(&self) -> Vec<Row> {
        let mixed = (self.heard.pieces.len() * SOUND_PIECE) as f64;
        let taken = self.report.run.map_or(0.0, |run| run.frames as f64);
        let hauled = self.report.hauled;
        if self.heard.lost > 0 || mixed == 0.0 || taken == 0.0 {
            return vec![Row::unknown(
                "hauls",
                "микшер → запас → карта",
                "журнал неполон, и сведённое сравнить не с чем",
            )];
        }
        let into_stock = hauled.into_stock as f64 / mixed;
        let into_card = hauled.into_card as f64 / taken;
        vec![
            Row::measured(
                "haul_stock",
                "микшер → запас, перекладок на отсчёт",
                into_stock,
                "",
            )
            .exactly(1.0, TWO_HAULS),
            Row::measured(
                "haul_card",
                "запас → буфер карты, перекладок на отсчёт",
                into_card,
                "",
            )
            .exactly(1.0, TWO_HAULS),
            Row::derived(
                "hauls",
                "всего после микшера, перекладок на отсчёт",
                into_stock + into_card,
                "",
            )
            .exactly(2.0, TWO_HAULS),
        ]
    }

    fn around(&self) -> Vec<Row> {
        let lost = Row::measured(
            "journal_lost",
            "записей журнала потеряно",
            self.heard.lost as f64,
            "",
        )
        .at_most(0.0, "предложен: по журналу считают строки выше");
        let around = self.neighbours.iter().map(|neighbour| match neighbour {
            Ok(done) => Row::measured("beside", format!("рядом: {}", done.who), done.amount, "")
                .above_zero("предложен: сосед, который ничего не сделал, не мешал"),
            Err(why) => Row::unknown("beside", "рядом", why.clone()),
        });
        let losses = self.losses().into_iter();
        std::iter::once(lost).chain(losses).chain(around).collect()
    }

    /// Та ли это сцена, что названа: всё ли в ней прочиталось.
    fn losses(&self) -> [Row; 2] {
        const WHY: &str = "предложен: без своего видео и звука сцена легче, чем названа";
        let losses = &self.losses;
        let broken = losses.broken_frames as f64;
        let picture = Row::measured(
            "picture_losses",
            "кадров, где слой не прочитался",
            broken,
            "",
        )
        .told(format!("{broken} из {}", losses.frames))
        .at_most(0.0, WHY)
        .noted(losses.picture.clone().unwrap_or_default());
        let sound = losses.sound.len() as f64;
        let sound = Row::measured("sound_losses", "бед со звуком файлов", sound, "")
            .at_most(0.0, WHY)
            .noted(losses.sound.join("; "));
        [picture, sound]
    }
}

/// Кварц обычной карты врёт на сотню миллионных долей. Больше — счёт отсчётов не верен или карта не держит свою частоту.
const MOST_HASTE: f64 = 500.0;
/// Звук раньше картинки замечают с сорока пяти миллисекунд, позже — со ста двадцати пяти (МСЭ-R BT.1359-1). Берём строгую сторону.
const NOTICED: f64 = 45.0;
const WHY_NOTICED: &str = "предложен: с 45 мс рассогласование замечают (МСЭ-R BT.1359-1)";
const HOUR: f64 = 3_600.0;

/// Знают ли наклон достаточно хорошо, чтобы судить о таком пределе, и сколько играть, если нет.
fn is_proven(drift: &Drift, beats: &[Beat], most: f64) -> Result<(), String> {
    let doubt = drift.uncertainty * 2.0;
    if doubt <= most {
        return Ok(());
    }
    let length = beats
        .last()
        .zip(beats.first())
        .map_or(0.0, |(last, first)| last.at - first.at);
    // Ошибка наклона убывает как длина прогона в степени полтора.
    let enough = length * (doubt / most).powf(2.0 / 3.0);
    Err(format!(
        "прогон короток: наклон известен хуже предела; нужно не меньше {} с",
        number(enough.ceil())
    ))
}

fn card_against_system(beats: &[Beat]) -> Row {
    const WHAT: &str = "часы карты против системных";
    let Some(drift) = drift_of(beats) else {
        return Row::unknown("card_drift", WHAT, "карта почти не играла");
    };
    let millionths = (drift.slope - 1.0) * 1e6;
    if let Err(why) = is_proven(&drift, beats, MOST_HASTE / 1e6) {
        // Уход, который больше собственной ошибки, виден и на коротком прогоне.
        let is_seen = (drift.slope - 1.0).abs() > drift.uncertainty * 5.0;
        if !is_seen {
            return Row::unknown("card_drift", WHAT, why);
        }
    }
    Row::measured("card_drift", WHAT, millionths.abs(), "млн⁻¹")
        .told(format!(
            "{} ± {} млн⁻¹",
            number(millionths.round()),
            number((drift.uncertainty * 1e6).ceil())
        ))
        .at_most(
            MOST_HASTE,
            "предложен: кварц карты врёт на сотню миллионных, больше — счёт отсчётов неверен",
        )
        .noted("проигрыватель идёт по часам карты, поэтому сам по себе уход не беда")
}

/// На сколько звук впереди показанных кадров, от меньшего к большему, в миллисекундах.
fn offsets(beats: &[Beat]) -> Vec<f64> {
    let mut offsets: Vec<f64> = beats.iter().map(|beat| beat.shows * 1e3).collect();
    offsets.sort_unstable_by(f64::total_cmp);
    offsets
}

fn offset(beats: &[Beat]) -> Row {
    const WHAT: &str = "звук впереди картинки, обычно";
    let Some(half) = share(&offsets(beats), 50) else {
        return Row::unknown("picture_offset", WHAT, "кадров не показали");
    };
    Row::derived("picture_offset", WHAT, half.abs(), "мс")
        .told(format!("{} мс", number(half)))
        .at_most(NOTICED, WHY_NOTICED)
        .noted(
            "место звука — отсчёты, которые взяла карта, без задержки, которую она назвала; пока держится кадр, звук уходит вперёд на его длину",
        )
}

/// Самое большое расхождение. Обычная середина его прячет, а человек видит: кадр застрял, а звук ушёл.
fn farthest_offset(beats: &[Beat], pressure: Pressure) -> Row {
    const WHAT: &str = "звук разошёлся с картинкой, в худшем случае";
    let offsets = offsets(beats);
    let (Some(least), Some(most)) = (offsets.first(), offsets.last()) else {
        return Row::unknown("picture_worst", WHAT, "кадров не показали");
    };
    let row = Row::derived("picture_worst", WHAT, least.abs().max(most.abs()), "мс").told(format!(
        "от {} до {} мс",
        number(*least),
        number(*most)
    ));
    match pressure {
        Pressure::Usual => row
            .at_most(NOTICED, WHY_NOTICED)
            .noted("звук от этого не страдает: опоздал кадр"),
        Pressure::Deliberate => row.noted("потоки проигрывателя держат нарочно: предела нет"),
    }
}

fn sound_against_picture(beats: &[Beat]) -> Row {
    const WHAT: &str = "расхождение звука и картинки за час";
    let Some(drift) = drift_of(beats) else {
        return Row::unknown("picture_drift", WHAT, "кадров не показали");
    };
    let hourly = drift.slope * HOUR * 1e3;
    if let Err(why) = is_proven(&drift, beats, NOTICED / 1e3 / HOUR) {
        return Row::unknown("picture_drift", WHAT, why);
    }
    Row::derived("picture_drift", WHAT, hourly.abs(), "мс")
        .told(format!(
            "{} ± {} мс",
            number(hourly),
            number(drift.uncertainty * HOUR * 1e3)
        ))
        .at_most(NOTICED, WHY_NOTICED)
}
