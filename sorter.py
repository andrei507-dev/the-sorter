# -*- coding: utf-8 -*-
"""
Сортировщик fb2-книг.

Читает книги из zip-архива, папки с подпапками (fb2 и zip, прочие форматы пропускает)
или отдельного .fb2 (исходники не меняются),
разбирает метаданные и раскладывает копии по папкам:

    <output>/<Жанр>/<Буква>/<Фамилия Имя>/<Название Год>.fb2   (русские книги)
    <output>/Иностранные/<Фамилия Имя>/<Название Год>.fb2       (остальные языки)

Год: год написания, иначе год издания, иначе без года.
Для книг из серий в папке автора создаётся «Серия <название>.txt»
со списком книг по порядку и краткими аннотациями.

Запуск:
    python sorter.py                      # input и output рядом со скриптом
    python sorter.py -i путь -o путь      # свои пути
    python sorter.py --dry-run            # только отчёт, без копирования
Файл отчёта создаётся только при пробном прогоне (--dry-run).
"""
import argparse
import hashlib
import html
import os
import re
import sys
import time
import unicodedata
import zipfile
from datetime import datetime
from pathlib import Path

from xlsx_writer import XlsxWriter

# ---------------------------------------------------------------- жанры

# Точные коды жанров -> группа (проверяются первыми)
GENRE_EXACT = {
    "thriller": "Детективы и триллеры",
    "adventure": "Приключения",
    "poetry": "Поэзия и драматургия",
    "dramaturgy": "Поэзия и драматургия",
    "humor": "Юмор",
    "science": "Наука и образование",
    "nonfiction": "Документальная литература",
    "children": "Детская литература",
    "military": "Военное дело",
    "military_history": "Военное дело",
    "military_weapon": "Военное дело",
    "prose_military": "Проза",
    "sf_horror": "Ужасы и мистика",
    "det_horror": "Ужасы и мистика",
    "love_sf": "Любовные романы",
    "love_detective": "Любовные романы",
    "child_sf": "Детская литература",
    "child_det": "Детская литература",
    "economics": "Бизнес и экономика",
    "psy_generic": "Наука и образование",
    "foreign_prose": "Проза",
    "fanfiction": "Фанфики",
    "detective": "Детективы и триллеры",
    "thriller_mystery": "Детективы и триллеры",
    "reference": "Справочная литература",
    "computers": "Компьютеры и интернет",
    "popular_business": "Бизнес и экономика",
    "management": "Бизнес и экономика",
    "romance_fantasy": "Любовные романы",
    "literature_history": "Наука и образование",
    "architecture": "Искусство",
    "современная проза": "Проза",
}

NO_GENRE = "Без жанра"

# Префиксы кодов -> группа
GENRE_PREFIX = [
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
]

OTHER_GENRE = "Прочее"


def genre_group(codes):
    """Группа по первому распознанному жанру книги."""
    if not any(c.strip() for c in codes):
        return NO_GENRE
    for code in codes:
        c = code.strip().lower()
        if not c:
            continue
        if c in GENRE_EXACT:
            return GENRE_EXACT[c]
        for prefix, group in GENRE_PREFIX:
            if c == prefix or c.startswith(prefix + "_"):
                return group
    return OTHER_GENRE


# ---------------------------------------------------------------- разбор fb2

HEAD_LIMIT = 256 * 1024  # описание книги всегда в начале файла


def decode_head(raw):
    m = re.search(rb'encoding\s*=\s*["\']([^"\']+)["\']', raw[:300])
    enc = m.group(1).decode("ascii", "ignore").lower() if m else "utf-8"
    if raw.startswith(b"\xef\xbb\xbf"):
        enc = "utf-8"
    for e in (enc, "utf-8", "cp1251"):
        try:
            return raw.decode(e)
        except (LookupError, UnicodeDecodeError):
            continue
    return raw.decode("utf-8", "replace")


def _text(s):
    s = re.sub(r"<[^>]+>", "", s or "")
    return re.sub(r"\s+", " ", html.unescape(s)).strip()


def _tag(block, name):
    m = re.search(rf"<(?:\w+:)?{name}\b[^>]*>(.*?)</(?:\w+:)?{name}>", block, re.S)
    return _text(m.group(1)) if m else ""


