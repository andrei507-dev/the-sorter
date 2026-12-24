//! Перевод книги в utf-8 перед тем, как положить её в библиотеку.
//! Меняются только сами буквы и слово encoding в первой строке, разметка остаётся как была.

use encoding_rs::{Encoding, UTF_16BE, UTF_16LE, UTF_8, WINDOWS_1251};
use regex::bytes::Regex;
use std::sync::LazyLock;

/// Что вышло с кодировкой книги.
#[derive(Debug, PartialEq)]
pub enum Recoded {
    /// Книга уже в utf-8, менять нечего.
    Already,
    /// Новые байты книги.
    Done(Vec<u8>),
    /// Кодировку надёжно узнать не удалось: книгу лучше не трогать.
    Unsure,
}

// (?-u): первая строка бывает в любой кодировке
static DECLARED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s-u)<\?xml\b[^>]*?\bencoding\s*=\s*["']([^"']*)["'][^>]*?\?>"#).expect("ошибка в образце"));

/// Место названия кодировки в первой строке книги.
fn declared(raw: &[u8]) -> Option<std::ops::Range<usize>> {
    DECLARED.captures(&raw[..raw.len().min(300)])?.get(1).map(|m| m.range())
}

/// Переводит книгу в utf-8. Если есть сомнения, что буквы прочлись верно, ничего не меняет:
/// записанную в файл ошибку потом уже не исправить.
pub fn recode(raw: &[u8]) -> Recoded {
    if let Some((enc, bom)) = Encoding::for_bom(raw).filter(|(e, _)| *e == UTF_16LE || *e == UTF_16BE) {
        return match enc.decode_without_bom_handling_and_without_replacement(&raw[bom..]) {
            Some(text) => Recoded::Done(relabel(text.as_bytes())),
            None => Recoded::Unsure,
        };
    }
    let label = declared(raw).map(|r| raw[r].trim_ascii());
    let named = label.and_then(Encoding::for_label);
    // Русский текст в старой кодировке не бывает правильным utf-8, поэтому проверка надёжнее записи в книге.
    // Исключение — кодировки, где буквы записаны обычными латинскими знаками.
    let seven_bit = named.is_some_and(|e| !e.is_ascii_compatible() && e != UTF_16LE && e != UTF_16BE);
    if !seven_bit && std::str::from_utf8(raw).is_ok() {
        let right = label.is_none() || label.is_some_and(|l| l.eq_ignore_ascii_case(b"utf-8"));
        return if right { Recoded::Already } else { Recoded::Done(relabel(raw)) };
    }
    // в книге указана старая кодировка — берём её; не указана или указана неверно — пробуем windows-1251
    let trusted = named.filter(|e| *e != UTF_8 && *e != UTF_16LE && *e != UTF_16BE);
    let enc = trusted.unwrap_or(WINDOWS_1251);
    // в windows-1251 нет знака с кодом 0x98: если он встретился, кодировка не та
    if enc == WINDOWS_1251 && raw.contains(&0x98) {
        return Recoded::Unsure;
    }
    let Some(text) = enc.decode_without_bom_handling_and_without_replacement(raw) else { return Recoded::Unsure };
    // обратный перевод должен дать те же самые байты: значит, ничего не потеряно
    let (back, _, lost) = enc.encode(&text);
    if lost || *back != *raw || !believable(&text, trusted.is_none()) {
        return Recoded::Unsure;
    }
    Recoded::Done(relabel(text.as_bytes()))
}

/// Вписывает utf-8 в первую строку. Если кодировка там не названа, это и так означает utf-8.
fn relabel(text: &[u8]) -> Vec<u8> {
    match declared(text) {
        Some(at) => [&text[..at.start], b"utf-8", &text[at.end..]].concat(),
        None => text.to_vec(),
    }
}

