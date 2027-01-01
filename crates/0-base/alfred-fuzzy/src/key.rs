//! Фонетический ключ слова: всё, что звучит похоже, сводится к одной записи.

/// Предел длины слова в символах: хвост длиннее отбрасывается (команды короткие).
const MAX_CHARS: usize = 48;

/// Буфер символов фиксированного размера на стеке: переполнение молча обрезает хвост.
struct Buf {
    a: [char; MAX_CHARS * 2],
    n: usize,
}

impl Buf {
    fn push(&mut self, c: char) {
        if let Some(slot) = self.a.get_mut(self.n) {
            *slot = c;
            self.n += 1;
        }
    }

    fn push_str(&mut self, s: &str) {
        for c in s.chars() {
            self.push(c);
        }
    }
}

const fn is_latin_vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
}

/// Переводит латиницу в кириллицу по звучанию: одна буква или диграф за шаг.
/// Возвращает, сколько символов источника съедено.
fn latin_step(src: &[char], i: usize, out: &mut Buf) -> usize {
    let c = src[i];
    let next = src.get(i + 1).copied().unwrap_or('\0');
    let two = |s: &str, out: &mut Buf| {
        out.push_str(s);
        2
    };
    match (c, next) {
        ('c', 'h') => {
            // «chrome» звучит «хром», а «check» - «чек».
            if src.get(i + 2) == Some(&'r') {
                two("х", out)
            } else {
                two("ч", out)
            }
        }
        ('s', 'h') => two("ш", out),
        ('z', 'h') => two("ж", out),
        ('p', 'h') => two("ф", out),
        ('t', 'h') => two("т", out),
        ('o', 'o') => two("у", out),
        ('e', 'e') => two("и", out),
        ('c', 'k') => two("к", out),
        ('q', 'u') => two("кв", out),
        _ => {
            let s = match c {
                'a' => "а",
                'b' => "б",
                'c' if matches!(next, 'e' | 'i' | 'y') => "с",
                'c' | 'k' | 'q' => "к",
                'd' => "д",
                'e' => "е",
                'f' => "ф",
                'g' => "г",
                'h' => "х",
                'i' | 'y' => "и",
                'j' => "ж",
                'l' => "л",
                'm' => "м",
                'n' => "н",
                'o' => "о",
                'p' => "п",
                'r' => "р",
                's' => "с",
                't' => "т",
                'u' => "у",
                'v' | 'w' => "в",
                'x' => "кс",
                'z' => "з",
                _ => "",
            };
            out.push_str(s);
            1
        }
    }
}

/// Сворачивает кириллическую букву: `Some(символ)` или `None`, если букву надо выбросить.
const fn fold(c: char) -> Option<char> {
    Some(match c {
        'ь' | 'ъ' => return None,
        'ё' | 'е' | 'я' | 'и' | 'й' | 'ы' | 'э' => 'и',
        'о' | 'а' => 'а',
        'ю' | 'у' => 'у',
        'б' | 'п' => 'п',
        'в' | 'ф' => 'ф',
        'г' | 'к' | 'х' => 'к',
        'д' | 'т' => 'т',
        'ж' | 'ш' | 'щ' | 'ч' => 'ш',
        'з' | 'с' | 'ц' => 'с',
        other => other,
    })
}

/// Дописывает в `out` фонетический ключ слова (буфер заранее очищает вызывающий).
///
/// Правила: латиница сначала читается по-русски; `ё→е`, `й→и`, `ь`/`ъ` выпадают;
/// безударные гласные сводятся (`о→а`, `е/я/э/ы→и`, `ю→у`); звонкие и глухие,
/// а также `г/к/х`, `ж/ш/щ/ч`, `з/с/ц` сливаются; удвоенные буквы схлопываются (цифры нет), `тс→с`.
/// Память не выделяется, кроме роста `out`.
pub fn phonetic_key(word: &str, out: &mut String) {
    let mut src = ['\0'; MAX_CHARS];
    let mut n = 0;
    let mut latin = false;
    for c in word.chars().flat_map(char::to_lowercase) {
        if n == MAX_CHARS {
            break;
        }
        latin |= c.is_ascii_alphabetic();
        src[n] = c;
        n += 1;
    }
    // Немая конечная «e» в латинских словах: chrome, google.
    if latin && n > 3 && src[n - 1] == 'e' && !is_latin_vowel(src[n - 2]) {
        n -= 1;
    }
    let src = &src[..n];
    let mut t = Buf {
        a: ['\0'; MAX_CHARS * 2],
        n: 0,
    };
    let mut i = 0;
    while i < src.len() {
        let c = src[i];
        if c.is_ascii_alphabetic() {
            i += latin_step(src, i, &mut t);
        } else {
            t.push(c);
            i += 1;
        }
    }
    let mut last = '\0';
    for &c in &t.a[..t.n] {
        if !(c.is_alphanumeric()) {
            continue;
        }
        let Some(f) = fold(c) else { continue };
        // «1000» и «10» это разные числа, а не удвоенная буква.
        if f == last && !f.is_ascii_digit() {
            continue;
        }
        if f == 'с' && last == 'т' {
            // «тс/тьс» произносится как «ц»: «купаться» -> «купаца».
            out.pop();
        }
        out.push(f);
        last = f;
    }
}
