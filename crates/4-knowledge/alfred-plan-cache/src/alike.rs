//! Похожие просьбы: какие выученные способы показать мозгу.
//!
//! Сама книга отвечает только на ту же фразу ([`SkillBook::lookup`](crate::SkillBook::lookup)):
//! похожая бывает другим делом («включи» и «выключи»), и решать за хозяина она не вправе. Но об
//! одном и том же просят разными словами, и без этого файла Альфред каждый раз начинал с нуля. Из
//! 512 просьб другими словами книга узнавала 12, а верный способ стоит среди пяти ближайших почти
//! всегда. Поэтому книга лишь подаёт пятёрку, а выбирает и подставляет своё мозг.
//!
//! Близость это общие кусочки слов по 3-5 букв: так переживаются падежи, приставки и описки.
//! Редкий кусочек весит больше частого («громк» против «сдел»). Модель для этого не нужна: счёт
//! идёт на месте, между просьбами память не занята.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};

/// Кусочки такой длины.
const PIECES: std::ops::RangeInclusive<usize> = 3..=5;
/// Ниже этого общее случайно: «открой» есть в половине просьб.
const FLOOR: f32 = 0.12;

/// Сколько раз какой кусочек встретился во фразе.
type Pieces = HashMap<u64, f32, Quick>;

/// Кусочки уже перемешаны при подсчёте, второй раз считать хеш незачем.
#[derive(Debug, Clone, Copy, Default)]
struct Quick;

impl BuildHasher for Quick {
    type Hasher = Ready;

    fn build_hasher(&self) -> Ready {
        Ready(0)
    }
}

#[derive(Debug)]
struct Ready(u64);

impl Hasher for Ready {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = mix(self.0, u32::from(*b));
        }
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

const fn mix(hash: u64, piece: u32) -> u64 {
    // FNV-1a с последним перемешиванием: старшие биты нужны таблице.
    let h = (hash ^ piece as u64).wrapping_mul(0x0100_0000_01b3);
    h ^ (h >> 29)
}

/// Кусочки фразы. Границы слова тоже буквы: « вкл» и «выкл» разные.
fn pieces(phrase: &str) -> Pieces {
    let mut out = Pieces::default();
    let mut word: Vec<char> = Vec::new();
    for raw in phrase.split(|c: char| !c.is_alphanumeric()) {
        if raw.is_empty() {
            continue;
        }
        word.clear();
        word.push(' ');
        let low = raw.chars().flat_map(char::to_lowercase);
        word.extend(low.map(|c| if c == 'ё' { 'е' } else { c }));
        word.push(' ');
        for n in PIECES {
            for part in word.windows(n.min(word.len())) {
                let hash = part.iter().fold(n as u64, |h, c| mix(h, u32::from(*c)));
                *out.entry(hash).or_default() += 1.0;
            }
        }
    }
    out
}

/// Номера фраз, похожих на `wish`, ближайшие первыми.
pub(crate) fn nearest(wish: &str, phrases: &[&str]) -> Vec<usize> {
    let asked = pieces(wish);
    if asked.is_empty() {
        return Vec::new();
    }
    let known: Vec<Pieces> = phrases.iter().map(|p| pieces(p)).collect();
    let mut seen_in: HashMap<u64, u16, Quick> = HashMap::default();
    for p in &known {
        for piece in p.keys() {
            *seen_in.entry(*piece).or_default() += 1;
        }
    }
    let all = f32::from(u16::try_from(known.len()).unwrap_or(u16::MAX));
    let weight = |piece: &u64, times: f32| {
        let seen = seen_in.get(piece).copied().unwrap_or(0);
        let rare = ((1.0 + all) / (1.0 + f32::from(seen))).ln() + 1.0;
        (1.0 + times.ln()) * rare
    };
    let length = |p: &Pieces| {
        let sum: f32 = p.iter().map(|(k, n)| weight(k, *n).powi(2)).sum();
        sum.sqrt().max(f32::MIN_POSITIVE)
    };
    let own = length(&asked);
    let mut scored: Vec<(f32, usize)> = known
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let common: f32 = asked
                .iter()
                .filter_map(|(k, n)| Some(weight(k, *n) * weight(k, *p.get(k)?)))
                .sum();
            (common / own / length(p), i)
        })
        .filter(|(score, _)| *score >= FLOOR)
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::nearest;

    #[test]
    fn other_words_for_the_same_deed_are_near() {
        let known = [
            "сделай потише на 10",
            "открой блокнот на втором экране",
            "отсортируй таблицу по сумме",
            "сделай фон слайдов тёмным",
        ];
        for (wish, want) in [
            ("звук потише пожалуйста", 0),
            ("блокнотик на второй экран выведи", 1),
            ("пересортируй таблицу по суммам", 2),
            ("фон у слайда темный нужен", 3),
        ] {
            assert_eq!(nearest(wish, &known).first(), Some(&want), "{wish}");
        }
    }

    #[test]
    fn a_strange_wish_and_an_empty_book_give_nothing() {
        let none = Vec::<usize>::new();
        assert_eq!(
            nearest("какая завтра погода", &["отсортируй таблицу"]),
            none
        );
        assert_eq!(nearest("любое", &[]), none);
        assert_eq!(nearest("  ", &["любое"]), none);
    }
}
