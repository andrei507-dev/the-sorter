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

/// Большие разделы делятся на жанры поуже. Книга попадает в узкий жанр по первой подходящей отметке.
/// «*» в начале или конце значит «что угодно»: «*fantasy*» подходит к «love_fantasy» и «fantasy_fight».
const NARROW: &[(&str, &str, &[&str])] = &[
    ("Фантастика", "ЛитРПГ", &["*litrpg*", "*realrpg*", "lit_rpg", "литрпг"]),
    ("Фантастика", "Попаданцы и альтернативная история", &["popadan*", "popadantsy*", "sf_history*", "sf-history*", "alternative_history", "alt_history", "попаданцы"]),
    ("Фантастика", "Фэнтези", &["*fantasy*", "sf_heroic", "sf_epic", "magician_book", "boyar_anime", "dragon*", "vampire_book", "фэнтези"]),
    ("Фантастика", "Космическая фантастика", &["sf_space*", "space_opera", "sf_spaceopera"]),
    ("Фантастика", "Боевая фантастика", &["sf_action*", "sf-action*", "sf_war", "боевая фантастика"]),
    ("Проза", "Классическая проза", &["prose_rus_classic", "prose_classic", "prose_su_classics", "literature_18", "literature_19", "literature_20", "foreign_classic"]),
    ("Проза", "Историческая проза", &["prose_history", "historical_prose"]),
    ("Наука и образование", "Психология и саморазвитие", &["sci_psychology", "psy_*", "foreign_psychology", "religion_self"]),
    ("Наука и образование", "Философия и мудрость", &["sci_philosophy", "philosophy"]),
    ("Наука и образование", "Биографии и мемуары", &["nonf_biography", "biography", "memoirs"]),
    ("Наука и образование", "История", &["sci_history", "history"]),
    ("Документальная литература", "Биографии и мемуары", &["nonf_biography", "biography", "memoirs"]),
    ("Документальная литература", "История", &["sci_history", "history"]),
];

fn fits_pattern(code: &str, p: &str) -> bool {
    match (p.strip_prefix('*'), p.strip_suffix('*')) {
        (Some(mid), Some(_)) => code.contains(mid.trim_end_matches('*')),
        (Some(end), None) => code.ends_with(end),
        (None, Some(start)) => code.starts_with(start),
        _ => code == p,
    }
}

/// Узкий жанр внутри большого раздела по первой подходящей отметке книги.
fn narrow(section: &str, codes: &[String]) -> Option<&'static str> {
    codes.iter().find_map(|c| {
        let c = c.trim().to_lowercase();
        NARROW.iter().find(|(wide, n, codes)| *wide == section && (n.to_lowercase() == c || codes.iter().any(|p| fits_pattern(&c, p)))).map(|(_, n, _)| *n)
    })
}

/// Узкие жанры большого раздела. Пусто — раздел не делится.
pub fn narrower(section: &str) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = NARROW.iter().filter(|(wide, _, _)| *wide == section).map(|(_, n, _)| *n).collect();
    v.dedup();
    v
}

/// Отметка ведёт в узкий жанр этого раздела: при выборе самого раздела её надо убрать.
pub fn leads_narrower(section: &str, code: &str) -> bool {
    narrow(section, std::slice::from_ref(&code.to_string())).is_some()
}

pub const NO_GENRE: &str = "Без жанра";
pub const OTHER_GENRE: &str = "Прочее";

