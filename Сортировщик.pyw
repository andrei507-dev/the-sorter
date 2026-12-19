# -*- coding: utf-8 -*-
"""Окно сортировщика fb2. Запуск: двойной щелчок по файлу."""
import os
import re
import shutil
import queue
import time
import sys
import threading
import tkinter as tk
from pathlib import Path
from tkinter import colorchooser, filedialog, font as tkfont, messagebox, ttk

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import sorter  # noqa: E402
import library_index  # noqa: E402
import help_text  # noqa: E402
import subprocess  # noqa: E402

SETTINGS = HERE / "settings.txt"

# цвета по умолчанию (как в Pocket-TTS: фон полей, цвет текста, выделение)
VIEW_DEFAULTS = {"bg": "#ffffff", "fg": "#000000", "sel": "#cce4f7"}
COLOR_LABELS = {"bg": "Фон списков и текстовых полей", "fg": "Цвет обычного текста",
                "sel": "Фон выбранной строки"}
DEFAULT_FONT, MIN_FONT, MAX_FONT = 10, 8, 28


def load_settings():
    d = {"source": str(HERE / "input"), "library": str(HERE / "output")}
    if SETTINGS.exists():
        for line in SETTINGS.read_text(encoding="utf-8").splitlines():
            if "=" in line:
                k, v = line.split("=", 1)
                d[k.strip()] = v.strip()
    return d


def save_settings(d):
    """Дописывает значения к уже сохранённым настройкам."""
    cur = load_settings()
    cur.update({k: str(v) for k, v in d.items()})
    SETTINGS.write_text("\n".join(f"{k}={v}" for k, v in cur.items()), encoding="utf-8")