/// Похож ли текст на настоящий. У прочитанного не в той кодировке большие буквы стоят посреди слов
/// («рТЙЧЕФ», «РџСЂРёРІРµС‚») или вместо русских букв идут латинские со значками («Ïðèâåò»).
/// guessed: кодировку мы угадали сами, тогда текст обязан быть русским.
fn believable(text: &str, guessed: bool) -> bool {
    let (mut letters, mut cyrillic, mut accented, mut pairs, mut jumps) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let mut before: Option<char> = None;
    for c in text.chars() {
        let russian = ('\u{400}'..='\u{4FF}').contains(&c);
        letters += c.is_alphabetic() as usize;
        cyrillic += russian as usize;
        accented += (('\u{C0}'..='\u{FF}').contains(&c) && c.is_alphabetic()) as usize;
        if let (true, Some(b)) = (russian, before) {
            pairs += 1;
            jumps += (b.is_lowercase() && c.is_uppercase()) as usize;
        }
        before = russian.then_some(c);
    }
    // латинские буквы есть в разметке и картинках любой книги, поэтому сравниваем только нерусские со значками и русские
    let odd_letters = accented > 200 && accented > cyrillic && accented * 2 > plain_letters(text, letters);
    let mixed_case = jumps * 20 > pairs;
    !odd_letters && !mixed_case && (!guessed || cyrillic > accented)
}

/// Сколько букв в самом тексте, без разметки и картинок.
fn plain_letters(text: &str, all: usize) -> usize {
    let body = text.find("<binary").map_or(text, |i| &text[..i]);
    let count = crate::fb2::strip_tags(body, " ").chars().filter(|c| c.is_alphabetic()).count();
    count.min(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use encoding_rs::{IBM866, KOI8_R, WINDOWS_1252};

    const TEXT: &str = "<?xml version=\"1.0\" encoding=\"XXX\"?>\r\n<FictionBook><body><p>Привет, Мир — «ёлка» и Щука. МОСКВА</p></body><binary>QUJD</binary></FictionBook>";

    fn book(label: &str) -> String {
        TEXT.replace("XXX", label)
    }

    fn done(raw: &[u8]) -> String {
        match recode(raw) {
            Recoded::Done(new) => String::from_utf8(new).unwrap(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn old_encodings_become_utf8() {
        let raw = WINDOWS_1251.encode(&book("windows-1251")).0.into_owned();
        assert_eq!(done(&raw), book("utf-8"));
        for (enc, name) in [(KOI8_R, "koi8-r"), (IBM866, "cp866")] {
            // в этих кодировках нет тире и «ёлочек»
            let text = book(name).replace(['—', '«', '»'], "-");
            assert_eq!(done(&enc.encode(&text).0), book("utf-8").replace(['—', '«', '»'], "-"));
        }
    }

    #[test]
    fn second_time_changes_nothing() {
        let once = done(&WINDOWS_1251.encode(&book("windows-1251")).0);
        assert_eq!(recode(once.as_bytes()), Recoded::Already);
        assert_eq!(recode(book("UTF-8").as_bytes()), Recoded::Already);
        assert_eq!(recode("<FictionBook>Привет</FictionBook>".as_bytes()), Recoded::Already);
    }

    #[test]
    fn wrong_label_is_corrected() {
        // внутри utf-8, а написано windows-1251
        assert_eq!(done(book("windows-1251").as_bytes()), book("utf-8"));
        // внутри windows-1251, а написано utf-8 или неизвестно что
        for name in ["utf-8", "win-1251"] {
            assert_eq!(done(&WINDOWS_1251.encode(&book(name)).0), book("utf-8"));
        }
    }

    #[test]
    fn utf16_becomes_utf8() {
        let mut raw = vec![0xFF, 0xFE];
        raw.extend(book("utf-16").encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(done(&raw), book("utf-8"));
    }

    #[test]
    fn doubtful_books_stay() {
        // utf-8 с одним испорченным байтом: чтение как windows-1251 дало бы «РџСЂРёРІРµС‚»
        let mut broken = book("utf-8").replace('И', "и").into_bytes();
        let at = broken.len() - 60;
        broken.insert(at, 0xFF);
        assert_eq!(recode(&broken), Recoded::Unsure);
        // написано koi8-r, а внутри windows-1251
        assert_eq!(recode(&WINDOWS_1251.encode(&book("koi8-r")).0), Recoded::Unsure);
        // написано windows-1252, а внутри русский текст
        let long = book("windows-1252").replace("Щука", &"щука и лещ ".repeat(50));
        assert_eq!(recode(&WINDOWS_1251.encode(&long).0), Recoded::Unsure);
    }

    #[test]
    fn foreign_books_are_recoded_too() {
        let text = book("windows-1252").replace("Привет, Мир — «ёлка» и Щука. МОСКВА", &"Déjà vu à la française, élève. ".repeat(40));
        assert_eq!(done(&WINDOWS_1252.encode(&text).0), text.replace("windows-1252", "utf-8"));
    }
}
