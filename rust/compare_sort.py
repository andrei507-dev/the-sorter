# -*- coding: utf-8 -*-
"""Сверка сортировки: раскладывает одни и те же книги Python- и Rust-версией
в две пробные папки и сравнивает результат до байта.
Запуск: python compare_sort.py пустая_пробная_папка архив_или_папка [ещё ...]
Источники только читаются. Каждый следующий источник добавляется к уже разложенному."""
import filecmp
import os
import random
import re
import subprocess
import sys
import time
import zipfile
from pathlib import Path

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import sorter  # noqa: E402

EXE = HERE / "target" / "release" / "sorter.exe"
ROW = re.compile(r"<row [^>]*>(.*?)</row>", re.S)
CELL = re.compile(r'<c r="([A-Z]+)\d+"[^>]*>(?:<v>|<is><t[^>]*>)(.*?)</', re.S)


def tree(root):
    out = {}
    for folder, _d, names in os.walk(sorter.long_path(root)):
        for n in names:
            if not n.startswith(("_индекс", "_отчёт")):
                p = os.path.join(folder, n)
                out[os.path.relpath(p, sorter.long_path(root))] = p
    return out


def report_rows(path):
    with zipfile.ZipFile(path) as z:
        xml = z.read("xl/worksheets/sheet1.xml").decode("utf-8")
    rows = [dict(CELL.findall(r)) for r in ROW.findall(xml)]
    for r in rows:  # тексты ошибок у двух языков разные, сам факт ошибки должен совпасть
        if r.get("B", "").startswith("ошибка"):
            r["B"] = "ошибка"
    return rows


def both(src, py, rs, dry):
    t = time.perf_counter()
    stats, rep = sorter.run(src, py, dry, progress=lambda *a: None)
    t_py = time.perf_counter() - t
    t = time.perf_counter()
    r = subprocess.run([EXE, "-i", src, "-o", rs] + (["--dry-run"] if dry else []), capture_output=True)
    t_rs = time.perf_counter() - t
    out = r.stdout.decode("utf-8")
    if r.returncode:
        raise SystemExit(out + r.stderr.decode("utf-8"))
    want = {k: v for k, v in stats.items() if not k.startswith("_")}
    got = {k: int(v) for k, v in re.findall(r"([^:,]+): (\d+)", re.search("Готово: (.*)", out)[1].strip())}
    got = {k.strip(): v for k, v in got.items()}
    swaps = [x.strip() for x in re.findall("^Заменено: (.*)$", out, re.M)]
    ok = want == got and swaps == stats["_замены"]
    print(f"{'пробный' if dry else 'обычный'} прогон, {Path(src).name}: Python {t_py:.1f} с, Rust {t_rs:.1f} с, "
          f"итоги {'совпали' if ok else 'РАЗНЫЕ'}", flush=True)
    print("   ", ", ".join(f"{k}: {v}" for k, v in want.items()), flush=True)
    if not ok:
        print("    Rust:", got, "\n    замены Python:", stats["_замены"][:5], "\n    замены Rust:  ", swaps[:5])
    if dry:
        a, b = report_rows(rep), report_rows(re.search("Отчёт: (.*)", out)[1].strip())
        diff = [(x, y) for x, y in zip(a, b) if x != y]
        print(f"    строк отчёта: {len(a)} и {len(b)}, разных: {len(diff)}", *diff[:5], sep="\n    ")
        ok = ok and not diff and len(a) == len(b)
    return ok


def compare_trees(py, rs):
    a, b = tree(py), tree(rs)
    only_a, only_b = sorted(set(a) - set(b)), sorted(set(b) - set(a))
    differ = [k for k in a if k in b and not filecmp.cmp(a[k], b[k], shallow=False)]
    print(f"    файлов: {len(a)} и {len(b)} (из них «Серия»: {sum(k.endswith('.txt') for k in a)}), "
          f"только у Python: {len(only_a)}, только у Rust: {len(only_b)}, разное содержимое: {len(differ)}", flush=True)
    for title, v in (("только у Python", only_a), ("только у Rust", only_b), ("разное", differ)):
        for k in v[:10]:
            print(f"      {title}: {k}")
    return not (only_a or only_b or differ)


def make_variants(lib, folder):
    """Изменённые копии книг: проверяют замену лучшим вариантом, другие издания и обрывки."""
    folder.mkdir()
    rnd = random.Random(7)
    books = [p for p in sorted(tree(lib).values()) if p.endswith(".fb2")]
    for i, p in enumerate(rnd.sample(books, min(400, len(books)))):
        raw = Path(p).read_bytes()
        kind = i % 5
        if kind == 0:  # без картинок
            raw = re.sub(rb"<binary\b.*?</binary>", b"", raw, flags=re.S)
        elif kind == 1:  # с лишней картинкой
            raw = raw.replace(b"</FictionBook>", b'<binary id="x">AAAA</binary></FictionBook>')
        elif kind == 2:  # другой год издания
            raw = re.sub(rb"<publish-info>.*?</publish-info>", b"", raw, flags=re.S).replace(
                b"</description>", b"<publish-info><publisher>Test</publisher><year>1999</year></publish-info></description>", 1)
        elif kind == 3:  # обрывок: первая половина текста
            a, b = raw.find(b"<body"), raw.rfind(b"</body>")
            cut = raw.find(b"</p>", (a + b) // 2)
            if 0 < a < cut < b:
                raw = raw[:cut + 4] + raw[b:]
        else:  # тот же текст, другие байты
            raw += b"\n"
        (folder / f"{i}.fb2").write_bytes(raw)


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    work = Path(sys.argv[1])
    work.mkdir(parents=True, exist_ok=True)
    if any(work.iterdir()):
        raise SystemExit("пробная папка должна быть пустой")
    py, rs = work / "python", work / "rust"
    ok = True
    for src in sys.argv[2:]:
        # прочитать заранее, чтобы второму не досталось преимущество
        for p in ([src] if os.path.isfile(src) else [x for x in Path(src).rglob("*") if x.is_file()]):
            with open(p, "rb") as f:
                while f.read(1 << 24):
                    pass
        ok &= both(src, py, rs, True)
        ok &= both(src, py, rs, False)
        ok &= compare_trees(py, rs)
    make_variants(py, work / "variants")
    for dry in (True, False, False):  # последний раз — повторный запуск, всё уже есть
        ok &= both(str(work / "variants"), py, rs, dry)
        ok &= compare_trees(py, rs)
    print("ВСЁ СОВПАЛО" if ok else "ЕСТЬ РАСХОЖДЕНИЯ")


if __name__ == "__main__":
    main()
