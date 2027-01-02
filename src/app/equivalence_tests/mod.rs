//! Одно намерение — рукой в окне, программой через канал окна, программой через канал службы без окна и прямым вызовом ядра —
//! обязано дать одно и то же: документ, запись истории, отмену, причину отказа, событие, кадр и звук.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `stand` | Четыре исполнителя и наблюдатель за их ядрами |
//! | `speaker` | Как просит программа |
//! | `start` | С какого проекта начинают |
//! | `compare` | Что сравнивают; `compare_tests` — что испорченное сравнитель замечает |
//! | `eye` | Наблюдатель: чем он читает |
//! | `numbers` | Номера, свои у каждого прогона, в порядковые |
//! | `shelf` | Что лежит на полках и с чем связана графика |
//! | `intents` | Сами намерения |
//! | `minimized` | Те же намерения рукой, но окно сворачивают, едва оно что-нибудь заказало |
//! | `process` | Три намерения ещё и через отдельный процесс службы: файл байт в байт |
//! | `roads` | Каждое имя языка по трём дорогам без окна: прямой вызов, служба, отдельный процесс |
//! | `coverage` | Что не сравнивается: список в `uncovered.txt` только убывает |
//! | `ux` | Окно выглядит иначе: программа не замечает, рука честно падает |
use super::editing_tests::seconds;
use crate::model::{
    ids::ClipId,
    project::Project,
    time::{Time, TimeRange},
};
// Правки документа прямо, мимо истории: ими стенд строит стартовые проекты.
use crate::test_support::DirectEdits as _;
use protocol::VariantId;

mod compare;
mod compare_tests;
mod controls;
mod coverage;
mod eye;
#[cfg(unix)]
mod films;
mod intents;
mod minimized;
mod numbers;
#[cfg(unix)]
mod process;
#[cfg(unix)]
mod roads;
mod shelf;
mod speaker;
mod stand;
mod start;
mod ux;

use intents::{Ends, Intent};

/// Файл проекта без отметок работы. У каждого открытия они свои, а о монтаже ничего не говорят; всё остальное остаётся байт в байт.
#[cfg(unix)]
fn without_marks(file: &str) -> String {
    const START: &str = "  \"marks\": [\n";
    const END: &str = "\n  ],\n";
    let Some((before, after)) = file.split_once(START) else {
        return file.to_owned();
    };
    let (_, after) = after.split_once(END).expect("конец отметок");
    format!("{before}{after}")
}