class App(tk.Tk):
    def __init__(self):
        super().__init__()
        self.title("Сортировщик fb2")
        icon = HERE / "icon.ico"
        if icon.exists():
            try:
                self.iconbitmap(default=str(icon))  # и для всех дочерних окон
            except tk.TclError:
                pass
        self.minsize(640, 420)
        s = load_settings()
        self.source = tk.StringVar(value=s["source"])
        self.library = tk.StringVar(value=s["library"])
        self.dry = tk.BooleanVar(value=False)
        saved = s.get("sections", "*")
        self.sections = None if saved == "*" else set(x for x in saved.split("|") if x)
        self.min_pages = tk.IntVar(value=int(s.get("min_pages", sorter.SMALL_PAGES)))
        self.status = tk.StringVar(value="Выберите, откуда брать книги и где библиотека.")
        self.q = queue.Queue()
        self.stop_flag = threading.Event()
        self.worker = None
        self.report = None
        self.view = {k: s.get(k, v) for k, v in VIEW_DEFAULTS.items()}
        self.font_size = int(s.get("font_size", DEFAULT_FONT))
        self._build()
        self._build_menu()
        self.apply_view()
        self._restore_window(s)
        self.protocol("WM_DELETE_WINDOW", self.on_close)

    # ---------------------------------------------------------- разметка
    def _build(self):
        pad = {"padx": 8, "pady": 4}
        self.disk = tk.StringVar()
        foot = ttk.Frame(self)
        foot.pack(side="bottom", fill="x")
        ttk.Label(foot, textvariable=self.disk, anchor="w", padding=(10, 2)).pack(side="left")
        # ход индексации виден на любой вкладке
        self.idx_status = tk.StringVar()
        self.idx_bar = ttk.Progressbar(foot, length=140)
        ttk.Label(foot, textvariable=self.idx_status, foreground="#1f5f99", padding=(4, 2)).pack(side="right", padx=(0, 10))
        ttk.Separator(self).pack(side="bottom", fill="x")
        self.nb = ttk.Notebook(self)
        self.nb.pack(fill="both", expand=True, padx=6, pady=6)
        self.library.trace_add("write", lambda *_: self.update_disk())
        self.update_disk()
        self.after(30000, self._disk_tick)
        f = ttk.Frame(self.nb, padding=10)
        self.nb.add(f, text="Сортировка")
        self.text_widgets = []
        self._build_search()
        self._build_genres()
        self._build_favorites()
        self.nb.bind("<<NotebookTabChanged>>", self.on_tab)
        f.columnconfigure(1, weight=1)

        ttk.Label(f, text="Откуда брать книги:").grid(row=0, column=0, sticky="w", **pad)
        ttk.Entry(f, textvariable=self.source).grid(row=0, column=1, sticky="ew", **pad)
        sb = ttk.Frame(f)
        sb.grid(row=0, column=2, **pad)
        ttk.Button(sb, text="Файл…", command=self.pick_file).pack(side="left")
        ttk.Button(sb, text="Папка…", command=self.pick_src_dir).pack(side="left", padx=(4, 0))

        ttk.Label(f, text="Где библиотека:").grid(row=1, column=0, sticky="w", **pad)
        ttk.Entry(f, textvariable=self.library).grid(row=1, column=1, sticky="ew", **pad)
        ttk.Button(f, text="Папка…", command=self.pick_lib).grid(row=1, column=2, sticky="w", **pad)

        ttk.Checkbutton(f, text="Пробный прогон: создать отчёт, книги не копировать",
                        variable=self.dry).grid(row=2, column=1, columnspan=2, sticky="w", **pad)
        pf = ttk.Frame(f)
        pf.grid(row=3, column=1, columnspan=2, sticky="w", **pad)
        ttk.Label(pf, text="Не брать книги короче").pack(side="left")
        ttk.Spinbox(pf, from_=0, to=100, width=4, textvariable=self.min_pages).pack(side="left", padx=4)
        ttk.Label(pf, text="стр. (0 — брать все), мусор не берётся всегда").pack(side="left")
        gf = ttk.Frame(f)
        gf.grid(row=4, column=1, columnspan=2, sticky="w", **pad)
        ttk.Label(gf, text="Какие жанры брать:").pack(side="left")
        self.sections_text = tk.StringVar()
        ttk.Label(gf, textvariable=self.sections_text, foreground="#1f5f99").pack(side="left", padx=6)
        ttk.Button(gf, text="Выбрать…", command=lambda: SectionsDialog(self)).pack(side="left")
        self._show_sections()

        bf = ttk.Frame(f)
        bf.grid(row=5, column=0, columnspan=3, sticky="ew", **pad)
        self.btn_start = ttk.Button(bf, text="Сортировать", command=self.start)
        self.btn_start.pack(side="left")
        self.btn_stop = ttk.Button(bf, text="Остановить", command=self.stop, state="disabled")
        self.btn_stop.pack(side="left", padx=6)
        self.btn_report = ttk.Button(bf, text="Открыть отчёт", command=self.open_report, state="disabled")
        self.btn_report.pack(side="right")
        ttk.Button(bf, text="Открыть библиотеку", command=self.open_lib).pack(side="right", padx=6)

        self.bar = ttk.Progressbar(f, mode="determinate")
        self.bar.grid(row=6, column=0, columnspan=3, sticky="ew", **pad)
        ttk.Label(f, textvariable=self.status).grid(row=7, column=0, columnspan=3, sticky="w", **pad)

        self.log = tk.Text(f, height=12, wrap="word", state="disabled")
        self.log.grid(row=8, column=0, columnspan=3, sticky="nsew", **pad)
        f.rowconfigure(8, weight=1)
        copy_menu(self.log, "Скопировать весь журнал")

    # ---------------------------------------------------------- поиск
    def _build_search(self):
        self.index = None          # индекс библиотеки (SQLite)
        self.books_lib = None      # для какой папки он открыт
        self.index_stale = False   # после сортировки индекс нужно обновить
        self.genres_stale = True   # список жанров ещё не показывали или он устарел
        self.query = tk.StringVar()
        f = ttk.Frame(self.nb, padding=10)
        self.nb.add(f, text="Поиск")
        self.search_tab = f
        f.columnconfigure(0, weight=1)
        f.rowconfigure(1, weight=1)

        top = ttk.Frame(f)
        top.grid(row=0, column=0, sticky="ew")
        ttk.Label(top, text="Автор, название или серия:").pack(side="left")
        e = ttk.Entry(top, textvariable=self.query)
        e.pack(side="left", fill="x", expand=True, padx=6)
        self.search_entry = e
        self.query.trace_add("write", lambda *_: self._schedule_search())
        ttk.Button(top, text="Обновить индекс", command=lambda: self.load_index(force=True)).pack(side="left")

        self.slist = BookList(f, self)
        self.slist.grid(row=1, column=0, sticky="nsew", pady=(6, 0))
        self.s_status = self.slist.status
        self._search_job = None

    def on_tab(self, _e=None):
        cur = self.nb.select()
        if cur == str(self.search_tab):
            self.load_index()
            self.search_entry.focus_set()
        elif cur == str(self.genre_tab):
            self.load_index()
            if self.genres_stale:
                self.refresh_genres(keep=True)
        elif cur == str(self.fav_tab):
            self.load_index()
            self.refresh_favorites()

    def load_index(self, force=False):
        lib = self.library.get().strip()
        if not os.path.isdir(lib):
            self.s_status.set("Папка библиотеки не найдена. Укажите её на вкладке «Сортировка».")
            return
        opened = self.index is not None and self.books_lib == lib
        if (opened and not force and not self.index_stale) or getattr(self, "_indexing", False):
            return
        # если индекс уже есть, искать можно сразу, пока он обновляется в фоне
        if not opened and os.path.exists(os.path.join(lib, library_index.INDEX_NAME)):
            self._open_index(lib)
            self._index_changed()
        if self.worker and self.worker.is_alive():
            return  # идёт сортировка, она сама обновляет индекс
        self._indexing = True
        self.index_stale = False
        self._idx_show("Проверяю библиотеку…")
        iq = queue.Queue()

        def work():
            try:
                # обновляем в отдельном соединении, поиск открывает своё
                idx = library_index.Index(lib)
                n = idx.update(progress=lambda i, t: iq.put(("p", i, t)))
                idx.close()
                iq.put(("done", n, None))
            except Exception as ex:
                iq.put(("err", str(ex), None))

        def poll():
            last = None
            try:
                while True:
                    m = iq.get_nowait()
                    if m[0] == "p":
                        last = m
                        continue
                    self._indexing = False
                    if m[0] == "err":
                        self._idx_show("Ошибка индекса: " + m[1], busy=False)
                    else:
                        if self.library.get().strip() == lib:
                            self._open_index(lib)
                            self._index_changed()
                        done = f"Индекс готов, книг: {m[1]}"
                        self._idx_show(done, busy=False)
                        self.after(10000, lambda: self.idx_status.get() == done and self.idx_status.set(""))
                    return
            except queue.Empty:
                pass
            if last:
                self._idx_show(f"Обновляю индекс для поиска: {last[1]} из {last[2]}", last[1], last[2])
            self.after(100, poll)

        threading.Thread(target=work, daemon=True).start()
        self.after(100, poll)

    def _idx_show(self, text, done=0, total=0, busy=True):
        """Сообщение об индексации внизу окна; полоска бегает, пока неизвестно, сколько книг."""
        self.idx_status.set(text)
        self.idx_bar.stop()
        if not busy:
            self.idx_bar.pack_forget()
            return
        if not self.idx_bar.winfo_manager():
            self.idx_bar.pack(side="right", padx=(4, 0))
        if total:
            self.idx_bar.configure(mode="determinate", maximum=total, value=done)
        else:
            self.idx_bar.configure(mode="indeterminate")
            self.idx_bar.start(15)

    def _index_changed(self):
        """Индекс открыт заново: обновляем то, что на экране; жанры — когда их откроют."""
        self.do_search()
        self.genres_stale = True
        if self.nb.select() == str(self.genre_tab):
            self.refresh_genres(keep=True)
        elif self.nb.select() == str(self.fav_tab):
            self.refresh_favorites()

    def _library_summary(self):
        """«В библиотеке N книг. 46,9 ГБ. …» — размер берётся готовым из индекса."""
        size = self.index.total_size()
        return (f"В библиотеке {self.index.count()} книг. "
                + (f"{gb(size)}. " if size is not None else "") + "Начните вводить запрос.")

    def _open_index(self, lib):
        old = self.index
        self.index, self.books_lib = library_index.Index(lib), lib
        if old:  # закрываем после открытия нового: последнее закрытие базы бывает долгим
            old.close()

    def _schedule_search(self):
        if self._search_job:
            self.after_cancel(self._search_job)
        self._search_job = self.after(250, self.do_search)

    def do_search(self):
        if self._search_job:  # отложенный поиск больше не нужен
            self.after_cancel(self._search_job)
        self._search_job = None
        if self.index is None:
            return
        q = self.query.get()
        books, total = self.index.search(q)
        self.slist.show(books)
        if q.strip():
            more = f" (показаны первые {len(books)})" if total > len(books) else ""
            self.s_status.set(f"Найдено: {total}{more}")
        else:
            self.s_status.set(self._library_summary())

    # ---------------------------------------------------------- жанры
    def _build_genres(self):
        self.genre = None      # выбранный раздел
        self.letter = None     # выбранная буква или None — все
        f = ttk.Frame(self.nb, padding=10)
        self.nb.add(f, text="Жанры")
        self.genre_tab = f
        f.columnconfigure(0, weight=1)

        top = ttk.Frame(f)
        top.grid(row=0, column=0, sticky="ew")
        self.genre_title = tk.StringVar(value="Выберите жанр в списке справа")
        ttk.Label(top, textvariable=self.genre_title, font="TkHeadingFont").pack(side="left")
        self.panel_btn = ttk.Button(top, text="Жанры ▸", width=10, command=self.toggle_genre_panel)
        self.panel_btn.pack(side="right")
        # строка букв: между заголовком и списком книг
        self.letters_bar = ttk.Frame(f)
        self.letters_bar.grid(row=1, column=0, sticky="ew", pady=(6, 0))
        self.gpw = ttk.PanedWindow(f, orient="horizontal")
        self.gpw.grid(row=2, column=0, sticky="nsew", pady=(6, 0))
        f.rowconfigure(1, weight=0)
        f.rowconfigure(2, weight=1)
        self.glist = BookList(self.gpw, self)
        # раздел и так виден в заголовке — столбец «Раздел» здесь не нужен
        self.glist.tree["displaycolumns"] = BookList.COLS[:-1]
        self.gpw.add(self.glist, weight=4)

        self.gpanel = ttk.Frame(self.gpw)
        lb_sb = ttk.Scrollbar(self.gpanel, orient="vertical")
        self.genre_lb = tk.Listbox(self.gpanel, activestyle="none", exportselection=False,
                                   yscrollcommand=lb_sb.set, width=28, borderwidth=0)
        lb_sb.configure(command=self.genre_lb.yview)
        self.genre_lb.pack(side="left", fill="both", expand=True)
        lb_sb.pack(side="left", fill="y")
        self.genre_lb.bind("<<ListboxSelect>>", self.on_genre)
        self.gpw.add(self.gpanel, weight=1)
        self.panel_shown = True
        self.panel_btn.configure(text="Жанры ▸")
        self.genres = []

    def toggle_genre_panel(self):
        if self.panel_shown:
            self.gpw.forget(self.gpanel)
            self.panel_btn.configure(text="◂ Жанры")
        else:
            self.gpw.add(self.gpanel, weight=1)
            self.panel_btn.configure(text="Жанры ▸")
        self.panel_shown = not self.panel_shown

    def refresh_genres(self, keep=False):
        if self.index is None:
            return
        self.genres_stale = False
        self.genres = self.index.sections()
        sel = self.genre
        self.genre_lb.delete(0, "end")
        for name, n in self.genres:
            self.genre_lb.insert("end", f"{name}  ({n})")
        names = [g for g, _ in self.genres]
        if sel in names:
            i = names.index(sel)
            self.genre_lb.selection_set(i)
            self.genre_lb.see(i)
            if keep:
                self.show_genre(sel, self.letter)

    def on_genre(self, _e=None):
        sel = self.genre_lb.curselection()
        if sel:
            self.show_genre(self.genres[sel[0]][0], None)

    def show_genre(self, genre, letter):
        self.genre, self.letter = genre, letter
        total = dict(self.genres).get(genre, 0)
        self._build_letters()
        books, n = self.index.by_section(genre, letter)
        self.glist.show(books)
        title = genre + (f" — {letter}" if letter else "")
        self.genre_title.set(f"{title}: {n} книг")
        more = (f"Показаны первые {len(books)} из {n}. Выберите букву, чтобы сузить список."
                if n > len(books) else f"Книг: {n}" + (f" из {total}" if letter else ""))
        self.glist.status.set(more)

    def _build_letters(self):
        for w in self.letters_bar.winfo_children():
            w.destroy()
        letters = self.index.letters(self.genre)

        def btn(text, value):
            on = value == self.letter
            b = tk.Label(self.letters_bar, text=text, padx=5, pady=1, cursor="hand2",
                         relief="solid" if on else "flat", borderwidth=1,
                         bg=self.view["sel"] if on else self.cget("bg"))
            b.bind("<Button-1>", lambda e: self.show_genre(self.genre, value))
            b.pack(side="left")

        btn("Все", None)
        for ch, _n in letters:
            btn(ch, ch)

    # ---------------------------------------------------------- избранное
    def _ensure_index(self):
        """Индекс для избранного: открываем без обновления, если он уже есть."""
        if self.index is None:
            lib = self.library.get().strip()
            if os.path.exists(os.path.join(lib, library_index.INDEX_NAME)):
                self._open_index(lib)
        return self.index

    def _build_favorites(self):
        f = ttk.Frame(self.nb, padding=10)
        self.nb.add(f, text="★ Избранное")
        self.fav_tab = f
        f.columnconfigure(0, weight=1)
        f.rowconfigure(0, weight=1)
        self.flist = BookList(f, self)
        self.flist.grid(row=0, column=0, sticky="nsew")

    def refresh_favorites(self):
        """Список избранного: последние отмеченные сверху."""
        if not self._ensure_index():
            self.flist.status.set("Библиотека ещё не прочитана. Откройте вкладку «Поиск».")
            return
        books = self.index.favorites()
        self.flist.show(books)
        self.flist.status.set(f"В избранном: {len(books)} книг" if books else
                              "В избранном пока пусто. Отметить книгу на вкладках «Поиск» и «Жанры»: "
                              "кнопка «☆ В избранное», правая кнопка мыши или клавиша Insert.")

    def show_favorites(self):
        self.nb.select(self.fav_tab)

    def book_path(self, b):
        return os.path.join(self.books_lib, b["path"])

    def open_path(self, b):
        p = self.book_path(b)
        try:
            os.startfile(p)
        except OSError:
            messagebox.showinfo("Сортировщик", "Не нашлась программа для открытия fb2. "
                                               "Книга лежит здесь:\n" + p)

    # ---------------------------------------------------------- место на диске
    def _disk_of(self, path):
        """Ближайшая существующая папка на пути и данные о её диске."""
        p = Path(os.path.abspath(path or "."))
        while not p.exists() and p != p.parent:
            p = p.parent
        return p, shutil.disk_usage(p)

    def update_disk(self):
        try:
            p, du = self._disk_of(self.library.get().strip())
            drive = p.drive or p.anchor
            self.disk.set(f"Библиотека на диске {drive}  свободно {gb(du.free)} из {gb(du.total)}")
        except OSError:
            self.disk.set("Свободное место: не удалось узнать")

    def _disk_tick(self):
        self.update_disk()
        self.after(30000, self._disk_tick)  # раз в полминуты

    # ---------------------------------------------------------- выбор жанров
    def _show_sections(self):
        if self.sections is None:
            self.sections_text.set("все")
        elif not self.sections:
            self.sections_text.set("ни одного — выберите хотя бы один")
        else:
            names = [n for n in sorter.all_sections() if n in self.sections]
            text = ", ".join(names[:3]) + (f" и ещё {len(names) - 3}" if len(names) > 3 else "")
            self.sections_text.set(text)

    def set_sections(self, chosen):
        """chosen — множество выбранных разделов; все отмечены — значит «все»."""
        self.sections = None if set(sorter.all_sections()) <= chosen else chosen
        save_settings({"sections": "*" if self.sections is None else "|".join(sorted(self.sections))})
        self._show_sections()

    # ---------------------------------------------------------- вид
    def _build_menu(self):
        # «Вид» и «Справка» — справа в строке вкладок, отдельной строки меню нет
        bar = ttk.Frame(self)
        self.help_win = None
        self.help_btn = ttk.Button(bar, text="Справка", width=9, command=self.show_help)
        self.help_btn.pack(side="right")
        self.bind_all("<Control-KeyPress>", layout_hotkeys)
        for cls in ("TEntry", "TSpinbox"):  # все поля ввода, в том числе в окнах настроек
            self.bind_class(cls, "<Button-3>", entry_menu)
        self.bind_all("<F1>", lambda e: self.show_help())
        self.view_btn = ttk.Menubutton(bar, text="Вид")
        self.view_btn.pack(side="right", padx=(0, 4), fill="y")
        vm = tk.Menu(self.view_btn, tearoff=False)
        self.view_btn["menu"] = vm
        vm.add_command(label="Цвета…", command=self.edit_colors)
        vm.add_separator()
        vm.add_command(label="Крупнее шрифт", accelerator="Ctrl++", command=lambda: self.set_font(self.font_size + 1))
        vm.add_command(label="Мельче шрифт", accelerator="Ctrl+-", command=lambda: self.set_font(self.font_size - 1))
        vm.add_command(label="Обычный размер", accelerator="Ctrl+0", command=lambda: self.set_font(DEFAULT_FONT))
        bar.place(in_=self.nb, relx=1.0, x=-2, y=0, anchor="ne")
        for keys, step in ((("<Control-plus>", "<Control-equal>", "<Control-KP_Add>"), 1),
                           (("<Control-minus>", "<Control-KP_Subtract>"), -1)):
            for k in keys:
                self.bind_all(k, lambda e, d=step: self.set_font(self.font_size + d))
        self.bind_all("<Control-Key-0>", lambda e: self.set_font(DEFAULT_FONT))
        self.bind_all("<Control-MouseWheel>", lambda e: self.set_font(self.font_size + (1 if e.delta > 0 else -1)))

    def set_font(self, size):
        self.font_size = max(MIN_FONT, min(MAX_FONT, size))
        save_settings({"font_size": self.font_size})
        self.apply_view()

    def apply_view(self):
        """Размер шрифта — на всё окно, цвета — на списки и текстовые поля."""
        for name in ("TkDefaultFont", "TkTextFont", "TkHeadingFont", "TkMenuFont", "TkFixedFont"):
            tkfont.nametofont(name).configure(size=self.font_size)
        bg, fg, sel = self.view["bg"], self.view["fg"], self.view["sel"]
        st = ttk.Style(self)
        line = tkfont.nametofont("TkDefaultFont").metrics("linespace")
        st.configure("Treeview", background=bg, fieldbackground=bg, foreground=fg, rowheight=line + 6)
        st.map("Treeview", background=[("selected", sel)], foreground=[("selected", fg)])
        # поля ввода Windows всегда рисует белыми, поэтому и текст в них обычный:
        # светлый текст тёмной схемы на белом был бы не виден
        for t in [self.log] + self.text_widgets:
            t.configure(bg=bg, fg=fg, insertbackground=fg, selectbackground=sel, selectforeground=fg)
        self.genre_lb.configure(bg=bg, fg=fg, selectbackground=sel, selectforeground=fg)
        if getattr(self, "genre", None) and self.index:
            self._build_letters()  # перекрасить выбранную букву

        if self.help_win:
            self.help_win.restyle()

    def show_help(self):
        """Справка открывается отдельным окном на разделе текущей вкладки."""
        topic = self.nb.tab(self.nb.select(), "text").replace("★", "").strip()
        if self.help_win:
            self.help_win.deiconify()
            self.help_win.lift()
            self.help_win.focus_set()
        else:
            self.help_win = HelpWindow(self, topic)

    def edit_colors(self):
        ColorsDialog(self)

    # ---------------------------------------------------------- выбор путей
    def pick_file(self):
        p = filedialog.askopenfilename(title="Архив или книга",
                                       filetypes=[("Книги и архивы", "*.zip *.fb2"), ("Все файлы", "*.*")])
        if p:
            self.source.set(os.path.normpath(p))

    def pick_src_dir(self):
        p = filedialog.askdirectory(title="Папка с книгами и архивами")
        if p:
            self.source.set(os.path.normpath(p))

    def pick_lib(self):
        p = filedialog.askdirectory(title="Папка библиотеки (можно создать новую)")
        if p:
            self.library.set(os.path.normpath(p))

    def open_lib(self):
        p = self.library.get()
        if os.path.isdir(p):
            os.startfile(p)
        else:
            messagebox.showinfo("Сортировщик", "Такой папки пока нет.")

    def open_report(self):
        if self.report and os.path.exists(self.report):
            os.startfile(self.report)

    def write(self, text):
        self.log.configure(state="normal")
        self.log.insert("end", text + "\n")
        self.log.see("end")
        self.log.configure(state="disabled")

    # ---------------------------------------------------------- запуск
    def start(self):
        src, lib = self.source.get().strip(), self.library.get().strip()
        if not os.path.exists(src):
            messagebox.showerror("Сортировщик", "Источник не найден:\n" + src)
            return
        if not lib:
            messagebox.showerror("Сортировщик", "Укажите папку библиотеки.")
            return
        if os.path.abspath(lib).lower().startswith(os.path.abspath(src).lower().rstrip(os.sep) + os.sep) or \
                os.path.abspath(lib).lower() == os.path.abspath(src).lower():
            messagebox.showerror("Сортировщик", "Библиотека не может лежать внутри папки с источником.")
            return
        if not os.path.isdir(lib):
            if not messagebox.askyesno("Сортировщик", f"Папки нет. Создать библиотеку здесь?\n{lib}"):
                return
        try:
            pages = max(0, int(self.min_pages.get()))
        except (tk.TclError, ValueError):
            pages = sorter.SMALL_PAGES
        save_settings({"source": src, "library": lib, "min_pages": pages})

        self.job = (src, lib, self.dry.get(), pages, self.sections)  # галочку могут переключить во время работы
        self.run_dry = self.job[2]
        self.stop_flag.clear()
        self.stopping = False
        self.started = time.monotonic()
        self.btn_start.configure(state="disabled")
        self.btn_stop.configure(state="normal")
        self._bar_busy(True)
        self.status.set("Просматриваю источник…")
        self._run_thread(self._scan, src)
        self.after(100, self._poll)

    def _run_thread(self, target, *args):
        self.worker = threading.Thread(target=target, args=args, daemon=True)
        self.worker.start()

    def _bar_busy(self, on):
        """Бегущая полоска, пока неизвестно, сколько всего работы."""
        self.bar.stop()
        self.bar.configure(mode="indeterminate" if on else "determinate", value=0)
        if on:
            self.bar.start(15)

    def _scan(self, src):
        """Обход источника в фоне: по сети он может идти долго."""
        try:
            source = sorter.Source(src)
            done = source.scan(progress=lambda *a: self.q.put(("s",) + a), stop=self.stop_flag.is_set)
            self.q.put(("scanned", source if done else None))
        except Exception as e:
            self.q.put(("error", str(e), None))

    def _scanned(self, source):
        """Источник просмотрен: проверяем место и начинаем сортировку. False — не начали."""
        src, lib, dry, pages, sections = self.job
        if source is None:
            self.status.set("Остановлено во время просмотра источника. Книги не копировались.")
            return False
        if source.books == 0:
            self.status.set("Книг не найдено.")
            text = "В источнике не нашлось книг fb2 или fb2.zip."
            if source.errors:
                text += "\n\nНе удалось прочитать папок: " + str(len(source.errors)) + ", список в журнале."
                self.write("Не удалось прочитать:\n" + "\n".join(source.errors[:50]) + "\n")
            messagebox.showinfo("Сортировщик", text)
            return False
        need = source.size
        if not dry:
            try:
                free = self._disk_of(lib)[1].free
            except OSError:
                free = None
            if free is not None and need * 1.05 > free:
                if not messagebox.askyesno(
                        "Сортировщик",
                        f"Места может не хватить.\nКниги займут до {gb(need)}, "
                        f"а свободно {gb(free)}.\n\nВсё равно начать?"):
                    self.status.set("Отменено: мало места на диске.")
                    return False
        self.write(f"Источник: {src}\nБиблиотека: {lib}\nКниг найдено: {source.books}\n"
                   f"Размер в распакованном виде (вместе с мусором): {gb(need)}"
                   + ("\nПробный прогон, книги не копируются." if dry else "")
                   + ("" if sections is None else "\nБерём жанры: " + ", ".join(sorted(sections))))
        self.total, self.need = source.books, need or 1
        self.started = time.monotonic()
        self._run_thread(self._work, source)
        return True

    def _idle(self):
        self._bar_busy(False)
        self.btn_start.configure(state="normal")
        self.btn_stop.configure(state="disabled")

    def _work(self, source):
        src, lib, dry, pages, sections = self.job
        try:
            if getattr(self, "_indexing", False):
                self.q.put(("i", None, None))
            while getattr(self, "_indexing", False) and not self.stop_flag.is_set():
                time.sleep(0.2)  # «Поиск» уже обновляет индекс, двум обновлениям сразу нельзя
            stats, report = sorter.run(src, lib, dry,
                                       indexing=lambda i, t: self.q.put(("i", i, t)),
                                       progress=lambda n, name, done: self.q.put(("p", n, name, done)),
                                       stop=self.stop_flag.is_set, min_pages=pages, sections=sections,
                                       source=source)
            self.q.put(("done", stats, report))
        except Exception as e:
            self.q.put(("error", str(e), None))

    def _poll(self):
        last = seen = None
        try:
            while True:
                msg = self.q.get_nowait()
                if msg[0] == "p":
                    last = msg
                elif msg[0] == "s":
                    seen = msg
                elif msg[0] == "scanned":
                    seen = None
                    if not self._scanned(msg[1]):
                        self._idle()
                        return
                elif msg[0] == "i":
                    self.started = time.monotonic()  # время сортировки считаем после проверки
                    if not self.stopping:
                        self.status.set("Жду, пока обновится индекс (ход виден внизу окна)…" if msg[1] is None else
                                        "Проверяю, какие книги уже есть в библиотеке…"
                                        + (f" {msg[1]} из {msg[2]} новых" if msg[2] else ""))
                else:
                    self._finish(msg)
                    return
        except queue.Empty:
            pass
        if seen and not self.stopping:
            sec = round(time.monotonic() - self.started)
            self.status.set(f"Просматриваю источник: папок {seen[1]}, найдено книг {seen[2]} ({gb(seen[3])}), "
                            f"прошло {sec // 60}:{sec % 60:02d}")
        if last:
            if str(self.bar["mode"]) == "indeterminate":
                self._bar_busy(False)
                self.bar.configure(maximum=self.total)
            self.bar.configure(value=last[1])
            if self.stopping:
                pass  # не затираем «Останавливаю…»
            elif not last[2]:
                self.status.set("Книги разложены, обновляю списки серий…")
            else:
                self.status.set(f"{last[1]} из {self.total}{self._eta(last[3])} · {Path(last[2]).name}")
        self.after(100, self._poll)

    def _finish(self, msg):
        self._idle()
        if msg[0] == "error":
            self.status.set("Ошибка.")
            self.write("Ошибка: " + msg[1])
            messagebox.showerror("Сортировщик", msg[1])
            return
        stats, self.report = msg[1], msg[2]  # отчёт есть только у пробного прогона
        dry = self.run_dry
        copied = "Было бы скопировано" if dry else "Скопировано"
        self.update_disk()
        if not dry and (stats["скопировано"] or stats["заменено лучшим вариантом"]):
            self.index_stale = True
            self.load_index()  # сразу, в фоне: ход виден внизу окна
        self.bar.configure(maximum=self.total, value=stats["всего"])
        summary = ", ".join(f"{k}: {v}" for k, v in stats.items() if not k.startswith("_"))
        if dry:
            summary = summary.replace("скопировано:", "было бы скопировано:", 1)
            summary = summary.replace("заменено лучшим", "было бы заменено лучшим", 1)
        word = "Остановлено" if stats.get("прервано") else "Готово"
        sec = time.monotonic() - self.started
        spent = f"{round(sec / 60)} мин" if sec >= 60 else f"{round(sec)} с"
        self.status.set(f"{word}. {copied} книг: {stats['скопировано']} из {stats['всего']} просмотренных, "
                        f"заняло {spent}.")
        self.write(f"{word}. {summary}\n"
                   + ("Займёт в библиотеке: " if dry else "Фактический размер в библиотеке: ")
                   + f"{gb(stats['_байт скопировано'])} "
                   f"(обработано {gb(stats['_байт всего'])}, из них мусор и короткие: {gb(stats['_байт пропущено'])})\n"
                   + (f"Отчёт: {self.report}\n" if self.report else ""))
        swaps = stats["_замены"]
        if swaps:
            self.write(("Были бы заменены" if dry else "Заменены") + " лучшим вариантом:\n" + "\n".join(swaps[:50])
                       + (f"\n…и ещё {len(swaps) - 50}" if len(swaps) > 50 else "") + "\n")
        errors = stats["_ошибки"]
        if errors:  # отчёта при обычной сортировке нет, поэтому ошибки показываем здесь
            self.write("Не удалось обработать:\n" + "\n".join(errors[:50])
                       + (f"\n…и ещё {len(errors) - 50}" if len(errors) > 50 else "") + "\n")
        self.btn_report.configure(state="normal" if self.report else "disabled")
        stopped = stats.get("прервано")
        title = ("Пробный прогон" if dry else "Сортировка") + \
                ((" остановлен" if dry else " остановлена") if stopped else (" завершён" if dry else " завершена"))
        text = f"{title}.\n\nПросмотрено книг: {stats['всего']}\n{copied}: {stats['скопировано']}"
        if swaps:
            text += f"\n{'Было бы заменено' if dry else 'Заменено'} лучшим вариантом: {len(swaps)}"
        if stats["такое издание уже есть"]:
            text += f"\nТакое издание уже есть: {stats['такое издание уже есть']}"
        if stopped:
            text += (f"\nУже было в библиотеке: {stats['уже в библиотеке']}"
                     f"\nПропущено (мусор и короткие): {stats['пропущено (мусор и короткие)']}")
            if not dry:
                text += ("\n\nУже разложенные книги остаются на месте. При следующем запуске "
                         "они будут пропущены.")
        if stats["ошибок"]:
            text += f"\n\nОшибок: {stats['ошибок']}, список в журнале."
        messagebox.showinfo(title, text)

    def _eta(self, done):
        """« · осталось примерно N мин» по объёму уже обработанного."""
        spent = time.monotonic() - self.started
        if spent < 10 or done <= 0:
            return " · считаю, сколько осталось…"
        left = (self.need - done) * spent / done
        if left < 60:
            return " · осталось меньше минуты"
        m = round(left / 60)
        return f" · осталось примерно {m // 60} ч {m % 60} мин" if m >= 60 else f" · осталось примерно {m} мин"

    def stop(self):
        self.stopping = True
        self.stop_flag.set()
        self.status.set("Останавливаю после текущей книги…")

    def on_close(self):
        if self.worker and self.worker.is_alive():
            if not messagebox.askyesno("Сортировщик", "Сортировка ещё идёт. Остановить и выйти?"):
                return
            self.stop_flag.set()
            self.worker.join(timeout=5)
        self._save_window()
        if self.index:
            self.index.close()
        self.destroy()

    # ---------------------------------------------------------- положение окна
    def _restore_window(self, s):
        """Размер, место, «на весь экран», вкладка и панель жанров — как при закрытии."""
        self._normal_geom = None
        geom = s.get("geometry", "")
        m = re.fullmatch(r"(\d+)x(\d+)\+?(-?\d+)\+?(-?\d+)", geom)
        if m and self._on_screen(*(int(v) for v in m.groups())):
            self.geometry(geom)
            self._normal_geom = geom
        if s.get("zoomed") == "1":
            self.state("zoomed")
        try:
            self.nb.select(int(s.get("tab", 0)))
        except (tk.TclError, ValueError):
            pass
        if s.get("genre_panel") == "0" and self.panel_shown:
            self.toggle_genre_panel()
        self.bind("<Configure>", self._remember_normal, add="+")

    def _remember_normal(self, e):
        if e.widget is self and self.state() == "normal":
            self._normal_geom = self.geometry()

    @staticmethod
    def _on_screen(w, h, x, y):
        """Окно хотя бы частично видно на мониторах (монитор могли отключить)."""
        try:
            import ctypes
            gm = ctypes.windll.user32.GetSystemMetrics
            vx, vy, vw, vh = gm(76), gm(77), gm(78), gm(79)  # весь виртуальный экран
        except (AttributeError, OSError):
            return True
        return w >= 300 and h >= 200 and vx - w + 100 <= x <= vx + vw - 100 and vy - 10 <= y <= vy + vh - 100

    def _save_window(self):
        zoomed = self.state() == "zoomed"
        geom = self._normal_geom if zoomed else self.geometry()
        tabs = self.nb.tabs()
        data = {"zoomed": "1" if zoomed else "0",
                "tab": tabs.index(self.nb.select()) if self.nb.select() in tabs else 0,
                "genre_panel": "1" if self.panel_shown else "0"}
        if geom:
            data["geometry"] = geom
        try:
            save_settings(data)
        except OSError:
            pass


