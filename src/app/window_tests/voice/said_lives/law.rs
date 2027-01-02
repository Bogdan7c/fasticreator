//! Закон сказанного: где оно обязано быть и что человеку обязаны были показать.
use super::{room::FOREIGN_SAMPLE, *};
use crate::{
    app::voice_recording::tests::next_start::hidden_from_the_next_start, model::project::Project,
    project_file::load_document,
};
use media_engine::recording::{offered_to_the_next_start, stand::samples_in};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

/// Виды бед: цепочку укорачивают, пока повторяется беда того же вида.
const LOST: &str = "сказанного нет в проекте, его не предложат и о нём не сказали";
pub(super) const NEVER_ENDS: &str = "беды кончились, а запись нет";
const FOREIGN: &str = "вернули запись, которой не показывали";
pub(super) const NOT_RESTORED: &str =
    "показанную запись просили вернуть, а она осталась под рабочим именем";
const HIDDEN: &str = "записи нет в файле проекта, а следующий запуск о ней промолчит";
const SIGN_IS_OFF: &str = "знак погас, а системы устройство не отпустила";
pub(super) const NOT_LET: &str = "новой записи мешает прежнее устройство";

/// Отсчётов в секунде у стенда.
pub(super) const RATE: f64 = 1000.0;

/// Столько ещё живёт программа, с окном которой простились: живой диск дописывает за сотые.
const WRITES_ON_FOR: Duration = Duration::from_millis(400);

/// Чем жизнь была полна: пустые жизни ничего не проверяют.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Lived {
    /// Сколько раз сказали то, что обязано остаться.
    pub spoken: usize,
    /// Сколько раз отвечали «вернуть» о тех, кого показали, и сколько — о подменённых.
    pub restored: usize,
    pub swapped: usize,
    /// Сколько файлов подменили.
    pub moved: usize,
    /// Сколько недописанных записей оставили соседи.
    pub neighbours: usize,
    /// Закрылось ли окно само.
    pub closed: usize,
    /// Сколько раз потерянное или отложенное нашлось только в словах окна.
    pub told: usize,
}

impl Lived {
    pub fn adds(&mut self, other: Self) {
        self.spoken += other.spoken;
        self.restored += other.restored;
        self.swapped += other.swapped;
        self.moved += other.moved;
        self.neighbours += other.neighbours;
        self.closed += other.closed;
        self.told += other.told;
    }

    /// В случайных жизнях остальное — везение, поэтому полноты требуют от известных концов.
    pub const fn is_lively(&self) -> bool {
        self.spoken > 0 && self.closed > 0
    }

    pub const fn is_full(&self) -> bool {
        self.spoken > 0 && self.restored > 0 && self.moved > 0 && self.closed > 0 && self.told > 0
    }
}

/// Отсчёты файла. Читают его один раз на взгляд.
type Files = BTreeMap<PathBuf, Vec<usize>>;

fn sound_of<'a>(files: &'a mut Files, path: &Path) -> &'a [usize] {
    let own = files.entry(path.to_owned());
    own.or_insert_with(|| match path.exists() {
        true => samples_in(path),
        false => Vec::new(),
    })
}

/// Что из сказанного стоит в проекте: на монтаже — только видимое, в библиотеке — весь файл, если клипа из него нет.
fn in_project(document: &Project, files: &mut Files) -> BTreeSet<usize> {
    // Край клипа встаёт на кадр, и меньше кадра с краю он спрятать вправе.
    let frame = document.settings().frame_rate().frame_duration();
    let frame = (frame.as_secs_f64() * RATE).ceil() as usize;
    let mut found = BTreeSet::new();
    for source in document.media_sources() {
        let Some(path) = source.asset_path().map(Path::new) else {
            continue;
        };
        let sound = sound_of(files, path);
        let clips = document.clips_everywhere();
        let clips = clips.filter(|clip| clip.media_source() == Some(source.id()));
        let mut is_placed = false;
        for clip in clips {
            is_placed = true;
            let from = (clip.source_start().as_secs_f64() * RATE).round() as usize;
            let to = from + (clip.duration().as_secs_f64() * RATE).round() as usize;
            let seen = from.saturating_sub(frame)..(to + frame).min(sound.len());
            found.extend(sound.get(seen).unwrap_or_default());
        }
        if !is_placed {
            found.extend(sound);
        }
    }
    found
}

/// Сколько среди файлов подложенных: их узнают по последнему отсчёту.
pub(super) fn foreign_among<'a>(files: impl Iterator<Item = &'a Path>) -> usize {
    let mark = (FOREIGN_SAMPLE * (1 << 23) as f32) as usize - 1;
    let files = files.filter(|own| own.exists());
    files
        .filter(|own| samples_in(own).last() == Some(&mark))
        .count()
}