def parse_fb2(raw):
    """Возвращает dict метаданных или None, если описания нет."""
    t = decode_head(raw[:HEAD_LIMIT])
    m = re.search(r"<(?:\w+:)?title-info\b[^>]*>(.*?)</(?:\w+:)?title-info>", t, re.S)
    if not m:
        return None
    ti = m.group(1)
    authors = []
    for a in re.findall(r"<(?:\w+:)?author\b[^>]*>(.*?)</(?:\w+:)?author>", ti, re.S):
        last, first, mid, nick = (_tag(a, n) for n in ("last-name", "first-name", "middle-name", "nickname"))
        name = " ".join(x for x in (last, first) if x) or nick
        if name:
            authors.append(name)
    seq_name, seq_num = "", ""
    sm = re.search(r"<(?:\w+:)?sequence\b([^>]*)/?>", ti)
    if sm:
        n = re.search(r'name\s*=\s*"([^"]*)"', sm.group(1)) or re.search(r"name\s*=\s*'([^']*)'", sm.group(1))
        k = re.search(r'number\s*=\s*["\']\s*(\d+)', sm.group(1))
        seq_name = _text(n.group(1)) if n else ""
        seq_num = k.group(1) if k else ""
    # год: написания (<date> в title-info), иначе издания (<year> в publish-info)
    year = ""
    dm = re.search(r"<(?:\w+:)?date\b([^>]*)>(.*?)</(?:\w+:)?date>", ti, re.S) or \
        re.search(r"<(?:\w+:)?date\b([^>]*)/>", ti)
    if dm:
        y = re.search(r"\b(\d{4})\b", " ".join(dm.groups()))
        year = y.group(1) if y else ""
    pm = re.search(r"<(?:\w+:)?publish-info\b[^>]*>(.*?)</(?:\w+:)?publish-info>", t, re.S)
    publish = pm.group(1) if pm else ""
    y = re.search(r"\b(\d{4})\b", _tag(publish, "year"))
    pub_year = y.group(1) if y else ""
    translators = [_tag(x, "last-name") or _tag(x, "nickname") for x in
                   re.findall(r"<(?:\w+:)?translator\b[^>]*>(.*?)</(?:\w+:)?translator>", ti, re.S)]
    return {
        "publisher": _tag(publish, "publisher"),
        "pub_year": pub_year,
        "translators": [x for x in translators if x],
        "authors": authors,
        "title": _tag(ti, "book-title"),
        "has_cover": bool(re.search(r"<(?:\w+:)?coverpage\b", ti)),
        "year": year or pub_year,
        "annotation": _tag(ti, "annotation"),
        "genres": [_text(g) for g in re.findall(r"<(?:\w+:)?genre\b[^>]*>(.*?)</(?:\w+:)?genre>", ti, re.S)],
        "lang": _tag(ti, "lang").lower(),
        "series": seq_name,
        "series_num": seq_num,
    }


# ---------------------------------------------------------------- «звоночки» мусора

PAGE_CHARS = 1800          # знаков на условную страницу
SMALL_PAGES = 8            # меньше этого — «мало текста»
JUNK_TITLES = {"без названия", "untitled", "disclaimer", "новый документ", "document", "unknown",
               "noname", "книга", "текст", "-"}


def body_stats(raw):
    """(знаков текста, абзацев, ссылок) в теле книги, без картинок."""
    raw = re.sub(rb"<binary\b.*?</binary>", b"", raw, flags=re.S)
    t = decode_head(raw)
    m = re.search(r"<(?:\w+:)?body\b.*</(?:\w+:)?body>", t, re.S)
    body = m.group(0) if m else ""
    paras = len(re.findall(r"<(?:\w+:)?(?:p|v)\b", body))  # v — строки стихов
    text = re.sub(r"\s+", " ", html.unescape(re.sub(r"<[^>]+>", "", body)))
    links = len(re.findall(r"https?://|www\.", text))
    # обрывки HTML, попавшие в текст как есть: &lt;div&gt;, <br> и т.п.
    links += len(re.findall(r"&lt;/?(?:div|span|br|a|table|td|font)\b", body, re.I))
    return len(text), paras, links


JUNK_SIGNALS = 3  # столько звоночков и больше — книга мусор