def copy_menu(text, whole=None):
    """Копирование из поля «только для чтения»: Ctrl+C, Ctrl+A и меню правой кнопки.
    whole — подпись пункта «скопировать всё содержимое»."""
    def put(s):
        if s.strip():
            text.clipboard_clear()
            text.clipboard_append(s)

    def selected():
        return text.get("sel.first", "sel.last") if text.tag_ranges("sel") else ""

    def select_all(_e=None):
        text.tag_add("sel", "1.0", "end-1c")
        return "break"

    def menu(e):
        text.focus_set()
        m = tk.Menu(text, tearoff=False)
        m.add_command(label="Копировать", accelerator="Ctrl+C", command=lambda: put(selected()),
                      state="normal" if selected() else "disabled")
        m.add_command(label="Выделить всё", accelerator="Ctrl+A", command=select_all)
        if whole:
            m.add_separator()
            m.add_command(label=whole, command=lambda: put(text.get("1.0", "end-1c")))
        m.tk_popup(e.x_root, e.y_root)

    # такое поле само не получает фокус по щелчку, и Ctrl+C до него не доходит
    text.bind("<Button-1>", lambda e: text.focus_set(), add="+")
    text.bind("<<Copy>>", lambda e: (put(selected()), "break")[1])
    text.bind("<<SelectAll>>", select_all)
    text.bind("<Button-3>", menu)


