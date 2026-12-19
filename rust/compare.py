# -*- coding: utf-8 -*-
"""Сверка: одинаково ли Python- и Rust-версии читают книги. Книги только читаются.
Запуск: python compare.py папка_с_книгами [сколько книг]"""
import os
import random
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE.parent))
import sorter  # noqa: E402

EXE = HERE / "target" / "release" / "sorter.exe"


def expected(path):
    with open(path, "rb") as f:
        m = sorter.parse_fb2(f.read())
    if m is None:
        return ["Описания в файле нет"]
    return [f"Авторы: {'; '.join(m['authors'])}", f"Название: {m['title']}", f"Жанры: {'; '.join(m['genres'])}",
            f"Год: {m['year']}", f"Язык: {m['lang']}", f"Серия: {m['series']}", f"Номер: {m['series_num']}",
            f"Издательство: {m['publisher']}", f"Год издания: {m['pub_year']}",
            f"Переводчики: {'; '.join(m['translators'])}", f"Обложка: {'есть' if m['has_cover'] else 'нет'}",
            f"Аннотация: {m['annotation']}"]


def books(root):
    for folder, _dirs, names in os.walk(root):
        for n in names:
            if n.lower().endswith(".fb2"):
                yield os.path.join(folder, n)


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    limit = int(sys.argv[2]) if len(sys.argv) > 2 else 1000
    paths = sorted(books(sorter.long_path(sys.argv[1])))
    print(f"Всего книг в папке: {len(paths)}", flush=True)
    paths = random.Random(1).sample(paths, min(limit, len(paths)))  # случайные, но каждый раз одни и те же
    bad = 0
    for i in range(0, len(paths), 50):
        part = paths[i:i + 50]
        out = subprocess.run([EXE, "--show", *part], capture_output=True, check=True).stdout.decode("utf-8")
        blocks = out.replace("\r\n", "\n").split("Файл: ")[1:]
        assert len(blocks) == len(part), "Rust-версия ответила не по всем книгам"
        for path, block in zip(part, blocks):
            got, want = block.rstrip("\n").split("\n")[1:], expected(path)
            if [x.rstrip() for x in got] != [x.rstrip() for x in want]:
                bad += 1
                if bad <= 20:
                    print(path, *(f"  Python: {w}\n  Rust:   {g}" for w, g in zip(want, got) if w.rstrip() != g.rstrip()), sep="\n")
    print(f"Сверено книг: {len(paths)}, расхождений: {bad}")


if __name__ == "__main__":
    main()
