//! Незнакомые жанры. Сайты записывают их кто как хочет: «litrpg», «ЛитРПГ», «popadantsy-vo-vremeni».
//! Здесь раздел подбирается по словам внутри такого жанра.

const FICTION: &str = "Фантастика";
const LOVE: &str = "Любовные романы";
const CRIME: &str = "Детективы и триллеры";
const PROSE: &str = "Проза";
const HORROR: &str = "Ужасы и мистика";
const ADVENTURE: &str = "Приключения";
const CHILDREN: &str = "Детская литература";
const HUMOR: &str = "Юмор";
const POETRY: &str = "Поэзия и драматургия";
const SCIENCE: &str = "Наука и образование";
const DOCUMENTARY: &str = "Документальная литература";
const BUSINESS: &str = "Бизнес и экономика";
const HOME: &str = "Дом и семья";
const RELIGION: &str = "Религия и эзотерика";
const COMPUTERS: &str = "Компьютеры и интернет";
const ART: &str = "Искусство";
const OLD: &str = "Старинная литература";
const REFERENCE: &str = "Справочная литература";
const WAR: &str = "Военное дело";
const FAN: &str = "Фанфики";
const PERIODICAL: &str = "Периодика";
const SPORT: &str = "Спорт";

/// Жанр целиком. Нужно там, где слова внутри него обманывают.
const WHOLE: &[(&str, &[&str])] = &[
    (PERIODICAL, &["газеты и журналы", "журналы", "газета", "smi"]),
    (FAN, &["au", "pov", "slash", "ангст", "angst", "comfort"]),
    (FICTION, &["sci fi", "nsf", "нф", "nauchnaya", "socialnaya", "kosmicheskaya", "geroicheskaya", "gorodskoe", "detective science fiction", "sr fantasy"]),
    (LOVE, &["sovremennyye", "korotkiye", "ostrosyuzhetnyye", "fantasy erotika", "romance", "love", "porn"]),
    (PROSE, &["romanticism", "магический реализм", "kontrkultura", "контркультура", "istorii iz zhizni", "истории из жизни", "knigi o voyne", "voennaia literatura", "literature war"]),
    (CRIME, &["ironicheskie", "knigi detektivy hard"]),
    (CHILDREN, &["literature fairy"]),
    (ADVENTURE, &["literature adv", "literature sea", "literature western", "travel notes", "travel polar", "travel"]),
    (POETRY, &["literature poetry", "literature drama", "epic poetry", "in verse", "limerick", "vers libre"]),
    (DOCUMENTARY, &["literature political", "people", "war", "война"]),
    (SCIENCE, &["kriminologiya", "kosmos i vselennaya", "istoriya ekonomiki", "geography book", "industries", "химия", "физиология", "математика", "professional law"]),
    (RELIGION, &["magiya koldovstvo", "тонкие тела", "чод", "тибет", "ezo"]),
    (BUSINESS, &["personal finance", "small business", "paper work", "internet marketing", "pr", "поиск работы", "подбор персонала"]),
    (HOME, &["seksualnyye rukovodstva", "auto regulations", "auto business", "pravilnoe pitanie", "массаж", "досуг", "medicina"]),
    (ART, &["арт", "tansy", "istoriya iskusstv"]),
    (OLD, &["epic", "epos", "эпос", "притчи", "proverbs"]),
    (WAR, &["histor military"]),
    (REFERENCE, &["aphorism quote", "aphorisms", "афоризмы", "travel europe", "travel africa", "geo guide", "geo guides", "ref guide"]),
    (HUMOR, &["entert humor"]),
];