def skip_reason(raw, meta, src_name, min_pages=SMALL_PAGES):
    """Причина не брать книгу в библиотеку или "" если брать."""
    sig = junk_signals(raw, meta, src_name, min_pages)
    if any(s.startswith("мало текста") for s in sig) or len(sig) >= JUNK_SIGNALS:
        return "; ".join(sig)
    return ""


_TAG_B = re.compile(rb"<[^>]*>")
_CONT = bytes(range(0x80, 0xC0))  # байты-продолжения UTF-8: не начинают новый символ


def count_pages(raw):
    """Быстрая оценка числа страниц: текст тела книги без разметки и картинок.
    Работает с байтами без перекодировки, поэтому ~в 10 раз быстрее body_stats."""
    start = raw.find(b"<body")
    start = start if start >= 0 else 0
    end = raw.find(b"<binary", start)
    body = raw[start: end if end >= 0 else len(raw)]
    body = b" ".join(_TAG_B.sub(b" ", body).split())
    chars = len(body)
    if not re.search(rb'encoding\s*=\s*["\'](?:windows|cp|koi|iso)', raw[:300], re.I):
        chars -= len(body) - len(body.translate(None, _CONT))  # UTF-8: считаем символы, а не байты
    return max(1, round(chars / PAGE_CHARS))


def junk_signals(raw, meta, src_name="", min_pages=SMALL_PAGES):
    """Список сработавших «звоночков» (пустой — книга выглядит нормально)."""
    if meta is None:
        return ["нет описания"]
    chars, paras, links = body_stats(raw)
    sig = []
    if chars < min_pages * PAGE_CHARS:
        sig.append(f"мало текста (~{chars // PAGE_CHARS} стр.)")
    if chars < PAGE_CHARS:  # почти пустой файл — отдельный, второй звоночек
        sig.append("почти нет текста")
    a = meta["authors"][0] if meta["authors"] else ""
    if not a or a.strip().lower() in UNKNOWN_AUTHORS or a.strip().lower() in JUNK_AUTHORS \
            or (is_russian(meta) and not CYR.match(a)):
        sig.append("нет автора или он служебный")
    codes = [g for g in meta["genres"] if g.strip()]
    if not codes or genre_group(codes) == OTHER_GENRE:
        sig.append("нет жанра или «other»")
    if not meta["annotation"] and not meta["has_cover"]:
        sig.append("нет аннотации и обложки")
    title = meta["title"].strip()
    if not title or title.lower() in JUNK_TITLES \
            or title.lower() == Path(src_name).stem.lower():
        sig.append("пустое или мусорное название")
    if paras < 5 or (links and chars / links < 300):
        sig.append("текст без абзацев или из ссылок")
    return sig


# ---------------------------------------------------------------- имена файлов

BAD_CHARS = re.compile(r'[<>:"/\\|?*\x00-\x1f]')
RESERVED = {"CON", "PRN", "AUX", "NUL", *(f"COM{i}" for i in range(1, 10)), *(f"LPT{i}" for i in range(1, 10))}


def safe_name(s, maxlen=80):
    s = BAD_CHARS.sub("_", s or "").strip()
    s = re.sub(r"\s+", " ", s)
    if len(s) > maxlen:
        s = s[:maxlen].rstrip()
    s = s.rstrip(". ")
    if not s:
        s = "_"
    if s.upper().split(".")[0] in RESERVED:
        s = "_" + s
    return s


CYR = re.compile(r"[А-Яа-яЁё]")
FOREIGN = "Иностранные"
NO_AUTHOR = "Неизвестный автор"


def is_russian(meta):
    lang = meta["lang"]
    if lang:
        return lang.startswith("ru")
    # язык не указан: решаем по кириллице в названии и авторе
    return bool(CYR.search(meta["title"] + " ".join(meta["authors"])))


CHECK = "Проверить"
NO_DESCRIPTION = "_Без описания"
# служебные «авторы», которые оставляют конвертеры и сборщики
JUNK_AUTHORS = {"computers", "fb2fix", "disclaimer", "unknown", "-", "- -"}
UNKNOWN_AUTHORS = {"автор неизвестен", "неизвестный автор", "неизвестен", "аноним"}