def entry_menu(e):
    """Меню правой кнопки в поле ввода: вырезать, копировать, вставить."""
    w = e.widget
    w.focus_set()
    try:
        can_paste = bool(w.clipboard_get())
    except tk.TclError:  # в буфере не текст или он пуст
        can_paste = False

    def item(label, event, key, on):
        m.add_command(label=label, accelerator=key, state="normal" if on else "disabled",
                      command=lambda: w.event_generate(event))

    m = tk.Menu(w, tearoff=False)
    marked, filled = bool(w.selection_present()), bool(w.get())
    item("Вырезать", "<<Cut>>", "Ctrl+X", marked)
    item("Копировать", "<<Copy>>", "Ctrl+C", marked)
    item("Вставить", "<<Paste>>", "Ctrl+V", can_paste)
    m.add_separator()
    item("Выделить всё", "<<SelectAll>>", "Ctrl+A", filled)
    m.add_command(label="Очистить", command=lambda: w.delete(0, "end"), state="normal" if filled else "disabled")
    m.tk_popup(e.x_root, e.y_root)
    return m


def layout_hotkeys(e):
    """Ctrl+C, V, X, A при русской раскладке: Tk узнаёт их только в латинской."""
    event = {67: "<<Copy>>", 86: "<<Paste>>", 88: "<<Cut>>", 65: "<<SelectAll>>"}.get(e.keycode)
    if event and e.keysym.lower() not in "cvxa":
        e.widget.event_generate(event)


