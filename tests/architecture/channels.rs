//! Конец канала — не тишина (правило 2 раздела «Five mistakes we do not repeat» в `AGENTS.md`).
//!
//! Поток, который отвечал, упал, и канал закрылся. `try_recv().ok()` прочтёт это как «новостей пока нет» и будет читать так вечно: на экране «готовится», очередь стоит, а ответа
//! не будет никогда. Поэтому «пусто», «вышел срок» и «закрыт» различают по именам.
//!
//! Две запрещённые формы:
//! - чтение, у которого неудач две (`try_recv`, `recv_timeout`, `recv_deadline`, `try_iter`), в функции, где ни одна неудача канала не названа: `TryRecvError::…`,
//!   `RecvTimeoutError::…`. Назвать довольно одной, остальное решает тот, кто пишет;
//! - `recv()`, конец которого тут же выброшен: `.ok()`, `.is_ok()`, `.is_err()`, `.unwrap_or_default()`, `let _ =`. Неудача у него одна, и назвать её можно как угодно: цикл `while let Ok`
//!   кончается вместе с каналом, `unwrap_or_else(|_| Err(…))` говорит, что вышло.
//!
//! Законные места названы в `lawful.txt`: закрытие там замечает кто-то другой, и сказано кто.
//!
//! Чего здесь не видно: функции, которая назвала неудачу одного канала и проглотила у другого; имени, взятого через `use TryRecvError::*` (оно даст ложную тревогу, а не тишину);
//! каналов, у которых чтение зовётся иначе.

use super::{lexer::Tree, ratchet::Finding, source::SourceFile};

pub const RULE: &str = "channel";

/// Неудач две или больше: ответа ещё нет и ответа уже не будет.
const TWO_ENDS: &[&str] = &["try_recv", "recv_timeout", "recv_deadline", "try_iter"];
/// Неудача одна: канал закрыт.
const ONE_END: &str = "recv";
/// Чем эту неудачу выбрасывают.
const THROWN_AWAY: &[&str] = &["ok", "is_ok", "is_err", "unwrap_or_default"];
/// Типы, по именам которых неудачи различают.
const NAMED_ENDS: &[&str] = &["TryRecvError", "RecvTimeoutError"];

pub fn check(code: &[SourceFile], findings: &mut Vec<Finding>) {
    for file in code {
        let mut found = Vec::new();
        scan(&file.trees, Ends::Unnamed, &mut found);
        findings.extend(found.into_iter().map(|(target, line)| Finding {
            rule: RULE,
            file: file.path.clone(),
            target,
            line,
        }));
    }
}

/// Различает ли неудачи канала функция, в которой стоит чтение.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ends {
    Named,
    Unnamed,
}

fn scan(trees: &[Tree], ends: Ends, found: &mut Vec<(String, u32)>) {
    // Тело следующей функции: своё «названо» у каждой.
    let mut next_body = None;
    for (at, tree) in trees.iter().enumerate() {
        match tree {
            Tree::Group { open: '{', trees } if next_body.is_some() => {
                scan(trees, next_body.take().unwrap_or(ends), found);
            }
            Tree::Group { trees, .. } => scan(trees, ends, found),
            Tree::Punct { text: ";" } => next_body = None,
            Tree::Ident { name, .. } if name == "fn" => {
                let mut after = trees[at..].iter();
                let body = after.find_map(|tree| tree.group('{'));
                next_body = body.map(|body| {
                    if names_an_end(body) {
                        Ends::Named
                    } else {
                        Ends::Unnamed
                    }
                });
            }
            Tree::Ident { name, line } => {
                let is_silent = ends == Ends::Unnamed && TWO_ENDS.contains(&name.as_str());
                let is_thrown = name == ONE_END && is_thrown_away(trees, at);
                if is_call(trees, at) && (is_silent || is_thrown) {
                    found.push((name.clone(), *line));
                }
            }
            _ => {}
        }
    }
}