def suspicious_author(author):
    """Русская книга, а автор без кириллицы или служебный — нужно проверить руками."""
    if author == NO_AUTHOR:
        return False
    # латинская первая буква тоже подозрительна: бывает «Mалахова» с латинской M
    return (author.strip().lower() in JUNK_AUTHORS or not CYR.search(author)
            or not CYR.match(author))


def letter_of(author):
    """Папка-буква: первая буква фамилии, Ё -> Е, не буква -> #."""
    if author == NO_AUTHOR or not author:
        return "#"
    ch = author[0].upper()
    if ch == "Ё":
        ch = "Е"
    return ch if ch.isalpha() else "#"


def target_path(out_root, meta, src_name):
    """Возвращает (путь книги, папка автора)."""
    if meta is None:
        return out_root / NO_DESCRIPTION / safe_name(src_name), None
    # книги соавторов кладём к первому автору
    author = meta["authors"][0] if meta["authors"] else NO_AUTHOR
    if author.strip().lower() in UNKNOWN_AUTHORS:
        author = NO_AUTHOR
    if is_russian(meta) and suspicious_author(author):
        folder = out_root / CHECK / safe_name(author)
    elif is_russian(meta):
        genre = genre_group(meta["genres"])
        folder = out_root / safe_name(genre) / letter_of(author) / safe_name(author)
    else:
        folder = out_root / FOREIGN / safe_name(author)
    title = meta["title"] or Path(src_name).stem
    return folder / (book_name(title, meta["year"]) + ".fb2"), folder


def book_name(title, *extra):
    """Имя файла: длинное название укорачивается, а год и издательство в конце остаются."""
    tail = safe_name(" ".join(x for x in extra if x), 40) if any(extra) else ""
    if not tail:
        return safe_name(title, 100)
    return safe_name(safe_name(title, 100) + " " + tail, 145)


def write_series_files(series, dry_run):
    """series: {(папка автора, серия): [(номер, название, год, файл, аннотация)]}"""
    count = 0
    for (folder, sname), books in series.items():
        if not dry_run and os.path.isdir(long_path(folder)):
            # пересобираем по всей папке автора, чтобы учесть книги из прошлых запусков
            books = scan_series(folder, sname) or books
        if len(books) < 2:  # одна книга — обычно издательская серия, файл не нужен
            continue
        books.sort(key=lambda b: (int(b[0]) if b[0] else 10**6, b[1]))
        lines = [f"Серия: {sname}", f"Книг в папке: {len(books)}", ""]
        for num, title, year, fname, ann in books:
            head = f"{num}. " if num else "—  "
            lines.append(f"{head}{title}" + (f" ({year})" if year else ""))
            lines.append(f"    Файл: {fname}")
            if ann:
                short = ann if len(ann) <= 400 else ann[:400].rsplit(" ", 1)[0] + "…"
                lines.append(f"    {short}")
            lines.append("")
        path = folder / (safe_name(f"Серия {sname}", 100) + ".txt")
        if not dry_run:
            with open(long_path(path), "w", encoding="utf-8-sig") as f:
                f.write("\n".join(lines))
        count += 1
    return count


def scan_series(folder, sname):
    books = []
    for entry in os.scandir(long_path(folder)):
        if not entry.name.lower().endswith(".fb2"):
            continue
        with open(entry.path, "rb") as f:
            meta = parse_fb2(f.read(HEAD_LIMIT))
        if meta and meta["series"] == sname:
            books.append((meta["series_num"], meta["title"], meta["year"], entry.name, meta["annotation"]))
    return books


def same_file(path, data, digest):
    """Лежит ли по пути уже ровно этот файл."""
    lp = long_path(path)
    if not os.path.isfile(lp) or os.path.getsize(lp) != len(data):
        return False
    with open(lp, "rb") as f:
        return hashlib.sha1(f.read()).hexdigest() == digest


def long_path(p):
    """Префикс для путей длиннее 260 символов в Windows."""
    s = os.path.abspath(p)  # не resolve(): по сети он обращается к каждой папке пути
    if os.name == "nt" and not s.startswith("\\\\?\\"):
        if s.startswith("\\\\"):  # сетевая папка \\\\компьютер\\папка
            return "\\\\?\\UNC\\" + s[2:]
        return "\\\\?\\" + s
    return s


