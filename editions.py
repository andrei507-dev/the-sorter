# -*- coding: utf-8 -*-
"""Поиск дубликатов: то же ли это издание книги и какой из вариантов лучше.

Кандидаты — книги библиотеки с тем же автором и названием. Дубликат — если
  * данные издания (издательство, год издания, переводчик) не противоречат друг другу
    (незаполненное поле противоречием не считается) и
  * сам текст в основном совпадает: у другого перевода или другого сборника
    с тем же названием текст другой, такие книги остаются обе.
Лучше тот вариант, где больше картинок, при равенстве — где больше текста. Но заметно
более короткий текст (ознакомительный фрагмент) полный вариант не вытесняет.
"""
import html
import re

import sorter

SAME_TEXT = 0.5     # доля общих отрывков, начиная с которой текст считаем тем же
SHORT_TEXT = 0.9    # вариант короче 90 % другого — неполный
SHINGLE = 4         # слов в отрывке

_PUB_NOISE = re.compile(r"\b(?:издательство|изд-во|издательский дом|изд|ид|литагент|ооо|оао|зао|ао)\b")


def norm(s):
    s = (s or "").lower().replace("ё", "е").replace("\u0301", "").replace("\u00ad", "")
    return " ".join(re.findall(r"\w+", s))


def book_key(author, title):
    return norm(author), norm(title)


def same_edition(a, b):
    """Не противоречат ли друг другу данные издания."""
    if a["pub_year"] and b["pub_year"] and a["pub_year"] != b["pub_year"]:
        return False
    pa, pb = (set(norm(_PUB_NOISE.sub(" ", x["publisher"].lower())).split()) for x in (a, b))
    if pa and pb and not (pa <= pb or pb <= pa):
        return False
    ta, tb = ({norm(t) for t in x["translators"]} for x in (a, b))
    return not (ta and tb and ta.isdisjoint(tb))


class Variant:
    """Один файл книги: данные издания, картинки и текст."""

    def __init__(self, raw, meta):
        self.meta = meta
        self.images = len(re.findall(rb"<(?:\w+:)?binary\b", raw))
        t = sorter.decode_head(re.sub(rb"<(?:\w+:)?binary\b.*?</(?:\w+:)?binary>", b"", raw, flags=re.S))
        m = re.search(r"<(?:\w+:)?body\b.*</(?:\w+:)?body>", t, re.S)
        words = norm(html.unescape(re.sub(r"<[^>]+>", " ", m.group(0) if m else ""))).split()
        self.length = sum(map(len, words))
        self.shingles = {hash(tuple(words[i:i + SHINGLE])) for i in range(len(words) - SHINGLE + 1)}

    def same_text(self, other):
        small = min(len(self.shingles), len(other.shingles))
        return small > 0 and len(self.shingles & other.shingles) / small >= SAME_TEXT

    def same_book(self, other):
        return same_edition(self.meta, other.meta) and self.same_text(other)

    def better_than(self, other):
        longest = max(self.length, other.length)
        if longest and min(self.length, other.length) / longest < SHORT_TEXT:
            return self.length > other.length
        return (self.images, self.length) > (other.images, other.length)
