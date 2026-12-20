//! Жанры: код из книги -> раздел библиотеки.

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
    for code in codes {
        let c = code.trim().to_lowercase();
        if let Some((_, g)) = EXACT.iter().find(|(k, _)| *k == c) {
            return g;
        }
        let fits = |p: &str| c.strip_prefix(p).is_some_and(|rest| rest.is_empty() || rest.starts_with('_'));
        if let Some((_, g)) = PREFIX.iter().find(|(p, _)| fits(p)) {
            return g;
        }
    }
    OTHER_GENRE
}

/// Какой код вписать в книгу, если для неё выбрали этот раздел.
const CODES: &[(&str, &str)] = &[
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
    ("Поэзия и драматургия", "poetry"),
    ("Приключения", "adventure"),
    ("Проза", "prose"),
    ("Религия и эзотерика", "religion"),
    ("Справочная литература", "reference"),
    ("Старинная литература", "antique"),
    ("Ужасы и мистика", "sf_horror"),
    ("Фантастика", "sf"),
    ("Фанфики", "fanfiction"),
    ("Юмор", "humor"),
];

pub fn code(section: &str) -> Option<&'static str> {
    CODES.iter().find(|(s, _)| *s == section).map(|(_, c)| *c)
}

/// Все жанры по алфавиту, без повторов.
pub fn all() -> Vec<&'static str> {
    let mut v: Vec<_> = EXACT.iter().chain(PREFIX).map(|(_, g)| *g).collect();
    v.sort();
    v.dedup();
    v
}

/// Названия разделов на английском. Папки в библиотеке всегда называются по-русски.
const ENGLISH: &[(&str, &str)] = &[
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
    ("Поэзия и драматургия", "Poetry and drama"),
    ("Приключения", "Adventure"),
    ("Проза", "General fiction"),
    ("Религия и эзотерика", "Religion and esoterica"),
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
        for s in super::all() {
            assert_eq!(super::group(&[super::code(s).unwrap_or(s).to_string()]), s);
        }
    }

    #[test]
    fn every_section_has_english_name() {
        for s in crate::names::all_sections() {
            assert!(super::ENGLISH.iter().any(|(ru, _)| *ru == s), "{s}");
        }
    }
}
