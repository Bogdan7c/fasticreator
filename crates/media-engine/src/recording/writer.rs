//! Поток записи: берёт сказанное из запаса и кладёт на диск.
//!
//! Всё, что диск ещё не подтвердил, остаётся в памяти. Поэтому отказ диска сказанного не уносит: файл закрывают на том, что в нём точно есть, а продолжение начинают в новом файле
//! с того же места, с небольшим нахлёстом. Отказали и все остальные места — запись кончается сразу, и человек узнаёт об этом тогда же. Узнать уже не успеет — места перебирают до конца
//! отпущенного программе времени. А если хоть одно из них не отказало, а молчит,
//! сказанное ждёт его в памяти, сколько бы ни пришлось: выбросить его вправе только человек.
use super::{
    RecordingRules, Shared, TakePart,
    draft::{Broken, Draft},
    shelf::{SILENT, Shelf},
    stock::{Block, Next, Stock},
};
use crate::{error::EngineError, time::MediaTime};
use std::{
    collections::VecDeque,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

/// Нахлёст соседних файлов одной записи в секундах. На монтаже их границу ставят на кадр, а длиннее секунды кадра не бывает. Не настройка: это условие стыка.
const OVERLAP_SECONDS: u32 = 1;

/// Как часто ждущий диска смотрит, не отменили ли запись. Не настройка: ни на что, кроме расторопности, не влияет.
const LOOKS_EVERY: Duration = Duration::from_millis(20);

/// Файл, в который пишут, или уже закрытый.
struct Reel {
    draft: Draft,
    /// Номер его первого отсчёта в записи.
    from: u64,
}

impl Reel {
    fn saved_to(&self) -> u64 {
        self.from + self.draft.confirmed()
    }

    /// Докуда в нём есть сказанное, даже если диск его не подтвердил.
    fn said_to(&mut self) -> u64 {
        self.from.saturating_add(self.draft.said())
    }
}

pub(super) struct Writer<'a> {
    pub shelf: &'a Shelf,
    pub shared: &'a Shared,
    pub stock: &'a Stock,
    pub rules: RecordingRules,
    pub sample_rate: u32,
}

/// То, что ещё может понадобиться новому файлу.
#[derive(Default)]
struct Kept {
    blocks: VecDeque<(u64, Block)>,
    /// Номер отсчёта за последним куском.
    end: u64,
    /// Где в записи тишина вместо пропавшего: от какого отсчёта и до какого.
    holes: Vec<(u64, u64)>,
}

impl Kept {
    fn push(&mut self, block: Block) {
        let from = self.end;
        self.pass(&block);
        self.blocks.push_back((from, block));
    }

    /// Кусок прошёл мимо: писать его уже некуда.
    fn pass(&mut self, block: &Block) {
        let from = self.end;
        self.end += block.length();
        if matches!(block, Block::Silence(_)) {
            self.holes.push((from, self.end));
        }
    }

    /// Всё до этого отсчёта больше не нужно.
    fn forget_before(&mut self, sample: u64) {
        while let Some((from, block)) = self.blocks.front() {
            if from + block.length() > sample {
                return;
            }
            self.blocks.pop_front();
        }
    }

    fn begin(&self) -> u64 {
        self.blocks.front().map_or(self.end, |(from, _)| *from)
    }
}