# ---------------------------------------------------------------- источники

SYSTEM_DIRS = {"$recycle.bin", "system volume information", "__macosx"}


def retry(action):
    """Сетевая папка иногда отвечает ошибкой, а через секунду всё читается."""
    for pause in (0.5, 1, 2, None):
        try:
            return action()
        except (FileNotFoundError, PermissionError):
            raise
        except OSError:
            if pause is None:
                raise
            time.sleep(pause)


def is_book(name):
    # «._имя.fb2» — служебные файлы macOS, а не книги
    return name.lower().endswith(".fb2") and not name.rsplit("/", 1)[-1].startswith("._")


def zip_books(zf):
    return [i for i in zf.infolist() if not i.is_dir() and is_book(i.filename)]


class Source:
    """Откуда берём книги: список файлов fb2 и zip, число книг и их объём.
    Список составляется один раз, большая сетевая папка обходится долго."""

    def __init__(self, src):
        self.root = long_path(Path(src))
        self.files = []     # (путь, размер)
        self.errors = []
        self.folders = self.books = self.size = 0

    def shown(self, path):
        """Путь внутри папки: по нему книгу легко найти среди многих подпапок."""
        name = os.path.basename(path) if path == self.root else os.path.relpath(path, self.root)
        return unicodedata.normalize("NFC", name)  # macOS хранит «й» двумя знаками

    def scan(self, progress=None, stop=None):
        """Обходит папку. progress(папок, книг, байт); stop() -> True прерывает, тогда вернёт False."""
        if os.path.isfile(self.root):
            self._add(self.root, os.path.getsize(self.root))
            return True
        queue = [self.root]
        while queue:
            folder = queue.pop()
            try:
                # размер приходит вместе со списком, отдельно каждый файл не спрашиваем
                entries = retry(lambda: sorted(
                    (e.name, e.path, e.is_dir(follow_symlinks=False),
                     e.stat(follow_symlinks=False).st_size if e.name.lower().endswith((".fb2", ".zip")) else 0)
                    for e in os.scandir(folder)))
            except OSError as e:
                self.errors.append(f"{self.shown(folder)}: папка не читается: {e.strerror or e}")
                continue
            self.folders += 1
            subfolders = []
            for name, path, is_dir, size in entries:
                if stop and stop():
                    return False
                if is_dir:
                    if not name.startswith(".") and name.lower() not in SYSTEM_DIRS:
                        subfolders.append(path)
                elif name.lower().endswith((".fb2", ".zip")) and not name.startswith("._"):
                    self._add(path, size)
                    if progress and len(self.files) % 50 == 0:
                        progress(self.folders, self.books, self.size)
            queue.extend(reversed(subfolders))
            if progress:
                progress(self.folders, self.books, self.size)
        return True

    def _add(self, path, size):
        self.files.append((path, size))
        if path.lower().endswith(".fb2"):
            self.books += 1
            self.size += size
            return
        try:
            with open_zip(path) as zf:
                books = zip_books(zf)
            self.books += len(books)
            self.size += sum(i.file_size for i in books)
        except ZIP_ERRORS:
            self.books += 1  # битый архив: при сортировке попадёт в ошибки

    def alive(self):
        try:
            retry(lambda: os.stat(self.root))
            return True
        except OSError:
            return False

    def __iter__(self):
        """Выдаёт (имя, прочитать, прочитать повторно) для каждой книги.
        Второе чтение работает и тогда, когда архив уже закрыт."""
        for path, _size in self.files:
            shown = self.shown(path)
            if path.lower().endswith(".fb2"):
                read = (lambda p=path: read_file(p))
                yield shown, read, read
                continue
            try:
                z = open_zip(path)
            except ZIP_ERRORS as e:
                def fail(e=e):
                    raise zipfile.BadZipFile(f"архив не открывается: {e}")
                yield shown, fail, fail
                continue
            with z:
                for info in zip_books(z):
                    again = (lambda p=path, i=info: read_from_zip(p, i))

                    def read(i=info, again=again):
                        try:
                            return z.read(i)
                        except OSError:  # сеть моргнула: открываем архив заново
                            return again()
                    yield f"{shown}/{info.filename}", read, again


ZIP_ERRORS = (OSError, zipfile.BadZipFile, ValueError, NotImplementedError)