def gb(n):
    """Байты в «12,3 ГБ» / «850 МБ»."""
    if n >= 1024 ** 3:
        return f"{n / 1024 ** 3:.1f} ГБ".replace(".", ",")
    return f"{n / 1024 ** 2:.0f} МБ"


class BookList(ttk.Frame):
    """Список книг с аннотацией и кнопками: общий для «Поиска», «Жанров» и «Избранного»."""
    COLS = ("fav", "author", "title", "year", "pages", "series", "section")
    TITLES = ("★", "Автор", "Название", "Год", "Стр.", "Серия", "Раздел")
    WIDTHS = (30, 180, 260, 50, 50, 160, 150)

    def __init__(self, parent, app):
        super().__init__(parent)
        self.app = app
        self.found, self.favs = [], set()
        self.sort_col, self.sort_rev = None, False
        self.status = tk.StringVar()
        self.col_titles = dict(zip(self.COLS, self.TITLES))
        self.columnconfigure(0, weight=1)
        self.rowconfigure(0, weight=1)

        pw = ttk.PanedWindow(self, orient="vertical")
        pw.grid(row=0, column=0, sticky="nsew")
        tf = ttk.Frame(pw)
        self.tree = ttk.Treeview(tf, columns=self.COLS, show="headings", selectmode="browse")
        for c, w in zip(self.COLS, self.WIDTHS):
            self.tree.heading(c, text=self.col_titles[c], command=lambda c=c: self.sort_by(c))
            self.tree.column(c, width=w, stretch=(c in ("author", "title", "series")))
        sb = ttk.Scrollbar(tf, orient="vertical", command=self.tree.yview)
        self.tree.configure(yscrollcommand=sb.set)
        self.tree.pack(side="left", fill="both", expand=True)
        sb.pack(side="left", fill="y")
        self.tree.bind("<<TreeviewSelect>>", self.on_select)
        self.tree.bind("<Double-1>", lambda e: self.open_book())
        self.tree.bind("<Return>", lambda e: self.open_book())
        self.tree.bind("<Button-3>", self.context_menu)
        self.tree.bind("<Insert>", lambda e: self.toggle_fav())
        pw.add(tf, weight=3)
        self.ann = tk.Text(pw, height=7, wrap="word", state="disabled", font="TkTextFont", padx=6, pady=4)
        pw.add(self.ann, weight=1)
        app.text_widgets.append(self.ann)
        copy_menu(self.ann)

        self.bottom = bot = ttk.Frame(self)
        bot.grid(row=1, column=0, sticky="ew", pady=(6, 0))
        ttk.Label(bot, textvariable=self.status).pack(side="left")
        ttk.Button(bot, text="Показать в папке", command=self.show_in_folder).pack(side="right")
        self.fav_btn = ttk.Button(bot, text="☆ В избранное", command=self.toggle_fav, width=20)
        self.fav_btn.pack(side="right", padx=(0, 6))
        ttk.Button(bot, text="Открыть книгу", command=self.open_book).pack(side="right", padx=6)

    def show(self, books):
        self.found = list(books)
        self.favs = self.app.index.fav_paths() if self.app.index else set()
        self.sort_col, self.sort_rev = None, False
        for c, t in self.col_titles.items():
            self.tree.heading(c, text=t)
        self._fill()

    def _fill(self):
        self.tree.delete(*self.tree.get_children())
        self._set_ann("")
        self._fill_part(0, self.found)
        if self.found:
            self.tree.selection_set("0")
            self.tree.see("0")
        else:
            self.on_select()

    def _fill_part(self, start, books):
        """Длинный список добавляется порциями, чтобы окно не замирало."""
        if books is not self.found or start != len(self.tree.get_children()):
            return  # список уже сменился
        for i, b in enumerate(books[start:start + 500], start):
            series = f"{b['series']} {b['num']}".strip() if b["series"] else ""
            pages = f"~{b['pages']}" if b.get("pages") else ""
            self.tree.insert("", "end", iid=str(i),
                             values=("★" if b["path"] in self.favs else "", b["author"], b["title"],
                                     b["year"], pages, series, b["section"]))
        if start + 500 < len(books):
            self.after(10, self._fill_part, start + 500, books)

    def sort_by(self, col):
        """Щелчок по заголовку: сортировка, повторный щелчок — в обратном порядке."""
        self.sort_rev = not self.sort_rev if self.sort_col == col else False
        self.sort_col = col
        key = {"pages": lambda b: b.get("pages") or 0,
               "fav": lambda b: b["path"] in self.favs,
               "year": lambda b: int(b["year"]) if b["year"].isdigit() else 0,
               "series": lambda b: (b["series"].lower(), int(b["num"]) if b["num"].isdigit() else 0)}.get(
            col, lambda b: (b[col] or "").lower())
        self.found = sorted(self.found, key=key, reverse=self.sort_rev)
        for c, t in self.col_titles.items():
            self.tree.heading(c, text=t + ((" ▼" if self.sort_rev else " ▲") if c == col else ""))
        self._fill()

    def _set_ann(self, text):
        self.ann.configure(state="normal")
        self.ann.delete("1.0", "end")
        self.ann.insert("1.0", text)
        self.ann.configure(state="disabled")

    def current(self):
        sel = self.tree.selection()
        return self.found[int(sel[0])] if sel else None

    def on_select(self, _e=None):
        b = self.current()
        if b:
            head = f"{b['author']} — {b['title']}" + (f" ({b['year']})" if b["year"] else "")
            self._set_ann(head + "\n\n" + (b["annotation"] or "Аннотации нет.") + "\n\nФайл: " + b["path"])
        self.fav_btn.configure(text="★ Убрать из избранного" if b and b["path"] in self.favs else "☆ В избранное")

    def toggle_fav(self):
        b = self.current()
        if not b or not self.app.index:
            return
        sel = self.tree.selection()[0]
        if self.app.index.toggle_fav(b["path"]):
            self.favs.add(b["path"])
        else:
            self.favs.discard(b["path"])
        self.tree.set(sel, "fav", "★" if b["path"] in self.favs else "")
        self.on_select()

    def context_menu(self, e):
        row = self.tree.identify_row(e.y)
        if not row:
            return
        self.tree.selection_set(row)
        b = self.current()
        m = tk.Menu(self, tearoff=False)
        m.add_command(label="Открыть книгу", command=self.open_book)
        m.add_command(label="Показать в папке", command=self.show_in_folder)
        m.add_separator()
        m.add_command(label="Убрать из избранного" if b["path"] in self.favs else "Добавить в избранное",
                      command=self.toggle_fav)
        m.tk_popup(e.x_root, e.y_root)

    def open_book(self):
        b = self.current()
        if b:
            self.app.open_path(b)

    def show_in_folder(self):
        b = self.current()
        if b:
            subprocess.Popen(["explorer", "/select,", self.app.book_path(b)])