impl Writer<'_> {
    /// Пишет, пока микрофон не закроется, и ставит готовое на место.
    pub(super) fn run(&self, mut first: Draft) -> Written {
        let mut kept = Kept::default();
        let mut trouble = None;
        let begun = first.begin(self.sample_rate);
        let mut closed: Vec<Reel> = Vec::new();
        let mut reel = Some(Reel {
            draft: first,
            from: 0,
        });
        let mut give_up = begun.err().map_or(Ok(()), |broken| {
            self.change(&broken, &mut reel, &mut closed, &kept)
        });
        let mut confirm_at = Instant::now() + self.rules.confirm_every;
        // Сколько отсчётов звука ждут файла в памяти.
        let mut homeless = 0;
        let interrupted = loop {
            let patience = confirm_at.saturating_duration_since(Instant::now());
            match self.stock.next(patience) {
                Next::Over(why) => break why,
                Next::Nothing => {}
                Next::Block(block) => {
                    homeless += block.sound();
                    if give_up.is_ok() {
                        kept.push(block);
                        give_up = self.write(&mut reel, &mut closed, &kept);
                    } else {
                        kept.pass(&block);
                    }
                }
            }
            if give_up.is_ok() && Instant::now() >= confirm_at {
                give_up = self.confirm(&mut reel, &mut closed, &mut kept);
                confirm_at = Instant::now() + self.rules.confirm_every;
            }
            if reel.is_some() || give_up.is_err() {
                // Сказанное в файле или пропало: запас свободен.
                self.stock.is_written(std::mem::take(&mut homeless));
            }
            self.note_saved(reel.as_ref(), &closed);
            if let Err(error) = &give_up {
                trouble.get_or_insert_with(|| error.clone());
                self.shared.stop.store(true, Ordering::Release);
            }
        };
        if give_up.is_ok()
            && let Err(error) = self.finish(&mut reel, &mut closed, &kept)
        {
            trouble.get_or_insert(error);
        }
        closed.extend(reel);
        Written {
            reels: closed,
            length: kept.end,
            holes: kept.holes,
            interrupted: trouble.or(interrupted),
        }
    }

    /// Сколько от начала записи уже на накопителе: остальное живёт только в памяти.
    fn note_saved(&self, reel: Option<&Reel>, closed: &[Reel]) {
        let saved = closed.iter().chain(reel).map(Reel::saved_to).max();
        self.shared
            .saved
            .store(saved.unwrap_or(0), Ordering::Release);
    }

    /// Дописывает в файл всё, чего в нём ещё нет.
    fn write(
        &self,
        reel: &mut Option<Reel>,
        closed: &mut Vec<Reel>,
        kept: &Kept,
    ) -> Result<(), EngineError> {
        let Some(own) = reel else { return Ok(()) };
        match fill(own, kept) {
            Ok(()) => Ok(()),
            Err(broken) => self.change(&broken, reel, closed, kept),
        }
    }

    /// Велит диску подтвердить написанное. Подтверждённое, кроме нахлёста, из памяти уходит.
    fn confirm(
        &self,
        reel: &mut Option<Reel>,
        closed: &mut Vec<Reel>,
        kept: &mut Kept,
    ) -> Result<(), EngineError> {
        let Some(own) = reel else {
            return self.look_for_a_place_again(reel, closed, kept);
        };
        if let Err(broken) = own.draft.confirm() {
            self.change(&broken, reel, closed, kept)?;
        }
        if let Some(own) = reel {
            kept.forget_before(own.saved_to().saturating_sub(self.overlap()));
        }
        Ok(())
    }

    fn finish(
        &self,
        reel: &mut Option<Reel>,
        closed: &mut Vec<Reel>,
        kept: &Kept,
    ) -> Result<(), EngineError> {
        loop {
            let Some(own) = reel else {
                if kept.end == 0 || !self.waits_for_the_disk() {
                    return Ok(());
                }
                self.look_for_a_place_again(reel, closed, kept)?;
                continue;
            };
            match own.draft.finish() {
                Ok(()) => return Ok(()),
                Err(broken) if own.saved_to() == kept.end => {
                    // Весь звук уже подтверждён, не дописался только заголовок.
                    own.draft.seal(&broken);
                    return Ok(());
                }
                Err(broken) => self.change(&broken, reel, closed, kept)?,
            }
        }
    }

    /// Даёт молчащему диску время. `false` — запись отменили, и ждать нечего.
    fn waits_for_the_disk(&self) -> bool {
        let since = Instant::now();
        while !self.shared.is_unwanted() {
            // Времени могло стать мало, пока ждали: тогда и места перебирают чаще.
            let pause = self.rules.confirm_every;
            let pause = pause.min(self.shared.patience.within());
            if since.elapsed() >= pause {
                return true;
            }
            std::thread::sleep(LOOKS_EVERY);
        }
        false
    }

    const fn overlap(&self) -> u64 {
        (self.sample_rate * OVERLAP_SECONDS) as u64
    }

    /// Прежний файл больше не дописывают: продолжают в новом, там, где диск согласится. Место годится, только если в нём подтвердилось всё, чего нет в прежних.
    fn change(
        &self,
        broken: &Broken,
        reel: &mut Option<Reel>,
        closed: &mut Vec<Reel>,
        kept: &Kept,
    ) -> Result<(), EngineError> {
        eprintln!("Запись голоса продолжают в новом файле: {}", broken.why());
        if let Some(mut own) = reel.take() {
            own.draft.seal(broken);
            self.part_with(own, closed);
        }
        self.look_for_a_place(Some(broken.why().clone()), reel, closed, kept)
    }

    /// Места так и не нашлось, но какой-то диск ещё не отказал, а промолчал. Или отказали все, а программу заканчивают, и другого случая не будет. Спрашивают снова.
    fn look_for_a_place_again(
        &self,
        reel: &mut Option<Reel>,
        closed: &mut Vec<Reel>,
        kept: &Kept,
    ) -> Result<(), EngineError> {
        let why = self.shelf.hears_the_silent_out();
        self.look_for_a_place(why, reel, closed, kept)
    }

    /// `why` — отказ, с которого всё началось. Неизвестен — назовут первый из здешних.
    fn look_for_a_place(
        &self,
        mut why: Option<EngineError>,
        reel: &mut Option<Reel>,
        closed: &mut Vec<Reel>,
        kept: &Kept,
    ) -> Result<(), EngineError> {
        for folder in self.shelf.folders() {
            let saved_to = closed.iter().map(Reel::saved_to).max().unwrap_or(0);
            let from = saved_to.saturating_sub(self.overlap()).max(kept.begin());
            let mut draft = match self.shelf.begin_in(&folder) {
                Ok(draft) => draft,
                Err(error) => {
                    eprintln!("Запись голоса здесь не продолжить: {error}");
                    why.get_or_insert(error);
                    continue;
                }
            };
            let begun = draft.begin(self.sample_rate);
            let mut next = Reel { draft, from };
            let filled = begun
                .and_then(|()| fill(&mut next, kept))
                .and_then(|()| next.draft.confirm());
            let Err(broken) = filled else {
                *reel = Some(next);
                return Ok(());
            };
            eprintln!("Запись голоса здесь не продолжить: {}", broken.why());
            why.get_or_insert_with(|| broken.why().clone());
            next.draft.seal(&broken);
            self.part_with(next, closed);
        }
        if self.shelf.has_silent() {
            eprintln!("Запись голоса ждёт в памяти: диск не отвечает");
            return Ok(());
        }
        if self.shared.tries_to_the_last() {
            eprintln!("Запись голоса ждёт в памяти: до конца программы ещё есть время");
            return Ok(());
        }
        Err(why.unwrap_or_else(super::cancelled))
    }

    fn part_with(&self, reel: Reel, closed: &mut Vec<Reel>) {
        if reel.draft.is_silent() {
            self.shelf.loses_reach_of(&reel.draft);
        }
        closed.push(reel);
        self.note_saved(None, closed);
    }
}