/// Раздел по первому распознанному жанру книги.
pub fn group(codes: &[String]) -> &'static str {
    if codes.iter().all(|c| c.trim().is_empty()) {
        return NO_GENRE;
    }
    // одинокий «antique» вписывают конвертеры, когда жанр не выбран: о книге он ничего не говорит
    let lone = |c: &String| c.trim().eq_ignore_ascii_case("antique");
    if codes.iter().all(|c| c.trim().is_empty() || lone(c)) {
        return OTHER_GENRE;
    }
    let kept: Vec<String> = codes.iter().filter(|c| !lone(c)).cloned().collect();
    let codes = kept.as_slice();
    // сначала знакомые жанры, и только если их нет — догадка по словам
    let wide = codes.iter().find_map(|c| known(c)).or_else(|| guess::section(codes, known)).unwrap_or(OTHER_GENRE);
    narrow(wide, codes).unwrap_or(wide)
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
    let found = exact.or_else(|| PREFIX.iter().find(|(p, _)| fits(p))).map(|(_, g)| *g);
    // название узкого жанра, вписанное в книгу, ведёт в его большой раздел. Прочие отметки узких жанров
    // здесь не считаются, чтобы книги не уходили из своих разделов: их узнаёт догадка по словам
    found.or_else(|| NARROW.iter().find(|(_, n, _)| n.to_lowercase() == c).map(|(wide, _, _)| *wide))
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
    ("Старинная литература", "antique_ant"),
    ("Ужасы и мистика", "sf_horror"),
    ("Фантастика", "sf"),
    ("Фанфики", "fanfiction"),
    ("Юмор", "humor"),
    ("ЛитРПГ", "litrpg"),
    ("Попаданцы и альтернативная история", "popadanec"),
    ("Фэнтези", "sf_fantasy"),
    ("Космическая фантастика", "sf_space"),
    ("Боевая фантастика", "sf_action"),
    ("Классическая проза", "prose_classic"),
    ("Историческая проза", "prose_history"),
    ("Психология и саморазвитие", "sci_psychology"),
    ("Философия и мудрость", "sci_philosophy"),
    ("Биографии и мемуары", "nonf_biography"),
    ("История", "sci_history"),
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
    [NO_GENRE, OTHER_GENRE, names::FOREIGN, names::CHECK, names::NO_DESCRIPTION, names::BAD_ENCODING].iter().any(|s| s.to_lowercase() == name.to_lowercase())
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
    let mut v: Vec<_> = EXACT.iter().chain(PREFIX).map(|(_, g)| *g).chain(NARROW.iter().map(|(_, n, _)| *n)).collect();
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
    ("ЛитРПГ", "LitRPG"),
    ("Попаданцы и альтернативная история", "Isekai and alternate history"),
    ("Фэнтези", "Fantasy"),
    ("Космическая фантастика", "Space fiction"),
    ("Боевая фантастика", "Military science fiction"),
    ("Классическая проза", "Classic fiction"),
    ("Историческая проза", "Historical fiction"),
    ("Психология и саморазвитие", "Psychology and self-help"),
    ("Философия и мудрость", "Philosophy and wisdom"),
    ("Биографии и мемуары", "Biographies and memoirs"),
    ("История", "History"),
    ("Без жанра", "No genre"),
    ("Прочее", "Other"),
    ("Иностранные", "Foreign"),
    ("Проверить", "To check"),
    ("_Без описания", "No description"),
    ("_Кодировка не распознана", "Encoding not recognized"),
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
    fn narrow_genres() {
        let g = |codes: &[&str]| super::group(&codes.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(g(&["sf", "sf_fantasy"]), "Фэнтези");
        assert_eq!(g(&["sf_action", "popadanec"]), "Боевая фантастика"); // по первой подходящей
        assert_eq!(g(&["popadanec"]), "Попаданцы и альтернативная история");
        assert_eq!(g(&["litrpg"]), "ЛитРПГ");
        assert_eq!(g(&["love_sf", "sf_fantasy"]), "Любовные романы"); // из большого раздела другого рода не уходит
        assert_eq!(g(&["sf_social"]), "Фантастика");
        assert_eq!(g(&["prose_contemporary", "prose_history"]), "Историческая проза");
        assert_eq!(g(&["nonf_publicism", "nonf_biography"]), "Биографии и мемуары");
        assert_eq!(g(&["Фэнтези"]), "Фэнтези");
        assert_eq!(g(&["antique"]), "Прочее");
        assert_eq!(g(&["antique", "sf"]), "Фантастика");
        assert_eq!(g(&["antique_myths"]), "Старинная литература");
        assert!(super::leads_narrower("Фантастика", "sf_heroic") && !super::leads_narrower("Фантастика", "sf"));
    }

    #[test]
    fn every_section_has_english_name() {
        for s in crate::names::all_sections() {
            assert!(super::ENGLISH.iter().any(|(ru, _)| *ru == s), "{s}");
        }
    }
}