class SectionsDialog(tk.Toplevel):
    """Галочки по разделам: какие жанры брать в библиотеку при сортировке."""

    def __init__(self, app):
        super().__init__(app)
        self.app = app
        self.title("Какие жанры брать")
        self.transient(app)
        self.resizable(False, False)
        f = ttk.Frame(self, padding=12)
        f.pack(fill="both", expand=True)
        ttk.Label(f, text="В библиотеку попадут только книги отмеченных разделов.\n"
                          "Остальные не извлекаются, в отчёте они помечены «жанр не выбран».").grid(
            row=0, column=0, columnspan=2, sticky="w", pady=(0, 8))
        names = sorter.all_sections()
        self.vars = {}
        half = (len(names) + 1) // 2
        for i, n in enumerate(names):
            v = tk.BooleanVar(value=app.sections is None or n in app.sections)
            label = {"_Без описания": "Без описания (битые файлы)",
                     "Проверить": "Проверить (странный автор)",
                     "Иностранные": "Иностранные (не на русском)"}.get(n, n)
            ttk.Checkbutton(f, text=label, variable=v).grid(row=1 + i % half, column=i // half, sticky="w",
                                                            padx=(0, 18), pady=1)
            self.vars[n] = v
        bf = ttk.Frame(f)
        bf.grid(row=2 + half, column=0, columnspan=2, sticky="ew", pady=(10, 0))
        ttk.Button(bf, text="Все", command=lambda: self.set_all(True)).pack(side="left")
        ttk.Button(bf, text="Ни одного", command=lambda: self.set_all(False)).pack(side="left", padx=4)
        ttk.Button(bf, text="Отмена", command=self.destroy).pack(side="right")
        ttk.Button(bf, text="Применить", command=self.ok).pack(side="right", padx=4)
        self.grab_set()

    def set_all(self, value):
        for v in self.vars.values():
            v.set(value)

    def ok(self):
        chosen = {n for n, v in self.vars.items() if v.get()}
        if not chosen:
            messagebox.showwarning("Какие жанры брать", "Отметьте хотя бы один раздел.", parent=self)
            return
        self.app.set_sections(chosen)
        self.destroy()