/// Дописывает в файл всё из памяти, что идёт после написанного.
fn fill(reel: &mut Reel, kept: &Kept) -> Result<(), Broken> {
    for (from, block) in &kept.blocks {
        let at = reel.from + reel.draft.written();
        let skipped = at.saturating_sub(*from);
        if skipped >= block.length() {
            continue;
        }
        match block {
            Block::Sound(samples) => append(reel, &samples[skipped as usize..])?,
            Block::Silence(length) => {
                let mut left = length - skipped;
                while left > 0 {
                    let piece = left.min(SILENCE.len() as u64) as usize;
                    append(reel, &SILENCE[..piece])?;
                    left -= piece as u64;
                }
            }
        }
    }
    Ok(())
}

const SILENCE: [f32; 4096] = [0.0; 4096];

fn append(reel: &mut Reel, samples: &[f32]) -> Result<(), Broken> {
    if !reel.draft.has_room_for(samples.len()) {
        // Дальше размер в заголовок не поместится: это такой же конец файла, как и отказ диска.
        return Err(Broken::Append(
            reel.draft.failure("the file cannot be any longer"),
        ));
    }
    reel.draft.append(samples)
}

/// Записанное, которому ещё не нашли места.
pub(super) struct Written {
    reels: Vec<Reel>,
    /// Сколько отсчётов прошло от первого до последнего.
    length: u64,
    holes: Vec<(u64, u64)>,
    interrupted: Option<EngineError>,
}