/// Слова внутри жанра, по порядку: «любовное фэнтези» сначала про любовь, «детская фантастика» — детская.
const WORDS: &[(&str, &[&str])] = &[
    (FAN, &["фанфик", "fanfic", "даркфик", "флафф", "сонгфик", "драббл", "кроссовер", "crossover", "hurt", "slash fic", "соулмейт", ", au", "au, "]),
    (CHILDREN, &["detsk", "детск", "child", "skazk", "сказк", "fairy tale", "teen", "подростк", "podrostk"]),
    (
        LOVE,
        &[
            "любов", "любв", "lubov", "liubov", "lyubov", "love", "romance", "romantic", "romantik", "романтик", "романтич", "erotic", "erotik", "эротик", "эротич",
            "женский роман", "женский/", "властн", "измен", "развод", "босс и", "бывши", "общий ребенок", "героин", "нежн", "отбор невест", "фиктивный брак", "договорной брак",
            "омегаверс", "истинная пара", "первый раз", "очень откровенн", "очень эмоцион", "после развода", "встреча через время", "беремен", "свадьба",
        ],
    ),
    (HORROR, &["horror", "uzhas", "uzas", "ужас", "хоррор", "mistik", "mystic", "мистик", "gothic", "paranormal"]),
    (
        FICTION,
        &[
            "фэнтез", "фентез", "фэнтэз", "fentezi", "fantasy", "fantast", "фантаст", "popadan", "попадан", "litrpg", "litprg", "литрпг", "realrpg", "реалрпг", "boyar", "бояр",
            "wuxia", "уся (", "cyberpunk", "kiberpank", "киберпанк", "steampunk", "stimpank", "postap", "постап", "apocalyp", "dystopia", "back to ussr", "science fiction",
            "magic", "магич", "магия", "техномаг", "volshebn", "drakon", "dragon", "дракон", "vampir", "вампир", "оборотн", "kosmi", "космич", "альтернативн", "alternativ",
            "alt.hist", "мифическ",
        ],
    ),
    (CRIME, &["detectiv", "detektiv", "детектив", "thriller", "triller", "триллер", "policeysk", "spy ", "шпион", "boevik", "боевик", "kriminal", "criminal", "криминал", "mystery"]),
    (ADVENTURE, &["priklu", "prikly", "prikliu", "приключ", "adventure", "puteshest", "putesest", "путешеств", "вестерн", "western", "morskie"]),
    (HUMOR, &["yumor", "iumor", "umor", "юмор", "humor", "пароди", "стёб", "satir", "анекдот"]),
    (POETRY, &["poet", "poez", "поэз", "поэт", "стих", "stih", "verse", "lyric", "song", "poem", "dramaturg", "драматург"]),
    (SPORT, &["sport", "спорт"]),
    (RELIGION, &["ezoter", "эзотер", "esoter", "okkult", "оккульт", "astrolog", "астролог", "metafiz", "dukhovn", "buddh", "boddi", "буддизм", "ваджр", "pravosl", "православ", "religi", "религ", "chris "]),
    (BUSINESS, &["biznes", "бизнес", "business", "finans", "finance", "marketing", "ekonomi", "econom", "экономи", "delovai", "деловая", "upravlen", "управлен", "karera", "карьер", "nedvizh", "недвиж", "investic", "innovats", "privlecheniye kliy"]),
    (COMPUTERS, &["kompiuter", "kompjyut", "kompyut", "computer", "компьют", "internet", "интернет"]),
    (HOME, &["kulinar", "кулинар", "cooking", "семейн", "semya", "dom i sem", "health", "zdorov", "hobbi", "domashnie", "sdelay sam", "upbringing", "stroitel"]),
    (ART, &["iskusstv", "искусств", "kinemat", "cinema", "muzyk", "музык", "painting", "architect", "граффити", "стрит", "theatre", "театр"]),
    (DOCUMENTARY, &["biograf", "biograph", "биограф", "biogr", "публицист", "publici", "dokumental", "документ", "politi", "politolog", "nonfiction", "non fiction"]),
    (WAR, &["voennoe", "военное дело"]),
    (OLD, &["folk", "фолькл", "antich", "antique", "starinn", "старинн", "drevne", "mify", "мифы"]),
    (PROSE, &["historical fiction", "istoricheskaya lit", "исторический роман"]),
    (
        SCIENCE,
        &[
            "psikho", "psiho", "психолог", "psycholog", "sociolog", "sotsial", "nauch", "nauk", "naucn", "filosof", "философ", "філософ", "philosoph", "uchebn", "учебн", "образоват", "obrazovat", "pedagogy", "zoolog", "fauna",
            "science", "язык", "yazyk", "kultur", "культур", "biolog", "matemat", "istoriia", "история", "історія", "history", "astronomy", "engineer", "tekhnolog", "samorazv",
            "самосоверш", "личност", "lichnost", "effektivnost", "effectivnost", "vsemirnaya istoriya", "populyarnaya istoriya", "evoljuc", "literaturoved",
        ],
    ),
    (REFERENCE, &["putevod", "путевод", "guide", "spravoch", "справоч"]),
];