def open_zip(path):
    return retry(lambda: zipfile.ZipFile(long_path(Path(path))))


def read_file(path):
    def read():
        with open(long_path(Path(path)), "rb") as f:
            return f.read()
    return retry(read)


def read_from_zip(zpath, info):
    def read():
        with zipfile.ZipFile(long_path(Path(zpath))) as z:
            return z.read(info)
    return retry(read)


# ---------------------------------------------------------------- основной цикл

def all_sections():
    """Все разделы библиотеки (верхние папки), в порядке для выбора."""
    genres = sorted(set(GENRE_EXACT.values()) | {g for _, g in GENRE_PREFIX})
    return genres + [NO_GENRE, OTHER_GENRE, FOREIGN, CHECK, NO_DESCRIPTION]


def section_of(meta):
    """В какой раздел попадёт книга (быстро, без чтения текста)."""
    if meta is None:
        return NO_DESCRIPTION
    author = meta["authors"][0] if meta["authors"] else NO_AUTHOR
    if not is_russian(meta):
        return FOREIGN
    if suspicious_author(author):
        return CHECK
    return genre_group(meta["genres"])


class NoReport:
    """Заглушка вместо отчёта: при обычной сортировке файл отчёта не создаётся."""

    def writerow(self, values):
        pass

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        pass


def edition_names(dest, meta):
    """Имена для другого издания, если обычное занято: с годом издания, потом с издательством."""
    base = (meta["title"] if meta else "") or dest.stem
    year = meta["pub_year"] if meta else ""
    names = [book_name(base, year)] if year else []
    if meta:
        for extra in (meta["publisher"], " ".join(meta["translators"][:2])):
            if extra:
                names.append(book_name(base, year or meta["year"], extra))
    return [dest.with_name(n + ".fb2") for n in names]


def replace_file(path, data):
    """Заменяет книгу целиком: сначала пишет рядом, поэтому сбой старую книгу не испортит."""
    tmp = long_path(path) + ".tmp"
    try:
        with open(tmp, "wb") as f:
            f.write(data)
        os.replace(tmp, long_path(path))
    finally:
        if os.path.exists(tmp):
            os.remove(tmp)