/// Записанное на своих местах.
pub(super) struct Saved {
    pub parts: Vec<TakePart>,
    pub length: MediaTime,
    /// Сколько отсчётов пропало: и тех, на чьём месте тишина, и тех, которых нет ни в одном файле.
    pub lost: u64,
    pub interrupted: Option<EngineError>,
}

impl Written {
    /// Записывать было нечего.
    pub(super) const fn is_empty(&self) -> bool {
        self.length == 0
    }

    pub(super) fn why(&self) -> Option<&EngineError> {
        self.interrupted.as_ref()
    }

    /// Файлы не нужны: их убирают, пока под их именами они сами.
    pub(super) fn remove(self) {
        self.reels.iter().for_each(|own| own.draft.remove());
    }

    /// Ставит файлы на место. Чего ни в одном нет, то потеряно.
    ///
    /// Файл, весь звук которого лежит в соседних, уходит. Под рабочим именем остаётся только то, чего больше нет нигде: его предложит вернуть следующий запуск.
    pub(super) fn settle(self, shelf: &Shelf, sample_rate: u32) -> Saved {
        let time = |samples: u64| MediaTime::from_samples(samples as i64, sample_rate);
        let mut trouble = self.interrupted;
        let mut parts = Vec::new();
        let mut missing = Vec::new();
        // Сказанное, которое лежит на замолчавшем диске.
        let mut aside: Vec<(u64, u64)> = Vec::new();
        let mut saved_to = 0;
        let mut saved: Vec<(u64, u64)> = Vec::new();
        let mut spare: Vec<Reel> = Vec::new();
        let mut out_of_reach: Option<EngineError> = None;
        for Reel { mut draft, from } in self.reels {
            draft.recheck();
            if draft.is_silent() {
                shelf.loses_reach_of(&draft);
            }
            // Нового сверх прежних в нём нет. Нужен ли он, видно, когда улягутся все: неподтверждённого могло не оказаться больше нигде.
            if draft.confirmed() == 0 || from + draft.confirmed() <= saved_to {
                spare.push(Reel { draft, from });
                continue;
            }
            let settled = shelf.settle(draft);
            let mut is_out_of_reach = false;
            for draft in settled.spare {
                if draft.is_silent() {
                    shelf.loses_reach_of(&draft);
                    out_of_reach = Some(draft.failure(SILENT));
                }
                if draft.is_silent() && draft.is_named() {
                    // Подтверждённое лежит в этом файле и не пропало, хотя в дубль сейчас не попадёт. Сам файл не трогают.
                    aside.push((from, from + draft.confirmed()));
                    is_out_of_reach = true;
                }
                spare.push(Reel { draft, from });
            }
            match settled.placed {
                Ok(placed) => {
                    missing.push((saved_to, from.max(saved_to)));
                    saved_to = saved_to.max(from + placed.samples);
                    saved.push((from, from + placed.samples));
                    parts.push(TakePart {
                        path: placed.path,
                        start: time(from),
                        length: time(placed.samples),
                        is_rescued: placed.is_rescued,
                        identity: placed.identity,
                    });
                }
                Err(_) if is_out_of_reach => {}
                Err(error) => {
                    eprintln!("Запись голоса не сохранена: {error}");
                    trouble.get_or_insert(error);
                }
            }
        }
        for own in &mut spare {
            if is_within((own.from, own.said_to()), &saved) {
                own.draft.retire();
            }
        }
        missing.push((saved_to, self.length));
        if parts.is_empty() {
            trouble = trouble.or(out_of_reach);
        }
        // Тишина на месте пропавшего — пропажа, в каком бы файле она ни лежала.
        let mut lost = self.holes;
        lost.extend(without(missing, &aside));
        Saved {
            parts,
            length: time(saved_to),
            lost: covered(lost),
            interrupted: trouble,
        }
    }
}