/// Общие слова. Они решают, только если у книги нет ничего точнее.
const GENERAL: &[(&str, &[&str])] = &[
    (POETRY, &["drama", "драма", "comedy", "комедия", "tragedy", "vaudeville", "screenplay", "scenarios"]),
    (CRIME, &["action", "экшен", "экшн"]),
    (
        PROSE,
        &[
            "proza", "проз", "prose", "contemporary", "sovremen", "современн", "literature ", "literary", "literatura", "novel", "roman", "роман", "story", "рассказ", "narrative", "sketch",
            "essay", "эссе", "fiction", "classic", "klassi", "классич", "sagas", "rusreal", "modern tale", "young adult", "istorich", "исторический", "lit rus", "19 vek", "20 vek", "molodezhnaya",
        ],
    ),
];

/// Слабее всего: так помечают и романы, и советы, поэтому смотрим на это последним.
const LAST: &[(&str, &[&str])] = &[(SCIENCE, &["psixolog", "razvitie lichnosti"]), (HOME, &["semeinye", "семейн"])];

/// «Popadantsy-vo_vremeni» -> «popadantsy vo vremeni».
pub fn plain(code: &str) -> String {
    let s: String = code.to_lowercase().chars().map(|c| if matches!(c, '-' | '_' | '(' | '–' | '—') { ' ' } else { c }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn by_words(table: &[(&'static str, &[&str])], code: &str) -> Option<&'static str> {
    table.iter().find(|(_, words)| words.iter().any(|w| code.contains(w))).map(|(s, _)| *s)
}

/// Раздел по незнакомым жанрам книги. known — раздел по готовым таблицам.
pub fn section(codes: &[String], known: impl Fn(&str) -> Option<&'static str>) -> Option<&'static str> {
    let codes: Vec<String> = codes.iter().map(|c| plain(c)).filter(|c| !c.is_empty()).collect();
    let whole = |c: &str| WHOLE.iter().find(|(_, names)| names.contains(&c)).map(|(s, _)| *s);
    let exact = |c: &String| whole(c).or_else(|| known(&c.replace(' ', "_"))).or_else(|| by_words(WORDS, c));
    let found: Vec<&'static str> = codes.iter().filter_map(exact).collect();
    // у фанфика рядом стоят «юмор» и «романтика», но он остаётся фанфиком
    found.iter().find(|s| **s == FAN).or(found.first()).copied()
        .or_else(|| codes.iter().find_map(|c| by_words(GENERAL, c)))
        .or_else(|| codes.iter().find_map(|c| by_words(LAST, c)))
}

#[cfg(test)]
mod tests {
    use crate::genres::group;

    #[test]
    fn unknown_genres_find_their_section() {
        let g = |s: &str| group(&s.split('|').map(String::from).collect::<Vec<_>>());
        for (codes, section) in [
            ("russian_contemporary", "Проза"),
            ("russian_contemporary|popadanec", "Попаданцы и альтернативная история"),
            ("novel|action|popadantsy-vo-vremeni", "Попаданцы и альтернативная история"),
            ("ЛитРПГ", "ЛитРПГ"),
            ("sci-fi", "Фантастика"),
            ("любовное фэнтези", "Любовные романы"),
            ("sovremennye-liubovnye-romany", "Любовные романы"),
            ("detskie-detektivy", "Детская литература"),
            ("психологический триллер", "Детективы и триллеры"),
            ("романтика|ангст|юмор|pov", "Фанфики"),
            ("юмор, au", "Фанфики"),
            ("periodic", "Периодика"),
            ("periodic|russian_contemporary", "Периодика"),
            ("sport", "Спорт"),
            ("psixologiia|sovremennaia-proza", "Проза"),
            ("drama|comedy", "Поэзия и драматургия"),
            ("other", "Прочее"),
            ("unrecognised|network_literature", "Прочее"),
            // прежние правила сильнее новых: книги из других разделов остаются на месте
            ("russian_contemporary|sf_space", "Космическая фантастика"),
            ("popadantsy|love_contemporary", "Любовные романы"),
        ] {
            assert_eq!(g(codes), section, "{codes}");
        }
    }
}
