# -*- coding: utf-8 -*-
"""Сверка индекса, поиска, жанров и «Избранного» у Python- и Rust-версии.
  python compare_index.py папка1 папка2   две одинаковые ПРОБНЫЕ библиотеки (индексы в них меняются)
  python compare_index.py --ask папка     только вопросы к КОПИИ индекса, без самих книг"""
import os
import random
import sqlite3
import subprocess
import sys
import time
from pathlib import Path

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import library_index  # noqa: E402
import sorter  # noqa: E402

EXE = HERE / "target" / "release" / "sorter.exe"
SHOWN = ("path", "size", "author", "title", "series", "num", "year", "annotation", "section", "pages")
failed = []


class Rust:
    def __init__(self, lib):
        self.p = subprocess.Popen([EXE, "--batch", lib], stdin=subprocess.PIPE, stdout=subprocess.PIPE)

    def ask(self, *words):
        """(число, строки, секунд)"""
        self.p.stdin.write(("\t".join(words) + "\n").encode("utf-8"))
        self.p.stdin.flush()
        head = self.p.stdout.readline().decode("utf-8")
        if not head:
            raise SystemExit("Rust-версия остановилась на вопросе: " + " ".join(words))
        total, n, micro = (int(x) for x in head.split("\t"))
        rows = [self.p.stdout.readline().decode("utf-8").rstrip("\n") for _ in range(n)]
        return total, rows, micro / 1e6

    def close(self):
        self.p.stdin.close()
        self.p.wait()


def lines(books):
    return ["\t".join("" if b[f] is None else str(b[f]) for f in SHOWN) for b in books]


def check(what, ok, more=""):
    if not ok:
        failed.append(what)
    print(("  совпало  " if ok else "  РАЗНОЕ   ") + what + more, flush=True)


def content(lib):
    db = sqlite3.connect(str(Path(lib) / library_index.INDEX_NAME))
    rows = {r[0]: r[1:] for r in db.execute(
        "SELECT path, size, author, title, series, num, year, annotation, section, pages, key FROM books")}
    db.execute("INSERT INTO books_fts(books_fts) VALUES ('integrity-check')")  # ошибка, если поиск разошёлся с книгами
    db.close()
    return rows


def questions(ix, rust):
    """Одни и те же вопросы обеим версиям к одному и тому же файлу."""
    rnd = random.Random(3)
    sample = ix.db.execute("SELECT author, title, series FROM books ORDER BY id LIMIT 200000").fetchall()
    asks = ["азим осн", "Ёлка", "елка", "а", "война и мир", "  ", "...", "c++", "o'brien", 'кав"ычка', "стругацк", "1984", "АНД* OR"]
    for a, t, s in rnd.sample(sample, min(300, len(sample))):
        w = f"{a} {t} {s}".split()
        asks.append(" ".join(x[:rnd.randint(2, 8)] for x in rnd.sample(w, min(len(w), rnd.randint(1, 3)))))
    bad, t_py, t_rs = [], 0, 0
    for q in asks:
        q = q.replace("\t", " ")
        t = time.perf_counter()
        books, total = ix.search(q)
        t_py += time.perf_counter() - t
        n, rows, sec = rust.ask("search", q)
        t_rs += sec
        if (total, lines(books)) != (n, rows):
            bad.append(q)
    check(f"поиск, запросов: {len(asks)}", not bad,
          f", в среднем Python {t_py / len(asks) * 1000:.1f} мс, Rust {t_rs / len(asks) * 1000:.1f} мс {bad[:5] or ''}")

    sections = ix.sections()
    check("список жанров", [f"{k}\t{v}" for k, v in sections] == rust.ask("sections")[1], f", жанров: {len(sections)}")
    bad, lists, t_py, t_rs = [], 0, 0, 0
    for s, _n in sections:
        letters = ix.letters(s)
        if [f"{k}\t{v}" for k, v in letters] != rust.ask("letters", s)[1]:
            bad.append(("буквы", s))
        for ch in [""] + [c for c, _ in rnd.sample(letters, min(4, len(letters)))]:
            t = time.perf_counter()
            books, total = ix.by_section(s, ch or None)
            t_py += time.perf_counter() - t
            n, rows, sec = rust.ask("section", s, ch)
            t_rs, lists = t_rs + sec, lists + 1
            if (total, lines(books)) != (n, rows):
                bad.append((s, ch))
    check(f"жанры и буквы, списков: {lists}", not bad,
          f", в среднем Python {t_py / lists * 1000:.0f} мс, Rust {t_rs / lists * 1000:.0f} мс {bad[:5] or ''}")