/// Лежит ли отрезок целиком внутри этих, вместе взятых.
fn is_within((from, to): (u64, u64), spans: &[(u64, u64)]) -> bool {
    let mut spans = spans.to_vec();
    spans.sort_unstable();
    let mut reached = from;
    for (from, to) in spans {
        if from <= reached {
            reached = reached.max(to);
        }
    }
    reached >= to
}

/// Эти отрезки без того, что накрывают другие.
fn without(mut spans: Vec<(u64, u64)>, others: &[(u64, u64)]) -> Vec<(u64, u64)> {
    for (from, to) in others {
        let cut = |(start, end): (u64, u64)| [(start, end.min(*from)), (start.max(*to), end)];
        spans = spans.into_iter().flat_map(cut).collect();
        spans.retain(|(start, end)| start < end);
    }
    spans
}

/// Сколько отсчётов в этих отрезках. Общее у них считают один раз.
fn covered(mut spans: Vec<(u64, u64)>) -> u64 {
    spans.sort_unstable();
    let mut counted_to = 0;
    let mut samples = 0;
    for (from, to) in spans {
        samples += to.saturating_sub(from.max(counted_to));
        counted_to = counted_to.max(to);
    }
    samples
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::recording::{
        stand::BadDisk,
        tests::{folders, scratch, shelf, sound_in, spoken},
        unfinished_in,
    };
    use free_place::test_support::every_call::{Calls, Mishap, through_every_call};
    use std::{
        fs,
        os::unix::fs::PermissionsExt as _,
        path::{Path, PathBuf},
        sync::Arc,
    };

    /// Место ищут файлам одной записи. Все они начинаются с её начала.
    fn settled(drafts: Vec<Draft>, shelf: &Shelf) -> Saved {
        let length = drafts.iter().map(Draft::written).max().unwrap_or_default();
        let reels = drafts.into_iter().map(|draft| Reel { draft, from: 0 });
        let written = Written {
            reels: reels.collect(),
            length,
            holes: Vec::new(),
            interrupted: None,
        };
        written.settle(shelf, 1000)
    }

    /// Имя сменить не дали, и звук переписали в спасённое. Прежний файл второй раз не предлагают: всё, что в нём было, уже лежит под постоянным именем.
    #[test]
    fn what_was_copied_away_is_not_offered_again() {
        type Harm = fn(&Path);
        let harms: [(&str, Harm); 2] = [
            ("папка закрыта для правок", |folder| {
                fs::set_permissions(folder, fs::Permissions::from_mode(0o555)).unwrap();
            }),
            ("все имена заняты", |folder| {
                for number in 1..=1000 {
                    fs::write(folder.join(format!("Voice {number}.wav")), b"").unwrap();
                }
            }),
        ];
        for (what, harm) in harms {
            let home = scratch("shelf-copied");
            let shelf = shelf(&home);
            let usual = shelf.folders().swap_remove(0);
            let draft = spoken(&shelf, &[0.25; 9]);
            harm(&usual);
            let saved = settled(vec![draft], &shelf);
            let [placed] = &saved.parts[..] else {
                panic!("{what}: {:?}", saved.parts);
            };
            assert_eq!(
                placed.path,
                home.join("rescued").join("Voice 1.wav"),
                "{what}"
            );
            assert_eq!(sound_in(&placed.path), [0.25f32.to_le_bytes(); 9].concat());
            for folder in shelf.folders() {
                assert_eq!(unfinished_in(&folder).unwrap(), [], "{what}");
            }
            assert_eq!(shelf.begun().left(), Vec::<PathBuf>::new(), "{what}");
            fs::set_permissions(&usual, fs::Permissions::from_mode(0o755)).unwrap();
            fs::remove_dir_all(home).unwrap();
        }
    }

    /// Диск принял звук, но не подтвердил, и в копию он не вошёл. Такой файл остаётся, и о нём говорят. А тишина на месте пропавшего в самом конце возвращения не стоит.
    #[test]
    fn sound_that_is_nowhere_else_stays() {
        for (tail, stays) in [(0.5, true), (0.0, false)] {
            let home = scratch("shelf-tail");
            let shelf = shelf(&home);
            let usual = shelf.folders().swap_remove(0);
            let mut draft = spoken(&shelf, &[0.25; 9]);
            draft.append(&[tail; 3]).unwrap();
            fs::set_permissions(&usual, fs::Permissions::from_mode(0o555)).unwrap();
            let working = draft.path().to_owned();
            let saved = settled(vec![draft], &shelf);
            assert!(saved.parts[0].is_rescued);
            assert_eq!(saved.length, MediaTime::from_samples(9, 1000));
            let left = shelf.begun().left();
            let expected = if stays { vec![working] } else { Vec::new() };
            assert_eq!(left, expected, "в конце {tail}");
            fs::set_permissions(&usual, fs::Permissions::from_mode(0o755)).unwrap();
            fs::remove_dir_all(home).unwrap();
        }
    }

    /// Файл убрали из-под записи, и при спасении диск один раз ответил неправду, на каком бы обращении это ни случилось. Дублем становится только копия, в которой весь звук, и одной неправды мало,
    /// чтобы её не было. Поток здесь один, поэтому перебор полный и всякий раз тот же.
    #[test]
    fn a_copy_that_differs_is_never_a_take() {
        let tried = through_every_call(|number| {
            let home = scratch(&format!("writer-lies-{number}"));
            let disk = BadDisk::with(Calls::breaking(number, Mishap::Lies));
            let shelf = Shelf::new(folders(&home), Arc::new(disk.clone()));
            let draft = spoken(&shelf, &[0.25; 9]);
            fs::remove_file(draft.path()).unwrap();
            let saved = settled(vec![draft], &shelf);
            let [part] = &saved.parts[..] else {
                panic!("обращение {number}: {:?}", saved.interrupted);
            };
            let sound = sound_in(&part.path);
            assert_eq!(sound, [0.25f32.to_le_bytes(); 9].concat(), "{number}");
            fs::remove_dir_all(home).unwrap();
            disk.calls.made() > number
        });
        assert!(tried > 10, "перебирать было нечего: {tried}");
    }

    /// Файлы убрали из-под записи, а диск не подтвердил ни одной копии первого. Весь его звук сохранён во втором, и недописанные копии не остаются. Не сохранён нигде — копии лежат до
    /// следующего запуска, и о них говорят.
    #[test]
    fn failed_copies_stay_only_while_their_sound_is_nowhere_else() {
        for (refusals, parts, left) in [(2, 1, 0), (4, 0, 4)] {
            let home = scratch("writer-copies");
            let disk = BadDisk::default();
            let shelf = Shelf::new(folders(&home), Arc::new(disk.clone()));
            let drafts = vec![spoken(&shelf, &[0.25; 9]), spoken(&shelf, &[0.25; 12])];
            for draft in &drafts {
                fs::remove_file(draft.path()).unwrap();
            }
            disk.refuse_to_confirm(refusals);
            let saved = settled(drafts, &shelf);
            assert_eq!(saved.parts.len(), parts, "отказов {refusals}");
            assert!(saved.interrupted.is_some(), "отказов {refusals}");
            assert_eq!(shelf.begun().left().len(), left, "отказов {refusals}");
            fs::remove_dir_all(home).unwrap();
        }
    }
}
