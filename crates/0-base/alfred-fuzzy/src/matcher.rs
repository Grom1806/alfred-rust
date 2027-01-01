//! Расстояние Дамерау-Левенштейна (с соседней перестановкой) с повторно используемыми строками.

/// Считает похожесть ключей. Хранит рабочие строки матрицы, чтобы не выделять память на каждый вызов.
#[derive(Debug, Default)]
pub struct Matcher {
    rows: Vec<usize>,
    a: Vec<char>,
    b: Vec<char>,
}

/// Минимальная длина обрезанного слова, которому прощается «недосказанность».
const PREFIX_MIN: usize = 4;
/// Штраф за каждый лишний символ разницы длины ключей сверх одного.
const LENGTH_GAP_PENALTY: f32 = 0.05;

impl Matcher {
    /// Пустой счётчик.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Похожесть `0..=1`: `a` - услышанное, `b` - эталон. Если услышанное
    /// (от 4 символов) - начало эталона, оценка не ниже 0,75 («блок» для «блокнот»).
    pub fn similarity(&mut self, a_key: &str, b_key: &str) -> f32 {
        let mut a = std::mem::take(&mut self.a);
        let mut b = std::mem::take(&mut self.b);
        a.clear();
        a.extend(a_key.chars());
        b.clear();
        b.extend(b_key.chars());
        let s = self.score(&a, &b, 0.0);
        self.a = a;
        self.b = b;
        s
    }

    /// Строгая похожесть `0..=1` без поблажки «недосказанному началу»: годится там, где короткая
    /// фраза не должна совпадать с началом длинной (выученные навыки). Значения ниже `floor`
    /// возвращаются как 0 с ранним выходом, поэтому перебор тысяч эталонов остаётся дешёвым.
    pub fn similarity_at_least(&mut self, a_key: &str, b_key: &str, floor: f32) -> f32 {
        let mut a = std::mem::take(&mut self.a);
        let mut b = std::mem::take(&mut self.b);
        a.clear();
        a.extend(a_key.chars());
        b.clear();
        b.extend(b_key.chars());
        let s = self.strict(&a, &b, floor);
        self.a = a;
        self.b = b;
        s
    }

    pub(crate) fn strict(&mut self, a: &[char], b: &[char], floor: f32) -> f32 {
        let max = a.len().max(b.len());
        if max == 0 {
            return 1.0;
        }
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss
        )]
        let limit = ((1.0 - floor) * max as f32 + 1e-3) as usize;
        let d = self.distance(a, b, limit);
        if d > limit {
            return 0.0;
        }
        if other_number(a, b) {
            return 0.0;
        }
        #[allow(clippy::cast_precision_loss)]
        let s = 1.0 - d as f32 / max as f32;
        s
    }

    /// Оценка ключей-символов. Значения ниже `floor` возвращаются как 0
    /// без полного расчёта (ранний выход по границе расстояния).
    pub(crate) fn score(&mut self, heard: &[char], reference: &[char], floor: f32) -> f32 {
        let (la, lb) = (heard.len(), reference.len());
        let max = la.max(lb);
        if max == 0 {
            return 1.0;
        }
        if la >= PREFIX_MIN && la < lb && reference.starts_with(heard) {
            #[allow(clippy::cast_precision_loss)]
            let ratio = la as f32 / lb as f32;
            return 0.75 + 0.2 * ratio;
        }
        // Допустимое расстояние для оценки не ниже `floor` (+ запас на округление).
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss
        )]
        let limit = ((1.0 - floor) * max as f32 + 1e-3) as usize;
        let d = self.distance(heard, reference, limit);
        if d > limit {
            return 0.0;
        }
        #[allow(clippy::cast_precision_loss)]
        let s = 1.0 - d as f32 / max as f32;
        // Слух редко теряет или выдумывает сразу два звука: другая длина ключа на два и больше
        // («погода» и «блокнот») - случайное сходство, а не плохо расслышанное слово.
        // Началом эталона такой случай не бывает: он разобран выше.
        #[allow(clippy::cast_precision_loss)]
        let s = s - LENGTH_GAP_PENALTY * la.abs_diff(lb).saturating_sub(1) as f32;
        if s < floor || other_number(heard, reference) {
            0.0
        } else {
            s
        }
    }

    /// Расстояние с перестановкой соседних символов; при превышении `limit` возвращает `limit + 1`.
    fn distance(&mut self, a: &[char], b: &[char], limit: usize) -> usize {
        let (la, lb) = (a.len(), b.len());
        if la.abs_diff(lb) > limit {
            return limit + 1;
        }
        if la == 0 || lb == 0 {
            return la.max(lb);
        }
        let w = lb + 1;
        if self.rows.len() < 3 * w {
            self.rows.resize(3 * w, 0);
        }
        let rows = &mut self.rows;
        let (mut p2, mut p1, mut cur) = (0, w, 2 * w);
        for j in 0..=lb {
            rows[p1 + j] = j;
        }
        for i in 1..=la {
            rows[cur] = i;
            let mut row_min = i;
            for j in 1..=lb {
                let cost = usize::from(a[i - 1] != b[j - 1]);
                let mut v = (rows[p1 + j] + 1)
                    .min(rows[cur + j - 1] + 1)
                    .min(rows[p1 + j - 1] + cost);
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    v = v.min(rows[p2 + j - 2] + 1);
                }
                rows[cur + j] = v;
                row_min = row_min.min(v);
            }
            if row_min > limit {
                return limit + 1;
            }
            (p2, p1, cur) = (p1, cur, p2);
        }
        rows[p1 + lb]
    }
}

/// Другое число это другая вещь, а не описка: «бюджет 2024» и «бюджет 2025», «глава 12» и «глава 13».
fn other_number(a: &[char], b: &[char]) -> bool {
    fn digits(word: &[char]) -> impl Iterator<Item = &char> {
        word.iter().filter(|c| c.is_ascii_digit())
    }
    let (mut a, mut b) = (digits(a), digits(b));
    matches!((a.next(), b.next()), (Some(x), Some(y)) if x != y || !a.eq(b))
}
