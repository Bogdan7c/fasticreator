//! Поиск плиток: по названию, разделу, меткам и пояснению, с опечатками и неполными словами.

/// Что известно о плитке.
#[derive(Debug, Clone, Default)]
pub struct Facts<'a> {
    pub name: &'a str,
    /// Раздел и метки.
    pub keywords: Vec<&'a str>,
    pub about: &'a str,
}

/// Чем больше число, тем точнее плитка отвечает запросу.
type Score = u32;

/// Слово целиком, его начало, часть внутри и слово с опечаткой.
struct Weights {
    whole: Score,
    start: Score,
    inside: Score,
    misspelt: Score,
}

const IN_NAME: Weights = Weights {
    whole: 100,
    start: 90,
    inside: 60,
    misspelt: 40,
};
const IN_KEYWORDS: Weights = Weights {
    whole: 70,
    start: 55,
    inside: 30,
    misspelt: 25,
};
/// В пояснении много случайных слов: опечатку и часть слова там не ищем.
const IN_ABOUT: Weights = Weights {
    whole: 20,
    start: 15,
    inside: 0,
    misspelt: 0,
};

/// `None` — какого-то слова запроса у плитки нет. Пустой запрос подходит всем.
pub fn relevance(query: &str, facts: &Facts<'_>) -> Option<Score> {
    let name = words(facts.name);
    let keywords: Vec<String> = facts.keywords.iter().copied().flat_map(words).collect();
    let about = words(facts.about);
    words(query)
        .iter()
        .map(|wanted| {
            let best = |words: &[String], weights| {
                let scores = words.iter().map(|word| likeness(wanted, word, weights));
                scores.max().unwrap_or(0)
            };
            let score = best(&name, &IN_NAME)
                .max(best(&keywords, &IN_KEYWORDS))
                .max(best(&about, &IN_ABOUT));
            (score > 0).then_some(score)
        })
        .sum()
}

fn words(text: &str) -> Vec<String> {
    let parts = text.split(|letter: char| !letter.is_alphanumeric());
    let parts = parts.filter(|part| !part.is_empty());
    parts.map(str::to_lowercase).collect()
}

fn likeness(wanted: &str, word: &str, weights: &Weights) -> Score {
    if word == wanted {
        weights.whole
    } else if word.starts_with(wanted) {
        weights.start
    } else if word.contains(wanted) {
        weights.inside
    } else if is_misspelt(wanted, word) {
        weights.misspelt
    } else {
        0
    }
}

/// Похожи ли слова с точностью до опечатки. В коротком слове любая буква меняет смысл.
fn is_misspelt(wanted: &str, word: &str) -> bool {
    let wanted: Vec<char> = wanted.chars().collect();
    let word: Vec<char> = word.chars().collect();
    let allowed = match wanted.len() {
        0..4 => return false,
        4..8 => 1,
        _ => 2,
    };
    // Слово могли ещё не дописать: сравниваем и с его началом такой же длины.
    let start = &word[..word.len().min(wanted.len())];
    mistakes(&wanted, &word) <= allowed || mistakes(&wanted, start) <= allowed
}

/// Сколько букв надо добавить, убрать, заменить или поменять местами с соседней.
fn mistakes(left: &[char], right: &[char]) -> usize {
    let mut older = vec![0; right.len() + 1];
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    for (row, letter) in left.iter().enumerate() {
        let mut current = vec![row + 1; right.len() + 1];
        for (column, other) in right.iter().enumerate() {
            let replaced = previous[column] + usize::from(letter != other);
            let mut fewest = replaced
                .min(previous[column + 1] + 1)
                .min(current[column] + 1);
            let is_swapped =
                row > 0 && column > 0 && *letter == right[column - 1] && left[row - 1] == *other;
            if is_swapped {
                fewest = fewest.min(older[column - 1] + 1);
            }
            current[column + 1] = fewest;
        }
        older = std::mem::replace(&mut previous, current);
    }
    previous[right.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blur() -> Facts<'static> {
        Facts {
            name: "Gaussian blur",
            keywords: vec!["Blur", "soft", "defocus"],
            about: "Blurs the picture evenly in all directions",
        }
    }

    #[test]
    fn an_effect_is_found_by_its_name_tags_meaning_and_with_a_typo() {
        for query in [
            "blur",
            "GAUSS",
            "defo",
            "directions",
            "gausian",
            "bulr",
            "soft blur",
            "",
        ] {
            assert!(relevance(query, &blur()).is_some(), "{query}");
        }
        for query in ["sharpen", "blur red", "bat", "xx"] {
            assert_eq!(relevance(query, &blur()), None, "{query}");
        }
    }

    #[test]
    fn the_name_matters_more_than_the_explanation() {
        let other = Facts {
            name: "Vignette",
            about: "Darkens the corners, like a blur of light",
            ..Facts::default()
        };
        assert!(relevance("blur", &blur()) > relevance("blur", &other));
        let tagged = Facts {
            name: "Soft light",
            keywords: vec!["blur"],
            about: "",
        };
        assert!(relevance("blur", &blur()) > relevance("blur", &tagged));
        assert!(relevance("blur", &tagged) > relevance("blur", &other));
    }
}
