# -*- coding: utf-8 -*-
"""Минимальная запись .xlsx без сторонних библиотек.

Excel открывает такой файл без вопросов: текст хранится как текст
(начальные нули не теряются), числа — как числа. Строки пишутся
по одной во временный файл, так что подходят и сотни тысяч строк.
"""
import os
import re
import tempfile
import zipfile
from xml.sax.saxutils import escape

_BAD_XML = re.compile(r"[\x00-\x08\x0b\x0c\x0e-\x1f]")


def _col(i):
    s = ""
    i += 1
    while i:
        i, r = divmod(i - 1, 26)
        s = chr(65 + r) + s
    return s


class XlsxWriter:
    def __init__(self, path, headers, widths=None, numeric=()):
        """numeric — номера столбцов, которые пишутся числами, если значение — целое."""
        self.path = str(path)
        self.ncols = len(headers)
        self.numeric = set(numeric)
        self.rows = 0
        fd, self.tmp = tempfile.mkstemp(suffix=".xml", dir=os.path.dirname(self.path) or None)
        self.f = os.fdopen(fd, "w", encoding="utf-8")
        cols = "".join(f'<col min="{i + 1}" max="{i + 1}" width="{w}" customWidth="1"/>'
                       for i, w in enumerate(widths or []))
        self.f.write('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
                     '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
                     '<sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" '
                     'activePane="bottomLeft" state="frozen"/></sheetView></sheetViews>'
                     + (f"<cols>{cols}</cols>" if cols else "") + "<sheetData>")
        self.writerow(headers, style=1)

    def writerow(self, values, style=0):
        self.rows += 1
        r = self.rows
        cells = []
        for i, v in enumerate(values):
            ref = f"{_col(i)}{r}"
            st = f' s="{style}"' if style else ""
            if v is None or v == "":
                continue
            sv = str(v)
            if style == 0 and i in self.numeric and sv.isdigit() and len(sv) < 15 and not sv.startswith("0"):
                cells.append(f'<c r="{ref}"{st}><v>{sv}</v></c>')
            else:
                sv = escape(_BAD_XML.sub("", sv))
                cells.append(f'<c r="{ref}" t="inlineStr"{st}><is><t xml:space="preserve">{sv}</t></is></c>')
        self.f.write(f'<row r="{r}">{"".join(cells)}</row>')

    def close(self):
        last = f"{_col(self.ncols - 1)}{max(self.rows, 1)}"
        self.f.write(f'</sheetData><autoFilter ref="A1:{last}"/></worksheet>')
        self.f.close()
        try:
            with zipfile.ZipFile(self.path, "w", zipfile.ZIP_DEFLATED) as z:
                z.writestr("[Content_Types].xml", CONTENT_TYPES)
                z.writestr("_rels/.rels", RELS)
                z.writestr("xl/workbook.xml", WORKBOOK)
                z.writestr("xl/_rels/workbook.xml.rels", WORKBOOK_RELS)
                z.writestr("xl/styles.xml", STYLES)
                z.write(self.tmp, "xl/worksheets/sheet1.xml")
        finally:
            os.remove(self.tmp)

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()


CONTENT_TYPES = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
</Types>"""

RELS = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"""

WORKBOOK = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="Отчёт" sheetId="1" r:id="rId1"/></sheets>
</workbook>"""

WORKBOOK_RELS = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"""

STYLES = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts>
<fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill>
<fill><patternFill patternType="solid"><fgColor rgb="FFDDEBF7"/></patternFill></fill></fills>
<borders count="1"><border/></borders>
<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
<xf numFmtId="0" fontId="1" fillId="2" borderId="0" xfId="0" applyFont="1" applyFill="1"/></cellXfs>
</styleSheet>"""