/// Сколько отсчётов эти слова называют пропавшими. Общий счёт стоит в самой строке, а в подсказке он разложен по причинам.
pub(super) fn lost_in(words: &str) -> usize {
    let words = words.lines().next().unwrap_or_default();
    let parts: Vec<_> = words.split(" s of sound is lost").collect();
    let named = parts[..parts.len() - 1].iter();
    let seconds = named.filter_map(|part| part.rsplit(' ').next()?.parse::<f64>().ok());
    (seconds.sum::<f64>() * RATE).ceil() as usize
}

impl Room {
    /// Сказанное, о котором не позаботился никто: в проекте его нет, следующий запуск не предложит, а человек о нём не читал.
    fn unaccounted(&mut self) -> Vec<usize> {
        let mut files = Files::new();
        let mut kept = if self.lived.closed > 0 {
            // Окна уже нет, и проект — это его файл.
            in_project(&load_document(&self.film).unwrap().document, &mut files)
        } else {
            in_project(self.app().document(), &mut files)
        };
        let folders = self.folders();
        for own in folders
            .iter()
            .flat_map(|own| offered_to_the_next_start(own))
        {
            kept.extend(sound_of(&mut files, &own));
        }
        let said = self.talker.said.clone();
        let left: BTreeSet<usize> = said.difference(&kept).copied().collect();
        if left.is_empty() {
            return Vec::new();
        }
        // Дальше верят только словам, которые человек видел.
        let seen = self.app().words_seen.clone();
        // Названное пропавшим сходится с пропавшим с точностью до кадра на запись.
        let named: usize = seen.iter().map(|words| lost_in(words)).sum();
        // Окно ещё живо, а слова закрыты вопросом: они ждут, и без них оно не закроется.
        let waiting = match self.lived.closed {
            0 => lost_in(&self.app().unseen_voice_words()),
            _ => 0,
        };
        let named = named + waiting + self.lost_untold;
        let is_named = named > 0 && left.len() <= named + 40 * self.lived.spoken;
        self.lived.told += 1;
        if is_named {
            Vec::new()
        } else {
            left.into_iter().collect()
        }
    }

    pub(super) fn all_is_kept(&mut self) {
        let left = self.unaccounted();
        if let (Some(first), Some(last)) = (left.first(), left.last()) {
            let seen = self.app().words_seen.clone();
            let told = format!(
                "{} отсчётов, от {first} до {last}; сказано: {seen:?}",
                left.len()
            );
            self.report(LOST, told);
        }
    }

    /// Программу убили прямо сейчас. Записи с постоянными именами от этого не прячутся.
    pub(super) fn nothing_is_hidden(&mut self) {
        let folders = self.folders();
        let hidden = hidden_from_the_next_start(&folders, &self.film);
        if !hidden.is_empty() {
            self.report(HIDDEN, format!("{hidden:?}"));
        }
    }

    /// Окна уже нет, а программа ещё жива, и диск отвечает только теперь. Дописанное после прощания не прячется тоже.
    pub(super) fn nothing_hides_after_the_goodbye(&mut self) {
        let until = Instant::now() + WRITES_ON_FOR;
        while self.finding.is_none() && Instant::now() < until {
            self.nothing_is_hidden();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Человек видит, что недописанное пропадёт, и соглашается.
    pub(super) fn lets_the_rest_go(&mut self) {
        let left = self.unaccounted();
        for own in &left {
            self.talker.said.remove(own);
        }
        self.talker.let_go.extend(left);
    }

    /// Передумал: ничего из этого он терять не согласен.
    pub(super) fn takes_the_word_back(&mut self) {
        let own = std::mem::take(&mut self.talker.let_go);
        self.talker.said.extend(own);
    }

    /// Сколько в проекте записей, которые кто-то подложил.
    pub(super) fn foreign_in_project(&mut self) -> usize {
        let sources = self.app().document().media_sources().to_vec();
        let files = sources.iter().filter_map(|own| own.asset_path());
        foreign_among(files.map(Path::new))
    }

    /// `allowed` — сколько подложенных там быть вправе: лежали и раньше, или человек видел в вопросе именно их.
    pub(super) fn only_the_shown_is_restored(&mut self, allowed: usize) {
        let foreign = self.foreign_in_project();
        if foreign > allowed {
            let told = format!("чужих в проекте {foreign}, а вправе быть {allowed}");
            self.report(FOREIGN, told);
        }
    }

    /// Устройство, которое система ещё не отпустила, молчащим не называют: слушает ли оно, знает она одна.
    pub(super) fn the_sign_is_true(&mut self) {
        let is_held = self.talker.stand.is_held();
        let is_lit = self.app().is_microphone_open();
        // Отпустить могли и между двумя вопросами.
        if is_held && !is_lit && self.talker.stand.is_held() {
            let told = format!("{:?}", self.app().state.last_notice);
            self.report(SIGN_IS_OFF, told);
        }
    }
}