def run(src, out_root, dry_run=False, progress=None, stop=None, min_pages=SMALL_PAGES, sections=None,
        indexing=None, source=None):
    """Возвращает (итоги, путь отчёта). Отчёт создаётся только при пробном прогоне
    (dry_run), при обычной сортировке путь — None; ошибки чтения есть в итогах, «_ошибки».
    sections — какие разделы брать (None — все).
    source — уже просмотренный источник (Source), чтобы не обходить папку второй раз.
    indexing(готово, всего) вызывается, пока перед сортировкой обновляется индекс библиотеки:
    по нему ищутся книги с тем же автором и названием.
    progress(обработано, имя, байт обработано) вызывается после каждой книги,
    а перед обновлением списков серий — с пустым именем;
    stop() -> True прерывает работу (уже скопированное остаётся)."""
    out_root = Path(out_root)
    out_root.mkdir(parents=True, exist_ok=True)
    report_path = out_root / f"_отчёт {datetime.now():%Y-%m-%d %H-%M-%S}.xlsx" if dry_run else None
    stats = {"всего": 0, "скопировано": 0, "пропущено (жанр не выбран)": 0,
             "пропущено (мусор и короткие)": 0, "уже в библиотеке": 0,
             "заменено лучшим вариантом": 0, "такое издание уже есть": 0, "дубликатов": 0,
             "без описания": 0, "ошибок": 0,
             # размеры в байтах (ключи с «_» — служебные, в сводку не выводятся)
             "_байт всего": 0, "_байт скопировано": 0, "_байт пропущено": 0,
             "_ошибки": [], "_замены": []}
    seen_hashes = {}
    used = set()  # занятые пути (без учёта регистра, как в Windows)
    series = {}

    if source is None:
        source = Source(src)
        source.scan(stop=stop)
    stats["_ошибки"] += source.errors  # папки, которые не удалось прочитать
    stats["ошибок"] += len(source.errors)
    unread = 0  # сколько книг подряд не прочиталось

    # книги библиотеки по автору и названию: [путь, размер, как прочитать]
    import editions
    import library_index
    catalog = {}
    if indexing:
        indexing(0, 0)
    index = library_index.Index(out_root)
    try:
        index.update(progress=indexing, stop=stop)
        for path, size, author, title in index.db.execute("SELECT path, size, author, title FROM books"):
            full = out_root / path
            catalog.setdefault(editions.book_key(author.split("; ")[0], title), []).append(
                [full, size, None])
    finally:
        index.close()

    def read_book(book):
        return book[2]() if book[2] else read_file(book[0])

    def note_series(meta, path):
        if meta["series"]:
            series.setdefault((path.parent, meta["series"]), []).append(
                (meta["series_num"], meta["title"], meta["year"], path.name, meta["annotation"]))

    def place(data, meta, name, reread):
        """Кладёт книгу в библиотеку. Возвращает (статус, путь)."""
        dest = target_path(out_root, meta, Path(name).name)[0]
        digest = hashlib.sha1(data).digest()
        if digest in seen_hashes:
            stats["дубликатов"] += 1
            return "дубликат", seen_hashes[digest]
        twins = []
        if meta and meta["title"]:
            author = meta["authors"][0] if meta["authors"] else ""
            twins = catalog.setdefault(editions.book_key(author, meta["title"]), [])
        # 1. ровно этот файл уже есть
        for book in twins:
            try:
                same = book[1] == len(data) and read_book(book) == data
            except (OSError, zipfile.BadZipFile):
                same = False  # файл успели убрать из библиотеки
            if same:
                stats["уже в библиотеке"] += 1
                seen_hashes[digest] = book[0]
                note_series(meta, book[0])
                return "уже в библиотеке", book[0]
        # 2. то же издание в другом варианте: остаётся лучший
        best, new = None, editions.Variant(data, meta) if twins else None
        for book in twins:
            try:
                raw = read_book(book)
            except (OSError, zipfile.BadZipFile):
                continue
            old_meta = parse_fb2(raw)
            if not old_meta or not editions.same_edition(meta, old_meta):
                continue
            old = editions.Variant(raw, old_meta)
            if new.same_text(old) and (best is None or old.better_than(best[1])):
                best = (book, old, count_pages(raw))
        if best:
            book, old, old_pages = best
            if not new.better_than(old):
                seen_hashes[digest] = book[0]
                stats["такое издание уже есть"] += 1
                return "такое издание уже есть, вариант в библиотеке не хуже", book[0]
            # путь прежний: на нём держатся «Избранное» и место книги в библиотеке
            if not dry_run:
                replace_file(book[0], data)
            seen_hashes[digest] = book[0]
            stats["заменено лучшим вариантом"] += 1
            stats["_байт скопировано"] += len(data) - book[1]
            stats["_замены"].append(
                f"{book[0].relative_to(out_root)} (картинок: было {old.images}, стало {new.images}; "
                f"страниц: было {old_pages}, стало {count_pages(data)})")
            book[1], book[2] = len(data), reread if dry_run else None
            note_series(meta, book[0])
            return "заменяет вариант похуже", book[0]
        # 3. новая книга или другое издание
        def taken(p):
            return str(p).lower() in used or os.path.exists(long_path(p))
        if taken(dest) and same_file(dest, data, hashlib.sha1(data).hexdigest()):
            stats["уже в библиотеке"] += 1
            seen_hashes[digest] = dest
            return "уже в библиотеке", dest
        base, n = dest, 2
        if taken(dest):
            dest = next((p for p in edition_names(dest, meta) if not taken(p)), dest)
        while taken(dest):  # отличить нечем -> добавляем " 2", " 3"...
            dest = base.with_name(f"{base.stem} {n}{base.suffix}")
            n += 1
        if not dry_run:
            os.makedirs(long_path(dest.parent), exist_ok=True)
            with open(long_path(dest), "wb") as f:
                f.write(data)
        seen_hashes[digest] = dest
        used.add(str(dest).lower())
        status = "другое издание" if twins else "ok"
        twins.append([dest, len(data), reread if dry_run else None])
        if meta:
            note_series(meta, dest)
        stats["скопировано"] += 1
        stats["_байт скопировано"] += len(data)
        return status, dest

    headers = ["Источник", "Статус", "Раздел", "Автор", "Серия", "№ в серии", "Название", "Год", "Язык",
               "Коды жанров", "Путь в библиотеке"]
    widths = [28, 22, 22, 28, 26, 9, 40, 7, 6, 22, 70]
    with (XlsxWriter(report_path, headers, widths, numeric=(5, 7)) if dry_run else NoReport()) as w:
        for name, read, reread in source:
            if stop and stop():
                stats["прервано"] = "да"
                break
            stats["всего"] += 1
            try:
                try:
                    data = read()
                    unread = 0
                except OSError:
                    unread += 1
                    raise
                stats["_байт всего"] += len(data)
                meta = parse_fb2(data)
                if meta is None:
                    stats["без описания"] += 1
                m = meta or {}
                info = ["; ".join(m.get("authors", [])), m.get("series", ""), m.get("series_num", ""),
                        m.get("title", ""), m.get("year", ""), m.get("lang", ""), ", ".join(m.get("genres", []))]
                section = section_of(meta)
                reason = "" if sections is None or section in sections else "skip"
                if reason:  # раздел не выбран — книгу не берём (и мусор не проверяем)
                    stats["пропущено (жанр не выбран)"] += 1
                    w.writerow([name, "пропущено: жанр не выбран", section] + info + [""])
                else:
                    reason = skip_reason(data, meta, name, min_pages)
                if reason == "skip":
                    pass
                elif reason:  # мусор и короткие книги в библиотеку не берём
                    stats["пропущено (мусор и короткие)"] += 1
                    stats["_байт пропущено"] += len(data)
                    w.writerow([name, "пропущено: " + reason, ""] + info + [""])
                else:
                    status, dest = place(data, meta, name, reread)
                    w.writerow([name, status, dest.relative_to(out_root).parts[0]] + info
                               + [str(dest.relative_to(out_root))])
            except Exception as e:  # одна битая книга не должна останавливать всё
                stats["ошибок"] += 1
                stats["_ошибки"].append(f"{name}: {e}")
                w.writerow([name, f"ошибка: {e}"])
                if unread >= 10:
                    if not source.alive():
                        stats["прервано"] = "да"
                        stats["_ошибки"].append("Источник перестал отвечать, работа остановлена. "
                                                "Проверьте подключение и запустите ещё раз.")
                        break
                    unread = 0
            if progress:
                progress(stats["всего"], name, stats["_байт всего"])
            elif stats["всего"] % 500 == 0:
                print(f"  обработано {stats['всего']}...", flush=True)
    if progress:
        progress(stats["всего"], "", stats["_байт всего"])
    stats["файлов серий"] = write_series_files(series, dry_run)
    return stats, report_path