def favorites(ix, rust):
    before = lines(ix.favorites())
    paths = [r[0] for r in ix.db.execute("SELECT path FROM books ORDER BY id LIMIT 4000")][::700]
    for i, p in enumerate(paths):
        ix.toggle_fav(p) if i % 2 else rust.ask("toggle", p)
        time.sleep(0.01)
    total, rows, _ = rust.ask("favorites")
    check(f"«Избранное», отметки из обеих версий: {total}", rows == lines(ix.favorites()) and rows != before)
    for i, p in enumerate(paths):  # снимаем чужие отметки
        rust.ask("toggle", p) if i % 2 else ix.toggle_fav(p)
    check("отметки сняты, прежние на месте", lines(ix.favorites()) == before)


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    if sys.argv[1] == "--ask":
        ix, rust = library_index.Index(sys.argv[2]), Rust(sys.argv[2])
        print("Книг в индексе:", ix.count())
        questions(ix, rust)
        favorites(ix, rust)
    else:
        first, second = sys.argv[1:3]
        print("Индекс с нуля:")
        for lib in (first, second):
            for end in ("", "-wal", "-shm"):
                p = Path(lib) / (library_index.INDEX_NAME + end)
                if p.exists():
                    p.unlink()
        for lib in (first, second):  # прогреваем, чтобы скорость диска не мешала
            for p in sorter.Source(lib).root, :
                for folder, _d, names in os.walk(p):
                    for n in names:
                        with open(os.path.join(folder, n), "rb") as f:
                            f.read()
        ix = library_index.Index(first)
        t = time.perf_counter()
        ix.update()
        t_py = time.perf_counter() - t
        rust = Rust(second)
        n, rows, t_rs = rust.ask("update")
        check(f"содержимое, книг: {ix.count()}", content(first) == content(second) and rows[0].split("\t")[2] == str(ix.total_size()),
              f", Python {t_py:.1f} с, Rust {t_rs:.1f} с")

        print("Каждая версия открывает индекс, сделанный другой:")
        other = Rust(first)
        _, rows, sec = other.ask("update")
        check("Rust не нашёл в индексе Python ничего лишнего", rows[0].startswith("0\t0\t"), f" ({rows[0]}), {sec:.2f} с")
        calls = []
        ix2 = library_index.Index(second)
        t = time.perf_counter()
        ix2.update(progress=lambda i, total: calls.append(total))
        check("Python не нашёл в индексе Rust ничего лишнего", not calls, f", {time.perf_counter() - t:.2f} с")
        questions(ix2, rust)
        favorites(ix2, rust)

        print("Книги добавились, изменились и исчезли:")
        files = sorted(ix.db.execute("SELECT path FROM books").fetchall())
        rnd = random.Random(5)
        picked = [p for (p,) in rnd.sample(files, 60)]
        for lib in (first, second):
            for i, p in enumerate(picked):
                full = Path(sorter.long_path(Path(lib) / p))
                if i % 3 == 0:
                    full.unlink()
                elif i % 3 == 1:
                    full.write_bytes(full.read_bytes().replace(b"</book-title>", b" NEW</book-title>", 1))
                else:
                    full.with_name(full.stem + " copy.fb2").write_bytes(full.read_bytes())
        ix.update()
        _, rows, _ = rust.ask("update")
        check("содержимое после изменений", content(first) == content(second), f" (прочитано и убрано: {rows[0]})")
        questions(ix2, rust)
    print("ВСЁ СОВПАЛО" if not failed else f"ЕСТЬ РАСХОЖДЕНИЯ: {failed}")


if __name__ == "__main__":
    main()