class HelpWindow(tk.Toplevel):
    """Справка: слева разделы, справа текст. Не мешает работать с главным окном."""

    def __init__(self, app, topic):
        super().__init__(app)
        self.app = app
        self.title("Справка — Сортировщик fb2")
        # не больше экрана, рядом с главным окном
        w, h = min(900, self.winfo_screenwidth() - 80), min(640, self.winfo_screenheight() - 120)
        self.geometry(f"{w}x{h}+{max(app.winfo_rootx() + 40, 0)}+{max(app.winfo_rooty() + 20, 0)}")
        self.minsize(480, 300)
        self.h1, self.h2 = tkfont.Font(self), tkfont.Font(self)
        self.pw = pw = ttk.PanedWindow(self, orient="horizontal")
        pw.pack(fill="both", expand=True, padx=8, pady=8)
        self.names = [n for n, _ in help_text.TOPICS]
        self.lb = tk.Listbox(pw, activestyle="none", exportselection=False, width=22, borderwidth=0)
        self.lb.insert("end", *self.names)
        self.lb.bind("<<ListboxSelect>>", lambda e: self.show())
        pw.add(self.lb, weight=0)
        tf = ttk.Frame(pw)
        sb = ttk.Scrollbar(tf, orient="vertical")
        self.text = tk.Text(tf, wrap="word", state="disabled", font="TkTextFont", padx=16, pady=10,
                            borderwidth=0, yscrollcommand=sb.set)
        copy_menu(self.text)
        sb.configure(command=self.text.yview)
        sb.pack(side="right", fill="y")
        self.text.pack(side="left", fill="both", expand=True)
        pw.add(tf, weight=1)
        self.restyle()
        # справку вызвали с вкладки «Сортировка» — показываем «С чего начать»
        i = self.names.index(topic) if topic in self.names and topic != "Сортировка" else 0
        self.lb.selection_set(i)
        self.show()
        self.lb.focus_set()
        self.bind("<Escape>", lambda e: self.close())
        self.protocol("WM_DELETE_WINDOW", self.close)

    def close(self):
        self.app.help_win = None
        self.destroy()

    def restyle(self):
        """Цвета и размер шрифта — те же, что в главном окне."""
        bg, fg, sel = (self.app.view[k] for k in ("bg", "fg", "sel"))
        self.lb.configure(bg=bg, fg=fg, selectbackground=sel, selectforeground=fg)
        self.text.configure(bg=bg, fg=fg, selectbackground=sel, selectforeground=fg)
        base = tkfont.nametofont("TkTextFont")
        fam, size = base.actual("family"), self.app.font_size
        self.h1.configure(family=fam, size=size + 5, weight="bold")
        self.h2.configure(family=fam, size=size + 1, weight="bold")
        dash = base.measure("•  ")
        # названия разделов должны помещаться при любом шрифте
        lf = tkfont.nametofont("TkDefaultFont")
        self.update_idletasks()
        self.pw.sashpos(0, max(lf.measure(n) for n in self.names) + 24)
        self.text.tag_configure("h1", font=self.h1, spacing3=8)
        self.text.tag_configure("h2", font=self.h2, spacing1=10, spacing3=4)
        self.text.tag_configure("p", spacing2=2, spacing3=7)
        self.text.tag_configure("li", lmargin1=12, lmargin2=12 + dash, spacing2=2, spacing3=4)

    def show(self):
        sel = self.lb.curselection()
        if not sel:
            return
        name, body = help_text.TOPICS[sel[0]]
        self.text.configure(state="normal")
        self.text.delete("1.0", "end")
        self.text.insert("end", name + "\n", "h1")
        for line in body.strip().splitlines():
            if line.startswith("# "):
                self.text.insert("end", line[2:] + "\n", "h2")
            elif line.startswith("- "):
                self.text.insert("end", "•  " + line[2:] + "\n", "li")
            elif line:
                self.text.insert("end", line + "\n", "p")
        self.text.configure(state="disabled")
        self.text.yview_moveto(0)


