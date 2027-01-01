//! Поток записи: берёт сказанное из запаса и кладёт на диск.
//!
//! Всё, что диск ещё не подтвердил, остаётся в памяти. Поэтому отказ диска сказанного не уносит: файл закрывают на том, что в нём точно есть, а продолжение начинают в новом файле
//! с того же места, с небольшим нахлёстом. Отказали и все остальные места — запись кончается сразу, и человек узнаёт об этом тогда же.
use super::{
    RecordingRules, Shared, TakePart,
    draft::{Broken, Draft},
    shelf::Shelf,
    stock::{Block, Next, Stock},
};
use crate::{error::EngineError, time::MediaTime};
use std::{collections::VecDeque, sync::atomic::Ordering, time::Instant};

/// Нахлёст соседних файлов одной записи в секундах. На монтаже их границу ставят на кадр, а длиннее секунды кадра не бывает. Не настройка: это условие стыка.
const OVERLAP_SECONDS: u32 = 1;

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
        let interrupted = loop {
            let patience = confirm_at.saturating_duration_since(Instant::now());
            match self.stock.next(patience) {
                Next::Over(why) => break why,
                Next::Nothing => {}
                Next::Block(block) => {
                    if give_up.is_ok() {
                        kept.push(block.clone());
                        give_up = self.write(&mut reel, &mut closed, &kept);
                    } else {
                        kept.pass(&block);
                    }
                    self.stock.is_written(&block);
                }
            }
            if give_up.is_ok() && Instant::now() >= confirm_at {
                give_up = self.confirm(&mut reel, &mut closed, &mut kept);
                confirm_at = Instant::now() + self.rules.confirm_every;
            }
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
        let Some(own) = reel else { return Ok(()) };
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
        while let Some(own) = reel {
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
        Ok(())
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
            closed.push(own);
        }
        for folder in self.shelf.folders() {
            let saved_to = closed.iter().map(Reel::saved_to).max().unwrap_or(0);
            let from = saved_to.saturating_sub(self.overlap()).max(kept.begin());
            let mut draft = match self.shelf.begin_in(&folder) {
                Ok(draft) => draft,
                Err(error) => {
                    eprintln!("Запись голоса здесь не продолжить: {error}");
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
            next.draft.seal(&broken);
            closed.push(next);
        }
        Err(broken.why().clone())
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
        self.reels.into_iter().for_each(|own| own.draft.remove());
    }

    /// Ставит файлы на место. Чего ни в одном нет, то потеряно.
    pub(super) fn settle(self, shelf: &Shelf, sample_rate: u32) -> Saved {
        let time = |samples: u64| MediaTime::from_samples(samples as i64, sample_rate);
        let mut trouble = self.interrupted;
        let mut parts = Vec::new();
        let mut missing = self.holes;
        let mut saved_to = 0;
        for Reel { mut draft, from } in self.reels {
            if draft.written() == 0 {
                draft.remove();
                continue;
            }
            // Нового сверх прежних в нём нет. Звук всё равно не стирают: файл лежит под рабочим именем, и его найдёт следующий запуск.
            if from + draft.confirmed() <= saved_to {
                continue;
            }
            match shelf.settle(&mut draft) {
                Ok(placed) => {
                    missing.push((saved_to, from.max(saved_to)));
                    saved_to = saved_to.max(from + placed.samples);
                    parts.push(TakePart {
                        path: placed.path,
                        start: time(from),
                        length: time(placed.samples),
                        is_rescued: placed.is_rescued,
                        identity: placed.identity,
                    });
                }
                Err(error) => {
                    eprintln!("Запись голоса не сохранена: {error}");
                    trouble.get_or_insert(error);
                }
            }
        }
        missing.push((saved_to, self.length));
        Saved {
            parts,
            length: time(saved_to),
            lost: covered(missing),
            interrupted: trouble,
        }
    }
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
