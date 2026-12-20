//! Жанры: код из книги -> раздел библиотеки.

use crate::lang::t;
use crate::{guess, names};
use std::sync::RwLock;

/// Точные коды, проверяются первыми.
const EXACT: &[(&str, &str)] = &[
    ("thriller", "Детективы и триллеры"),
    ("adventure", "Приключения"),
    ("poetry", "Поэзия и драматургия"),
    ("dramaturgy", "Поэзия и драматургия"),
    ("humor", "Юмор"),
    ("science", "Наука и образование"),
    ("nonfiction", "Документальная литература"),
    ("children", "Детская литература"),
    ("military", "Военное дело"),
    ("military_history", "Военное дело"),
    ("military_weapon", "Военное дело"),
    ("prose_military", "Проза"),
    ("sf_horror", "Ужасы и мистика"),
    ("det_horror", "Ужасы и мистика"),
    ("love_sf", "Любовные романы"),
    ("love_detective", "Любовные романы"),
    ("child_sf", "Детская литература"),
    ("child_det", "Детская литература"),
    ("economics", "Бизнес и экономика"),
    ("psy_generic", "Наука и образование"),
    ("foreign_prose", "Проза"),
    ("fanfiction", "Фанфики"),
    ("detective", "Детективы и триллеры"),
    ("thriller_mystery", "Детективы и триллеры"),
    ("reference", "Справочная литература"),
    ("computers", "Компьютеры и интернет"),
    ("popular_business", "Бизнес и экономика"),
    ("management", "Бизнес и экономика"),
    ("romance_fantasy", "Любовные романы"),
    ("literature_history", "Наука и образование"),
    ("architecture", "Искусство"),
    ("современная проза", "Проза"),
    ("periodic", "Периодика"),
    ("newspapers", "Периодика"),
    ("sport", "Спорт"),
    // так назывались бы свои жанры, созданные в прежней версии
    ("периодика", "Периодика"),
    ("спорт", "Спорт"),
    // так программа помечает книгу, для которой вы сами выбрали «18+»
    ("adult_18plus", "18+"),
];

/// Начало кода: «sf» подходит и к «sf», и к «sf_fantasy».
const PREFIX: &[(&str, &str)] = &[
    ("sf", "Фантастика"),
    ("fantasy", "Фантастика"),
    ("det", "Детективы и триллеры"),
    ("prose", "Проза"),
    ("love", "Любовные романы"),
    ("adv", "Приключения"),
    ("child", "Детская литература"),
    ("poetry", "Поэзия и драматургия"),
    ("dramaturgy", "Поэзия и драматургия"),
    ("antique", "Старинная литература"),
    ("sci", "Наука и образование"),
    ("psy", "Наука и образование"),
    ("nonf", "Документальная литература"),
    ("religion", "Религия и эзотерика"),
    ("humor", "Юмор"),
    ("comp", "Компьютеры и интернет"),
    ("ref", "Справочная литература"),
    ("home", "Дом и семья"),
    ("family", "Дом и семья"),
    ("biz", "Бизнес и экономика"),
    ("org", "Бизнес и экономика"),
    ("job", "Бизнес и экономика"),
    ("banking", "Бизнес и экономика"),
    ("stock", "Бизнес и экономика"),
    ("global", "Бизнес и экономика"),
    ("marketing", "Бизнес и экономика"),
    ("trade", "Бизнес и экономика"),
    ("real_estate", "Бизнес и экономика"),
    ("accounting", "Бизнес и экономика"),
    ("popadan", "Фантастика"),
    ("military", "Военное дело"),
    ("foreign", "Проза"),
    ("design", "Искусство"),
    ("art", "Искусство"),
    ("cine", "Искусство"),
    ("music", "Искусство"),
    ("theatre", "Искусство"),
    ("visual", "Искусство"),
];

pub const NO_GENRE: &str = "Без жанра";
pub const OTHER_GENRE: &str = "Прочее";

/// Раздел по первому распознанному жанру книги.
pub fn group(codes: &[String]) -> &'static str {
    if codes.iter().all(|c| c.trim().is_empty()) {
        return NO_GENRE;
    }
    // сначала знакомые жанры, и только если их нет — догадка по словам
    codes.iter().find_map(|c| known(c)).or_else(|| guess::section(codes, known)).unwrap_or(OTHER_GENRE)
}

/// Раздел для жанра, который программа знает точно.
pub fn known(code: &str) -> Option<&'static str> {
    let c = code.trim().to_lowercase();
    // жанр, который создали вы, записан в книге своим названием
    if let Some(g) = own().into_iter().find(|g| g.to_lowercase() == c) {
        return Some(g);
    }
    let fits = |p: &str| c.strip_prefix(p).is_some_and(|rest| rest.is_empty() || rest.starts_with('_'));
    let exact = EXACT.iter().find(|(k, _)| *k == c);
    exact.or_else(|| PREFIX.iter().find(|(p, _)| fits(p))).map(|(_, g)| *g)
}

/// Какой код вписать в книгу, если для неё выбрали этот раздел.
const CODES: &[(&str, &str)] = &[
    ("18+", "adult_18plus"),
    ("Бизнес и экономика", "economics"),
    ("Военное дело", "military"),
    ("Детективы и триллеры", "detective"),
    ("Детская литература", "children"),
    ("Документальная литература", "nonfiction"),
    ("Дом и семья", "home"),
    ("Искусство", "design"),
    ("Компьютеры и интернет", "computers"),
    ("Любовные романы", "love"),
    ("Наука и образование", "science"),
    ("Периодика", "periodic"),
    ("Поэзия и драматургия", "poetry"),
    ("Приключения", "adventure"),
    ("Проза", "prose"),
    ("Религия и эзотерика", "religion"),
    ("Спорт", "sport"),
    ("Справочная литература", "reference"),
    ("Старинная литература", "antique"),
    ("Ужасы и мистика", "sf_horror"),
    ("Фантастика", "sf"),
    ("Фанфики", "fanfiction"),
    ("Юмор", "humor"),
];

