# -*- coding: utf-8 -*-
"""Индекс библиотеки для поиска на SQLite.

Файл <библиотека>/_индекс.sqlite. Для поиска используется полнотекстовый
индекс FTS5 (есть во всех современных сборках Python), поэтому поиск
остаётся мгновенным и на сотнях тысяч книг. При обновлении заново читаются
только новые и изменённые книги, исчезнувшие удаляются из индекса.
"""
import os
import re
import sqlite3
from pathlib import Path

import sorter

INDEX_NAME = "_индекс.sqlite"
LIMIT = 1000  # сколько найденных книг показывать

FIELDS = ("path", "mtime", "size", "author", "title", "series", "num", "year", "annotation", "section", "pages")


def norm(s):
    return (s or "").lower().replace("ё", "е")


def _read_head(path):
    with open(path, "rb") as f:
        raw = f.read(64 * 1024)
        if b"</title-info" not in raw:
            raw += f.read(sorter.HEAD_LIMIT - len(raw))
    return raw


def has_fts5():
    try:
        c = sqlite3.connect(":memory:")
        c.execute("CREATE VIRTUAL TABLE t USING fts5(a)")
        c.close()
        return True
    except sqlite3.OperationalError:
        return False


class Index:
    def __init__(self, library):
        self.library = Path(library)
        self.db = sqlite3.connect(str(self.library / INDEX_NAME), check_same_thread=False, timeout=60)
        self.fts = has_fts5()
        self.db.executescript("""
            PRAGMA journal_mode=WAL;
            PRAGMA synchronous=NORMAL;
            CREATE TABLE IF NOT EXISTS books(
                id INTEGER PRIMARY KEY, path TEXT UNIQUE, mtime REAL, size INTEGER,
                author TEXT, title TEXT, series TEXT, num TEXT, year TEXT,
                annotation TEXT, section TEXT, key TEXT);
        """)
        # избранное хранится по пути книги и переживает пересборку индекса
        self.db.execute("CREATE TABLE IF NOT EXISTS favorites(path TEXT PRIMARY KEY, added REAL)")
        self.db.execute("CREATE TABLE IF NOT EXISTS info(key TEXT PRIMARY KEY, value)")
        cols = [r[1] for r in self.db.execute("PRAGMA table_info(books)")]
        if "pages" not in cols:  # индекс прежней версии: добавляем столбец, страницы досчитаем
            self.db.execute("ALTER TABLE books ADD COLUMN pages INTEGER")
        if self.fts:
            self.db.execute("CREATE VIRTUAL TABLE IF NOT EXISTS books_fts USING fts5("
                            "key, content='books', content_rowid='id', tokenize='unicode61')")
        self.db.commit()

    def count(self):
        return self.db.execute("SELECT COUNT(*) FROM books").fetchone()[0]

    def total_size(self):
        """Размер всех книг в байтах, посчитанный при последнем обновлении индекса (None — ещё не считали)."""
        r = self.db.execute("SELECT value FROM info WHERE key='total_size'").fetchone()
        return r[0] if r else None

    # ------------------------------------------------------------ обновление
    def update(self, progress=None, stop=None):
        """Сверяет индекс с папкой библиотеки. Возвращает число книг.
        stop() -> True прерывает: остальное дочитается в следующий раз."""
        # книги без числа страниц (из старого индекса) перечитываем
        known = {p: (m, s) for p, m, s, pg in self.db.execute("SELECT path, mtime, size, pages FROM books")
                 if pg is not None}
        all_known = {r[0] for r in self.db.execute("SELECT path FROM books")}
        seen, todo = set(), []
        for root, _dirs, names in os.walk(self.library):
            for n in names:
                if not n.lower().endswith(".fb2"):
                    continue
                full = os.path.join(root, n)
                rel = os.path.relpath(full, self.library)
                st = os.stat(full)
                seen.add(rel)
                if known.get(rel) != (st.st_mtime, st.st_size):
                    todo.append((full, rel, st))
        cur = self.db.cursor()
        # для вкладки «Жанры»: без него каждый список перечитывает весь индекс
        cur.execute("CREATE INDEX IF NOT EXISTS books_section ON books(section, author)")
        for p in all_known - seen:
            self._delete(cur, p)
        self.db.commit()
        # книги читаем вне транзакции и записываем пачками: окно в это время
        # может само писать в индекс («Избранное») и не должно ждать
        batch = []
        for i, (full, rel, st) in enumerate(todo, 1):
            if stop and stop():
                break
            batch.append(self._read_row(full, rel, st))
            if len(batch) >= 50:
                self._write(cur, batch)
                batch = []
            if progress and (i % 20 == 0 or i == len(todo)):
                progress(i, len(todo))
        self._write(cur, batch)
        size = cur.execute("SELECT COALESCE(SUM(size), 0) FROM books").fetchone()[0]
        cur.execute("INSERT OR REPLACE INTO info VALUES ('total_size', ?)", (size,))
        self.db.commit()
        cur.execute("PRAGMA wal_checkpoint(PASSIVE)").fetchall()  # иначе это пришлось бы делать окну
        return self.count()

    @staticmethod
    def _read_row(full, rel, st):
        try:
            with open(full, "rb") as f:
                raw = f.read()
            meta = sorter.parse_fb2(raw) or {}
            pages = sorter.count_pages(raw)
        except OSError:
            meta, pages = {}, None
        parts = Path(rel).parts
        return {
            "path": rel, "mtime": st.st_mtime, "size": st.st_size,
            "author": "; ".join(meta.get("authors", [])),
            "title": meta.get("title") or Path(full).stem,
            "series": meta.get("series", ""), "num": meta.get("series_num", ""),
            "year": meta.get("year", ""), "annotation": meta.get("annotation", ""),
            "section": parts[0] if len(parts) > 1 else "",
            "pages": pages,
        }

    def _write(self, cur, rows):
        for row in rows:
            self._delete(cur, row["path"])
            key = norm(" ".join((row["author"], row["title"], row["series"])))
            cur.execute(f"INSERT INTO books({','.join(FIELDS)}, key) VALUES ({','.join('?' * len(FIELDS))}, ?)",
                        [row[f] for f in FIELDS] + [key])
            if self.fts:
                cur.execute("INSERT INTO books_fts(rowid, key) VALUES (?, ?)", (cur.lastrowid, key))
        self.db.commit()

    def _delete(self, cur, path):
        r = cur.execute("SELECT id, key FROM books WHERE path=?", (path,)).fetchone()
        if not r:
            return
        if self.fts:
            cur.execute("INSERT INTO books_fts(books_fts, rowid, key) VALUES ('delete', ?, ?)", r)
        cur.execute("DELETE FROM books WHERE id=?", (r[0],))

    # ------------------------------------------------------------ поиск
    def search(self, query, limit=LIMIT):
        """Все слова запроса должны встретиться в авторе, названии или серии
        (с начала слова). Возвращает (список словарей, всего найдено)."""
        words = re.findall(r"\w+", norm(query))
        if not words:
            return [], 0
        if self.fts:
            match = " AND ".join(f'"{w}"*' for w in words)
            where, args = "id IN (SELECT rowid FROM books_fts WHERE books_fts MATCH ?)", [match]
        else:
            where = " AND ".join("key LIKE ?" for _ in words)
            args = [f"%{w}%" for w in words]
        total = self.db.execute(f"SELECT COUNT(*) FROM books WHERE {where}", args).fetchone()[0]
        rows = self.db.execute(
            f"SELECT {','.join(FIELDS)} FROM books WHERE {where} "
            "ORDER BY author COLLATE NOCASE, series COLLATE NOCASE, CAST(num AS INTEGER), title COLLATE NOCASE "
            "LIMIT ?", args + [limit]).fetchall()
        return [dict(zip(FIELDS, r)) for r in rows], total

    # ------------------------------------------------------------ жанры
    def sections(self):
        """[(раздел, книг)] — верхние папки библиотеки: жанры, «Иностранные», «Проверить»…"""
        return self.db.execute("SELECT section, COUNT(*) FROM books WHERE section != '' "
                               "GROUP BY section ORDER BY section LIKE '\\_%' ESCAPE '\\', "
                               "section COLLATE NOCASE").fetchall()

    @staticmethod
    def letter(author):
        ch = (author or "").strip()[:1].upper()
        if ch == "Ё":
            ch = "Е"
        return ch if ch.isalpha() else "#"

    def letters(self, section):
        """Буквы, с которых начинаются фамилии авторов в разделе: [(буква, книг)]."""
        counts = {}
        for (author,) in self.db.execute("SELECT author FROM books WHERE section=?", (section,)):
            ch = self.letter(author)
            counts[ch] = counts.get(ch, 0) + 1

        def order(ch):  # сначала русские буквы, потом латинские, «#» в конце
            return (2 if ch == "#" else 0 if "А" <= ch <= "Я" else 1, ch)
        return sorted(counts.items(), key=lambda kv: order(kv[0]))

    def by_section(self, section, letter=None, limit=20000):
        """Книги раздела (и буквы автора), по автору и серии. Возвращает (книги, всего)."""
        where, args = "section=?", [section]
        if letter:
            self.db.create_function("letter", 1, self.letter, deterministic=True)
            where, args = where + " AND letter(author)=?", args + [letter]
        total = self.db.execute(f"SELECT COUNT(*) FROM books WHERE {where}", args).fetchone()[0]
        order = "author COLLATE NOCASE, series COLLATE NOCASE, CAST(num AS INTEGER), title COLLATE NOCASE"
        # сначала порядок, потом сами книги: так аннотации читаются только у показанных
        rows = self.db.execute(
            f"SELECT {','.join(FIELDS)} FROM books WHERE id IN "
            f"(SELECT id FROM books WHERE {where} ORDER BY {order} LIMIT ?) ORDER BY {order}",
            args + [limit]).fetchall()
        return [dict(zip(FIELDS, r)) for r in rows], total

    # ------------------------------------------------------------ избранное
    def fav_paths(self):
        return {r[0] for r in self.db.execute("SELECT path FROM favorites")}

    def toggle_fav(self, path):
        """Добавляет или убирает книгу. Возвращает True, если теперь в избранном."""
        if self.db.execute("SELECT 1 FROM favorites WHERE path=?", (path,)).fetchone():
            self.db.execute("DELETE FROM favorites WHERE path=?", (path,))
            self.db.commit()
            return False
        self.db.execute("INSERT INTO favorites(path, added) VALUES (?, julianday('now'))", (path,))
        self.db.commit()
        return True

    def favorites(self, limit=None):
        """Книги из избранного, последние добавленные первыми."""
        rows = self.db.execute(
            f"SELECT {','.join('b.' + f for f in FIELDS)} FROM favorites f JOIN books b ON b.path = f.path "
            "ORDER BY f.added DESC" + (f" LIMIT {int(limit)}" if limit else "")).fetchall()
        return [dict(zip(FIELDS, r)) for r in rows]

    def close(self):
        self.db.close()