class ColorsDialog(tk.Toplevel):
    """Выбор цветов с образцом, как «Вид → Цвета…» в Pocket-TTS."""

    def __init__(self, app):
        super().__init__(app)
        self.app = app
        self.title("Цвета")
        self.transient(app)
        self.resizable(False, False)
        self.colors = dict(app.view)
        f = ttk.Frame(self, padding=12)
        f.pack(fill="both", expand=True)
        self.swatches = {}
        for i, (key, label) in enumerate(COLOR_LABELS.items()):
            sw = tk.Label(f, width=3, relief="solid", borderwidth=1)
            sw.grid(row=i, column=0, padx=(0, 8), pady=3)
            ttk.Button(f, text=label, command=lambda k=key: self.choose(k)).grid(row=i, column=1, sticky="ew", pady=3)
            self.swatches[key] = sw
        presets = ttk.Frame(f)
        presets.grid(row=3, column=0, columnspan=2, sticky="w", pady=(8, 2))
        ttk.Label(presets, text="Готовые:").pack(side="left")
        for name, c in PRESETS.items():
            ttk.Button(presets, text=name, command=lambda c=c: self.set_all(c)).pack(side="left", padx=2)
        self.preview = tk.Text(f, height=3, width=44, wrap="word", font="TkTextFont", relief="solid", borderwidth=1, padx=8, pady=6)
        self.preview.grid(row=4, column=0, columnspan=2, sticky="ew", pady=8)
        self.preview.insert("1.0", "Азимов Айзек — Основание (1951)\n")
        self.preview.insert("end", "Выбранная строка списка", "sel")
        self.preview.configure(state="disabled")
        ttk.Button(f, text="Вернуть стандартные цвета", command=lambda: self.set_all(VIEW_DEFAULTS)).grid(
            row=5, column=0, columnspan=2, sticky="ew")
        bf = ttk.Frame(f)
        bf.grid(row=6, column=0, columnspan=2, sticky="e", pady=(10, 0))
        ttk.Button(bf, text="Применить", command=self.ok).pack(side="left", padx=4)
        ttk.Button(bf, text="Отмена", command=self.destroy).pack(side="left")
        self.refresh()
        self.grab_set()

    def choose(self, key):
        c = colorchooser.askcolor(self.colors[key], parent=self, title=COLOR_LABELS[key])[1]
        if c:
            self.colors[key] = c
            self.refresh()

    def set_all(self, colors):
        self.colors = dict(colors)
        self.refresh()

    def refresh(self):
        for k, sw in self.swatches.items():
            sw.configure(bg=self.colors[k])
        self.preview.configure(bg=self.colors["bg"], fg=self.colors["fg"])
        self.preview.tag_configure("sel", background=self.colors["sel"])

    def ok(self):
        self.app.view = dict(self.colors)
        save_settings(self.app.view)
        self.app.apply_view()
        self.destroy()


# готовые сочетания цветов
PRESETS = {
    "Светлая": VIEW_DEFAULTS,
    "Бумага": {"bg": "#f6efdf", "fg": "#3b2f1e", "sel": "#e8d6a8"},
    "Зелёная": {"bg": "#e6f2e6", "fg": "#1f3320", "sel": "#bfdcbf"},
    "Тёмная": {"bg": "#263343", "fg": "#e4edf5", "sel": "#3f5a78"},
}


if __name__ == "__main__":
    try:  # своя кнопка на панели задач с нашей иконкой, а не значком Python
        import ctypes
        ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID("TheSorter.fb2")
    except (AttributeError, OSError):
        pass
    App().mainloop()
