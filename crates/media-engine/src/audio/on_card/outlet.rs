//! Выход графа: отдаёт каждый отсчёт проекта ровно один раз и сшивает звук, когда его источник сменился.
use super::seam::Seam;
use sound::{Block, Generation};

/// Чей звук слышно. Номер поколения отличает одно и то же состояние до правки и после неё.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Voice {
    Card(Generation),
    Reference(Generation),
    /// Граф спит: на входе давно тишина, и хвост отзвучал.
    Asleep,
    /// Не успел никто: звучит то, что велит политика.
    Policy,
}

/// Ответ на один блок.
pub(super) struct Told<'a> {
    pub(super) block: &'a Block,
    pub(super) voice: Voice,
    pub(super) sound: &'a mut [f32],
    /// Отсчёт того же источника прямо перед блоком. Пусто, если он неизвестен.
    pub(super) before: &'a [f32],
}

/// Конец прошлого ответа: по нему сшивается стык.
struct Ending {
    voice: Voice,
    /// Отсчёт сразу за ним.
    end: i64,
    frame: Vec<f32>,
}

pub(super) struct Outlet {
    /// Отсчёт проекта, который уйдёт получателю следующим.
    next: i64,
    /// Чей звук отдан последним и чем он кончился.
    sounding: Option<Voice>,
    last: Vec<f32>,
    ending: Option<Ending>,
    seam: Seam,
}

impl Outlet {
    pub(super) fn new(channels: usize) -> Self {
        Self {
            next: 0,
            sounding: None,
            last: vec![0.0; channels],
            ending: None,
            seam: Seam::default(),
        }
    }

    pub(super) fn start_over(&mut self, from: i64) {
        self.next = from;
        self.sounding = None;
        self.ending = None;
        self.seam.forget();
    }

    /// Продолжает звук прошлого плана: с того же места и без щелчка.
    pub(super) fn go_on_after(&mut self, previous: &Self) {
        self.next = previous.next;
        self.sounding = previous.sounding;
        self.last.clone_from(&previous.last);
    }

    pub(super) const fn next(&self) -> i64 {
        self.next
    }

    /// Отдан ли уже хоть один отсчёт.
    pub(super) const fn is_sounding(&self) -> bool {
        self.sounding.is_some()
    }

    /// Дописывает в `ready` ту часть ответа, которую ещё не отдавали. `latency` — задержка графа, `seam` — длина
    /// стыка. Возвращает, сколько отсчётов отдано.
    pub(super) fn deliver(
        &mut self,
        told: Told<'_>,
        latency: u32,
        seam: u32,
        ready: &mut Vec<f32>,
    ) -> u32 {
        let Told {
            block,
            voice,
            sound,
            before,
        } = told;
        let channels = self.last.len();
        let first = block.first_frame - i64::from(latency);
        let skipped = (self.next - first).clamp(0, i64::from(block.frames)) as usize;
        let ending = self.ending.replace(Ending {
            voice,
            end: block.end(),
            frame: sound[sound.len() - channels..].to_vec(),
        });
        let fresh = block.frames - skipped as u32;
        if fresh == 0 {
            return 0;
        }
        // Граф просыпается с чистой памятью: до первого звука у него была та же тишина.
        let is_switched = |sounding| sounding != voice && sounding != Voice::Asleep;
        if self.sounding.is_some_and(is_switched) {
            let own = match &ending {
                _ if skipped > 0 => &sound[(skipped - 1) * channels..skipped * channels],
                Some(known) if known.voice == voice && known.end == block.first_frame => {
                    &known.frame
                }
                _ if !before.is_empty() => before,
                // Прошлого у источника не узнать: волна хотя бы не рвётся.
                _ => &sound[..channels],
            };
            self.seam.begin(&self.last, own, seam);
        }
        let sound = &mut sound[skipped * channels..];
        self.seam.smooth(sound);
        self.last.copy_from_slice(&sound[sound.len() - channels..]);
        self.sounding = Some(voice);
        self.next += i64::from(fresh);
        ready.extend_from_slice(sound);
        fresh
    }
}