/// `канал.имя(…)`.
fn is_call(trees: &[Tree], at: usize) -> bool {
    let is_method = at > 0 && trees[at - 1].is_punct(".");
    is_method
        && trees
            .get(at + 1)
            .is_some_and(|own| own.group('(').is_some())
}

/// Стоит ли где-нибудь в этом теле `TryRecvError::…` или `RecvTimeoutError::…`.
fn names_an_end(trees: &[Tree]) -> bool {
    trees.iter().enumerate().any(|(at, tree)| match tree {
        Tree::Group { trees, .. } => names_an_end(trees),
        Tree::Ident { name, .. } => {
            let is_path = trees.get(at + 1).is_some_and(|next| next.is_punct("::"));
            is_path && NAMED_ENDS.contains(&name.as_str())
        }
        _ => false,
    })
}

/// `recv().ok()` и `let _ = канал.recv();`.
fn is_thrown_away(trees: &[Tree], at: usize) -> bool {
    let after = trees.get(at + 2).filter(|dot| dot.is_punct("."));
    let next = after.and_then(|_| trees.get(at + 3)).and_then(Tree::ident);
    if next.is_some_and(|next| THROWN_AWAY.contains(&next)) {
        return true;
    }
    let is_last = trees.get(at + 2).is_none_or(|end| end.is_punct(";"));
    let start = trees[..at]
        .iter()
        .rposition(|tree| tree.is_punct(";") || tree.group('{').is_some());
    let own = &trees[start.map_or(0, |end| end + 1)..at];
    let is_dropped = matches!(own, [word, name, sign, ..]
        if word.is_ident("let") && name.is_ident("_") && sign.is_punct("="));
    is_last && is_dropped
}

/// Правило ловит то, ради чего его завели, и не трогает того, кто конец назвал.
#[cfg(test)]
mod tests {
    use super::{super::lexer::lex, Ends, scan};

    fn found_in(code: &str) -> Vec<String> {
        let mut found = Vec::new();
        scan(&lex(code).unwrap(), Ends::Unnamed, &mut found);
        found.into_iter().map(|(name, _)| name).collect()
    }

    #[test]
    fn a_closed_channel_is_never_plain_silence() {
        let silent = [
            (
                "fn a(&self) -> Option<u8> { self.news.try_recv().ok() }",
                "try_recv",
            ),
            (
                "fn a() { while let Ok(one) = news.try_recv() { hear(one); } }",
                "try_recv",
            ),
            (
                "fn a() { if news.recv_timeout(left).is_ok() { go(); } }",
                "recv_timeout",
            ),
            (
                "fn a() { match news.try_recv() { Ok(one) => hear(one), Err(_) => {} } }",
                "try_recv",
            ),
            (
                "fn a() { for one in news.try_iter() { hear(one); } }",
                "try_iter",
            ),
            ("fn a() -> Option<u8> { news.recv().ok() }", "recv"),
            ("fn a() { let _ = news.recv(); }", "recv"),
            // Назвал сосед, а не он сам.
            (
                "fn b() { TryRecvError::Empty; } fn a() { news.try_recv().ok() }",
                "try_recv",
            ),
        ];
        for (code, name) in silent {
            assert_eq!(found_in(code), [name], "{code}");
        }
        let told = [
            "fn a() { match news.try_recv() { Ok(one) => hear(one), Err(TryRecvError::Empty) => {}, Err(TryRecvError::Disconnected) => end() } }",
            "fn a() { let heard = news.recv_timeout(left); if heard == Err(mpsc::RecvTimeoutError::Timeout) { late(); } }",
            "fn a() { while let Ok(one) = asked.recv() { hear(one); } }",
            "fn a() -> Result<u8, Lost> { news.recv().unwrap_or_else(|_| Err(Lost)) }",
            "fn a() { let first = news.recv(); first.map_err(|_| Lost) }",
            // Само имя ещё не чтение.
            "fn recv_timeout(&self) {} fn a() { try_recv(); }",
        ];
        for code in told {
            assert_eq!(found_in(code), [""; 0], "{code}");
        }
    }
}