/// Код для записи в книгу. У своего жанра это его название, буквы записаны номерами: так оно не зависит от кодировки книги.
pub fn code(section: &str) -> Option<String> {
    if let Some((_, c)) = CODES.iter().find(|(s, _)| *s == section) {
        return Some(c.to_string());
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || c == ' ';
    let letter = |c: char| if plain(c) { c.to_string() } else { format!("&#{};", c as u32) };
    own().contains(&section).then(|| section.chars().map(letter).collect())
}

/// Жанры, которые создали вы: папки библиотеки, которых нет среди готовых разделов.
static OWN: RwLock<Vec<&'static str>> = RwLock::new(Vec::new());

fn own() -> Vec<&'static str> {
    OWN.read().map(|v| v.clone()).unwrap_or_default()
}

fn is_special(name: &str) -> bool {
    [NO_GENRE, OTHER_GENRE, names::FOREIGN, names::CHECK, names::NO_DESCRIPTION].iter().any(|s| s.to_lowercase() == name.to_lowercase())
}

/// Запоминает свои жанры открытой библиотеки.
pub fn set_own<'a>(sections: impl Iterator<Item = &'a str>) {
    let known = own();
    let list = sections
        .filter(|s| !s.starts_with(['_', '.']) && !is_special(s) && !ready().contains(s))
        // названий единицы, и нужны они до конца работы
        .map(|s| known.iter().find(|k| **k == s).copied().unwrap_or_else(|| Box::leak(s.to_string().into_boxed_str())))
        .collect();
    if let Ok(mut v) = OWN.write() {
        *v = list;
    }
}

/// Жанр по названию, которое ввели: готовый, свой или новый.
pub fn find_or_new(name: &str) -> Result<&'static str, &'static str> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let low = name.to_lowercase();
    if let Some(s) = all().into_iter().find(|s| s.to_lowercase() == low || shown(s).to_lowercase() == low) {
        return Ok(s);
    }
    if is_special(&name) {
        return Err(t("так называется особый раздел, выберите другое название", "this is the name of a special section, choose another one"));
    }
    if name.starts_with(['_', '.']) || !name.contains(char::is_alphanumeric) || names::safe_name(&name, 40) != name {
        return Err(t("такое название не подойдёт для папки: до 40 знаков, без \\ / : * ? \" < > |", "this name cannot be a folder: up to 40 characters, without \\ / : * ? \" < > |"));
    }
    let name: &'static str = Box::leak(name.into_boxed_str());
    if let Ok(mut v) = OWN.write() {
        v.push(name);
    }
    Ok(name)
}

/// Готовые и свои жанры по алфавиту.
pub fn all() -> Vec<&'static str> {
    let mut v = ready();
    v.extend(own());
    v.sort();
    v
}

/// Готовые жанры по алфавиту, без повторов.
pub fn ready() -> Vec<&'static str> {
    let mut v: Vec<_> = EXACT.iter().chain(PREFIX).map(|(_, g)| *g).collect();
    v.sort();
    v.dedup();
    v
}

/// Названия разделов на английском. Папки в библиотеке всегда называются по-русски.
const ENGLISH: &[(&str, &str)] = &[
    ("18+", "18+"),
    ("Бизнес и экономика", "Business and economics"),
    ("Военное дело", "Military"),
    ("Детективы и триллеры", "Crime and thrillers"),
    ("Детская литература", "Children's books"),
    ("Документальная литература", "Nonfiction"),
    ("Дом и семья", "Home and family"),
    ("Искусство", "Art"),
    ("Компьютеры и интернет", "Computers and internet"),
    ("Любовные романы", "Romance"),
    ("Наука и образование", "Science and education"),
    ("Периодика", "Periodicals"),
    ("Поэзия и драматургия", "Poetry and drama"),
    ("Приключения", "Adventure"),
    ("Проза", "General fiction"),
    ("Религия и эзотерика", "Religion and esoterica"),
    ("Спорт", "Sports"),
    ("Справочная литература", "Reference"),
    ("Старинная литература", "Old literature"),
    ("Ужасы и мистика", "Horror and supernatural"),
    ("Фантастика", "Science fiction and fantasy"),
    ("Фанфики", "Fan fiction"),
    ("Юмор", "Humor"),
    ("Без жанра", "No genre"),
    ("Прочее", "Other"),
    ("Иностранные", "Foreign"),
    ("Проверить", "To check"),
    ("_Без описания", "No description"),
];

/// Название раздела для показа на выбранном языке.
pub fn shown(section: &str) -> &str {
    let found = ENGLISH.iter().find(|(ru, _)| *ru == section && crate::lang::english());
    found.map_or(section, |(_, en)| en)
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_genre_has_a_code() {
        for s in super::ready() {
            assert_eq!(super::group(&[super::code(s).unwrap()]), s);
        }
    }

    #[test]
    fn every_section_has_english_name() {
        for s in crate::names::all_sections() {
            assert!(super::ENGLISH.iter().any(|(ru, _)| *ru == s), "{s}");
        }
    }
}