def main():
    here = Path(__file__).resolve().parent
    ap = argparse.ArgumentParser(description="Сортировка fb2-книг по папкам")
    ap.add_argument("-i", "--input", default=str(here / "input"), help="zip, .fb2 или папка")
    ap.add_argument("-o", "--output", default=str(here / "output"), help="папка библиотеки")
    ap.add_argument("--dry-run", action="store_true", help="только отчёт, без копирования")
    ap.add_argument("--min-pages", type=int, default=SMALL_PAGES,
                    help=f"не брать книги короче стольких страниц (по умолчанию {SMALL_PAGES}, 0 — брать все)")
    a = ap.parse_args()
    print(f"Источник: {a.input}\nБиблиотека: {a.output}")
    stats, report = run(a.input, a.output, a.dry_run, min_pages=a.min_pages)
    if a.dry_run:
        print("Пробный прогон, книги не копировались: «скопировано» — сколько было бы скопировано.")
    print("Готово:", ", ".join(f"{k}: {v}" for k, v in stats.items() if not k.startswith("_")))
    mb = lambda n: f"{n / 1024 ** 2:.1f} МБ"
    print(f"Размер книг: всего {mb(stats['_байт всего'])}, легло в библиотеку {mb(stats['_байт скопировано'])}, "
          f"пропущено {mb(stats['_байт пропущено'])}")
    for line in stats["_замены"]:
        print("Заменено:", line)
    for err in stats["_ошибки"]:
        print("Ошибка:", err)
    if report:
        print(f"Отчёт: {report}")


if __name__ == "__main__":
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    main()
