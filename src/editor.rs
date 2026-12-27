//! The code editor: a text view that knows Rust through rust-analyzer.
use crate::lsp::{uri, Lsp};
use gtk::{gio, glib};
use satchel::ui::{adw, gtk};
use serde_json::{json, Value};
use sourceview5::{self as sv, prelude::*, subclass::prelude::*};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::{Rc, Weak};

pub type Help = Rc<RefCell<Option<Rc<Lsp>>>>;

pub struct Editor {
    pub path: RefCell<PathBuf>,
    pub view: sv::View,
    pub buffer: sv::Buffer,
    pub root: gtk::Box,
    help: Help,
    version: Cell<i64>,
    behind: Cell<bool>,
    notes: RefCell<Vec<gtk::Widget>>,
    hovers: Cell<u32>,
    find: Find,
}

struct Find {
    bar: gtk::SearchBar,
    entry: gtk::SearchEntry,
    with: gtk::Entry,
    settings: sv::SearchSettings,
    context: sv::SearchContext,
}

/// One message in the text.
pub struct Note {
    pub line: usize,
    pub column: usize,
    pub error: bool,
    pub text: String,
}

const LIGHT: [&str; 12] = ["#1d2640", "#69748c", "#a3adc2", "#cfe0ff", "#183c8c0d", "#c2255c", "#1d5fd1", "#13734a", "#935600", "#7239c4", "#0b6b80", "#c4223c"];
const DARK: [&str; 12] = ["#dfe5f3", "#8089a0", "#5a6276", "#34508a", "#ffffff0c", "#ff8fb8", "#8ab8ff", "#7fe3b6", "#ffcf86", "#c3a8ff", "#79dcf2", "#ff8080"];

/// The colours for code, light or dark like the desktop.
fn scheme() -> Option<sv::StyleScheme> {
    let m = sv::StyleSchemeManager::default();
    let id = |dark| if dark { "atelier-dark" } else { "atelier-light" };
    if m.scheme(id(true)).is_none() {
        let dir = glib::user_cache_dir().join("atelier/schemes");
        std::fs::create_dir_all(&dir).ok()?;
        for (dark, colors) in [(false, LIGHT), (true, DARK)] {
            let names = ["ink", "quiet", "faint", "selection", "line", "pink", "blue", "green", "gold", "lilac", "aqua", "red"];
            let xml = names.iter().zip(colors).fold(include_str!("../data/scheme.xml").replace("{id}", id(dark)), |x, (n, c)| x.replace(&format!("{{{n}}}"), c));
            std::fs::write(dir.join(format!("{}.xml", id(dark))), xml).ok()?;
        }
        m.append_search_path(dir.to_str()?);
        m.force_rescan();
    }
    m.scheme(id(adw::StyleManager::default().is_dark()))
}

/// The place `byte` bytes from the start.
pub fn iter_at_byte(b: &impl IsA<gtk::TextBuffer>, byte: usize) -> gtk::TextIter {
    let text = b.text(&b.start_iter(), &b.end_iter(), true);
    let mut byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    b.iter_at_offset(text[..byte].chars().count() as i32)
}

pub fn text(b: &impl IsA<gtk::TextBuffer>) -> String {
    b.text(&b.start_iter(), &b.end_iter(), true).into()
}

/// Changes the whole text in one undo step, keeping what is the same at both ends.
pub fn replace(b: &sv::Buffer, new: &str) {
    let old = text(b);
    if old == new {
        return;
    }
    let same = old.chars().zip(new.chars()).take_while(|(a, b)| a == b).count();
    let (old, new): (Vec<char>, Vec<char>) = (old.chars().skip(same).collect(), new.chars().skip(same).collect());
    let tail = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
    b.begin_user_action();
    let (mut x, mut y) = (b.iter_at_offset(same as i32), b.iter_at_offset((same + old.len() - tail) as i32));
    b.delete(&mut x, &mut y);
    b.insert(&mut x, &new[..new.len() - tail].iter().collect::<String>());
    b.end_user_action();
}

fn at(b: &impl IsA<gtk::TextBuffer>, p: &Value) -> gtk::TextIter {
    let line = p["line"].as_i64().unwrap_or(0) as i32;
    let Some(mut i) = b.iter_at_line(line) else { return b.end_iter() };
    let index = p["character"].as_i64().unwrap_or(0) as i32;
    let mut end = i;
    if !end.ends_line() {
        end.forward_to_line_end();
    }
    i.set_line_index(index.min(end.line_index()));
    i
}

/// Applies rust-analyzer's changes, the last ones first so that the places stay right.
pub fn apply(b: &sv::Buffer, edits: &Value) {
    let mut edits: Vec<&Value> = edits.as_array().into_iter().flatten().collect();
    edits.sort_by_key(|e| std::cmp::Reverse((e["range"]["start"]["line"].as_u64(), e["range"]["start"]["character"].as_u64())));
    b.begin_user_action();
    for e in edits {
        let (mut x, mut y) = (at(b, &e["range"]["start"]), at(b, &e["range"]["end"]));
        b.delete(&mut x, &mut y);
        b.insert(&mut x, e["newText"].as_str().unwrap_or(""));
    }
    b.end_user_action();
}

impl Editor {
    pub fn open(path: &Path, help: Help) -> Result<Rc<Self>, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let content = String::from_utf8(bytes).map_err(|_| "This is not a text file.".to_owned())?;
        let buffer = sv::Buffer::new(None);
        let known = sv::LanguageManager::default();
        let language = if path.extension().is_some_and(|e| e == "ui") { known.language("xml") } else { known.guess_language(Some(path), None) };
        buffer.set_language(language.as_ref());
        buffer.set_style_scheme(scheme().as_ref());
        let look = adw::StyleManager::default();
        look.connect_dark_notify({ let b = buffer.downgrade(); move |_| if let Some(b) = b.upgrade() { b.set_style_scheme(scheme().as_ref()) } });
        buffer.begin_irreversible_action();
        buffer.set_text(&content);
        buffer.end_irreversible_action();
        buffer.set_modified(false);
        buffer.place_cursor(&buffer.start_iter());
        for (name, color) in [("error", "#f0465f"), ("warning", "#e89a1c")] {
            let c = gtk::gdk::RGBA::parse(color).unwrap();
            let t = gtk::TextTag::builder().name(name).underline(gtk::pango::Underline::Error).underline_rgba(&c).paragraph_background_rgba(&c.with_alpha(0.09)).build();
            buffer.tag_table().add(&t);
        }
        let view = sv::View::builder()
            .buffer(&buffer)
            .monospace(true)
            .show_line_numbers(true)
            .highlight_current_line(true)
            .auto_indent(true)
            .indent_on_tab(true)
            .insert_spaces_instead_of_tabs(true)
            .tab_width(4)
            .smart_backspace(true)
            .smart_home_end(sv::SmartHomeEndType::Before)
            .enable_snippets(true)
            .top_margin(8)
            .bottom_margin(160)
            .left_margin(6)
            .css_classes(["code"])
            .build();
        let settings = sv::SearchSettings::builder().wrap_around(true).build();
        let context = sv::SearchContext::new(&buffer, Some(&settings));
        context.set_highlight(false);
        let entry = gtk::SearchEntry::builder().placeholder_text("Find").hexpand(true).build();
        let with = gtk::Entry::builder().placeholder_text("Replace with").hexpand(true).build();
        let button = |icon: &str, tip: &str| gtk::Button::builder().icon_name(icon).tooltip_text(tip).css_classes(["flat"]).build();
        let (back, next) = (button("go-up-symbolic", "Previous"), button("go-down-symbolic", "Next"));
        let (one, all) = (gtk::Button::with_label("Replace"), gtk::Button::with_label("All"));
        let row = gtk::Box::builder().spacing(6).build();
        for w in [entry.upcast_ref::<gtk::Widget>(), back.upcast_ref(), next.upcast_ref(), with.upcast_ref(), one.upcast_ref(), all.upcast_ref()] {
            row.append(w);
        }
        let bar = gtk::SearchBar::builder().child(&row).show_close_button(true).build();
        bar.connect_entry(&entry);
        let scroll = gtk::ScrolledWindow::builder().child(&view).vexpand(true).hexpand(true).build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&bar);
        root.append(&scroll);
        let me = Rc::new(Self { path: RefCell::new(path.into()), view, buffer, root, help, version: Cell::new(1), behind: Cell::new(false), notes: RefCell::default(), hovers: Cell::new(0), find: Find { bar, entry, with, settings, context } });

        let f = &me.find;
        let w = Rc::downgrade(&me);
        f.entry.connect_search_changed({
            let w = w.clone();
            move |e| {
                if let Some(m) = w.upgrade() {
                    m.find.settings.set_search_text(Some(&e.text()));
                    m.find.context.set_highlight(!e.text().is_empty());
                    m.find_next(true, false);
                }
            }
        });
        f.bar.connect_search_mode_enabled_notify({
            let w = w.clone();
            move |b| if let Some(m) = w.upgrade().filter(|_| !b.is_search_mode()) { m.find.context.set_highlight(false); m.view.grab_focus(); }
        });
        let go = |forward: bool| { let w = w.clone(); move || if let Some(m) = w.upgrade() { m.find_next(forward, true) } };
        let (n1, n2, p1, p2) = (go(true), go(true), go(false), go(false));
        f.entry.connect_activate(move |_| n1());
        f.entry.connect_next_match(move |_| n2());
        f.entry.connect_previous_match(move |_| p1());
        next.connect_clicked({ let n = go(true); move |_| n() });
        back.connect_clicked(move |_| p2());
        one.connect_clicked({
            let w = w.clone();
            move |_| if let Some(m) = w.upgrade() {
                if let Some((mut a, mut b)) = m.buffer.selection_bounds() {
                    let _ = m.find.context.replace(&mut a, &mut b, &m.find.with.text());
                }
                m.find_next(true, true);
            }
        });
        all.connect_clicked({ let w = w.clone(); move |_| if let Some(m) = w.upgrade() { let _ = m.find.context.replace_all(&m.find.with.text()); } });

        me.buffer.connect_changed({
            let w = w.clone();
            move |_| if let Some(m) = w.upgrade() { m.changed() }
        });
        if me.is_rust() {
            let c = me.view.completion();
            c.add_provider(&Provider::new(&me));
            c.set_select_on_show(true);
            c.set_show_icons(true);
            c.set_page_size(8);
            me.view.hover().add_provider(&Hover::new(&me));
        }
        me.introduce();
        Ok(me)
    }

    pub fn is_rust(&self) -> bool {
        self.path.borrow().extension().is_some_and(|e| e == "rs")
    }

    pub fn text(&self) -> String {
        text(&self.buffer)
    }

    fn lsp(&self) -> Option<Rc<Lsp>> {
        self.help.borrow().clone().filter(|_| self.is_rust())
    }

    /// Tells rust-analyzer that this file is open here.
    pub fn introduce(&self) {
        if let Some(l) = self.lsp() {
            l.tell("textDocument/didOpen", json!({ "textDocument": { "uri": uri(&self.path.borrow()), "languageId": "rust", "version": self.version.get(), "text": self.text() } }));
        }
    }

    pub fn closed(&self) {
        if let Some(l) = self.lsp() {
            l.tell("textDocument/didClose", json!({ "textDocument": { "uri": uri(&self.path.borrow()) } }));
        }
    }

    fn changed(self: &Rc<Self>) {
        self.clear_notes(false);
        if !self.behind.replace(true) {
            let w = Rc::downgrade(self);
            glib::timeout_add_local_once(std::time::Duration::from_millis(150), move || if let Some(m) = w.upgrade() { m.catch_up() });
        }
    }

    /// Sends the text if rust-analyzer has an older one.
    fn catch_up(&self) {
        if !self.behind.replace(false) {
            return;
        }
        if let Some(l) = self.lsp() {
            self.version.set(self.version.get() + 1);
            l.tell("textDocument/didChange", json!({ "textDocument": { "uri": uri(&self.path.borrow()), "version": self.version.get() }, "contentChanges": [{ "text": self.text() }] }));
        }
    }

    fn place(&self, i: &gtk::TextIter) -> Value {
        json!({ "textDocument": { "uri": uri(&self.path.borrow()) }, "position": { "line": i.line(), "character": i.line_index() } })
    }

    fn cursor(&self) -> gtk::TextIter {
        self.buffer.iter_at_mark(&self.buffer.get_insert())
    }

    /// Asks about the place of the cursor.
    pub async fn ask_here(&self, method: &str, more: Value) -> Option<Value> {
        self.catch_up();
        let mut p = self.place(&self.cursor());
        if let (Some(p), Some(m)) = (p.as_object_mut(), more.as_object()) {
            p.extend(m.clone());
        }
        self.lsp()?.ask(method, p).await
    }

    pub async fn tidy(&self) {
        self.catch_up();
        let Some(l) = self.lsp() else { return };
        let version = self.version.get();
        let ask = l.ask("textDocument/formatting", json!({ "textDocument": { "uri": uri(&self.path.borrow()) }, "options": { "tabSize": 4, "insertSpaces": true } }));
        if let Ok(Some(edits)) = glib::future_with_timeout(std::time::Duration::from_secs(2), ask).await {
            // Typed on meanwhile: the places are not right any more.
            if !self.behind.get() && self.version.get() == version {
                apply(&self.buffer, &edits);
            }
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let p = self.path.borrow();
        let part = p.with_file_name(format!(".{}.part", p.file_name().unwrap_or_default().to_string_lossy()));
        std::fs::write(&part, self.text()).and_then(|_| std::fs::rename(&part, &*p)).map_err(|e| e.to_string())?;
        self.buffer.set_modified(false);
        self.catch_up();
        if let Some(l) = self.lsp() {
            l.tell("textDocument/didSave", json!({ "textDocument": { "uri": uri(&p) } }));
        }
        Ok(())
    }

    /// Goes to a line and column, counted from 1 (columns in letters).
    pub fn go(&self, line: usize, column: usize) {
        let mut i = self.buffer.iter_at_line(line.max(1) as i32 - 1).unwrap_or_else(|| self.buffer.end_iter());
        i.forward_chars(column.max(1).min(i.chars_in_line().max(1) as usize) as i32 - 1);
        self.reveal(&i);
    }

    pub fn reveal(&self, i: &gtk::TextIter) {
        self.buffer.place_cursor(i);
        self.view.grab_focus();
        let (view, mark) = (self.view.clone(), self.buffer.get_insert());
        // Once the text has its place on the screen.
        glib::idle_add_local_once(move || view.scroll_to_mark(&mark, 0.1, true, 0.0, 0.35));
    }

    fn clear_notes(&self, tags: bool) {
        for n in self.notes.take() {
            n.set_visible(false);
            if n.parent().is_some() {
                self.view.remove(&n);
            }
        }
        if tags {
            for t in ["error", "warning"] {
                self.buffer.remove_tag_by_name(t, &self.buffer.start_iter(), &self.buffer.end_iter());
            }
        }
    }

    /// Shows what is wrong: underlined, with the words behind the line.
    pub fn set_notes(self: &Rc<Self>, notes: Vec<Note>) {
        self.clear_notes(true);
        let mut lines = Vec::new();
        for n in &notes {
            let Some(mut a) = self.buffer.iter_at_line(n.line.max(1) as i32 - 1) else { continue };
            let mut end = a;
            if !end.ends_line() {
                end.forward_to_line_end();
            }
            a.forward_chars((n.column.max(1) as i32 - 1).min(end.line_offset()));
            let mut b = a;
            b.forward_word_end();
            if b <= a || b > end {
                b = end;
            }
            if a == b {
                a.backward_char();
            }
            self.buffer.apply_tag_by_name(if n.error { "error" } else { "warning" }, &a, &b);
            if !lines.contains(&n.line) {
                lines.push(n.line);
                let first = n.text.lines().next().unwrap_or("");
                let short = if first.chars().count() > 80 { format!("{}…", first.chars().take(79).collect::<String>()) } else { first.to_owned() };
                let say = gtk::Label::builder().label(short).tooltip_text(&n.text).css_classes(["note", if n.error { "note-error" } else { "note-warning" }]).build();
                self.notes.borrow_mut().push(say.clone().upcast());
                let (view, me) = (self.view.clone(), Rc::downgrade(self));
                let mark = self.buffer.create_mark(None, &end, false);
                glib::idle_add_local_once(move || {
                    let Some(me) = me.upgrade() else { return };
                    // Meanwhile taken away again?
                    if say.is_visible() && say.parent().is_none() {
                        let r = view.iter_location(&me.buffer.iter_at_mark(&mark));
                        view.add_overlay(&say, r.x() + 28, r.y());
                    }
                    me.buffer.delete_mark(&mark);
                });
            }
        }
    }

    pub fn start_find(&self) {
        if let Some((a, b)) = self.buffer.selection_bounds().filter(|(a, b)| a.line() == b.line()) {
            self.find.entry.set_text(&self.buffer.text(&a, &b, false));
        }
        self.find.bar.set_search_mode(true);
        self.find.entry.grab_focus();
        self.find.entry.select_region(0, -1);
    }

    fn find_next(&self, forward: bool, on: bool) {
        let (a, b) = self.buffer.selection_bounds().unwrap_or_else(|| (self.cursor(), self.cursor()));
        let c = &self.find.context;
        let hit = if !forward { c.backward(&a) } else { c.forward(if on { &b } else { &a }) };
        if let Some((a, b, _)) = hit {
            self.buffer.select_range(&a, &b);
            self.view.scroll_to_mark(&self.buffer.get_insert(), 0.1, false, 0.0, 0.5);
        }
    }

    /// Puts // before the selected lines, or takes it away.
    pub fn toggle_comment(&self) {
        let (a, mut b) = self.buffer.selection_bounds().unwrap_or_else(|| (self.cursor(), self.cursor()));
        if b.line() > a.line() && b.starts_line() {
            b.backward_char();
        }
        let lines: Vec<i32> = (a.line()..=b.line()).collect();
        let code = |l: i32| { let s = self.buffer.iter_at_line(l).unwrap(); let mut e = s; if !e.ends_line() { e.forward_to_line_end(); } self.buffer.text(&s, &e, true).to_string() };
        let off = lines.iter().map(|l| code(*l)).filter(|t| !t.trim().is_empty()).all(|t| t.trim_start().starts_with("//"));
        self.buffer.begin_user_action();
        for l in lines {
            let t = code(l);
            if t.trim().is_empty() {
                continue;
            }
            let indent = (t.len() - t.trim_start().len()) as i32;
            let mut s = self.buffer.iter_at_line_offset(l, indent).unwrap();
            if off {
                let mut e = s;
                e.forward_chars(if t.trim_start().starts_with("// ") { 3 } else { 2 });
                self.buffer.delete(&mut s, &mut e);
            } else {
                self.buffer.insert(&mut s, "// ");
            }
        }
        self.buffer.end_user_action();
    }
}

// ── what fits here ──

mod imp {
    use super::*;
    use gtk::subclass::prelude::*;

    #[derive(Default)]
    pub struct Proposal(pub RefCell<Value>);
    #[glib::object_subclass]
    impl ObjectSubclass for Proposal {
        const NAME: &'static str = "AtelierProposal";
        type Type = super::Proposal;
        type Interfaces = (sv::CompletionProposal,);
    }
    impl ObjectImpl for Proposal {}
    impl CompletionProposalImpl for Proposal {}

    #[derive(Default)]
    pub struct Provider {
        pub editor: RefCell<Weak<Editor>>,
        pub all: RefCell<Vec<super::Proposal>>,
        /// Counts the questions: only the newest answer is used.
        pub turn: Cell<u32>,
        pub waits: Cell<bool>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Provider {
        const NAME: &'static str = "AtelierProvider";
        type Type = super::Provider;
        type Interfaces = (sv::CompletionProvider,);
    }
    impl ObjectImpl for Provider {}

    /// The first line, not longer than this.
    fn short(t: &str, most: usize) -> String {
        let l = t.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        if l.chars().count() > most { l.chars().take(most - 1).chain(['…']).collect() } else { l.into() }
    }

    fn sort(all: &[super::Proposal], word: &str) -> Vec<sv::CompletionProposal> {
        let word = word.to_lowercase();
        // What begins with the word comes first, what is unsafe last; then rust-analyzer's order.
        let mut fit: Vec<_> = all
            .iter()
            .filter_map(|p| {
                let v = p.imp().0.borrow();
                let name = v["filterText"].as_str().or(v["label"].as_str())?.to_lowercase();
                let n = if word.is_empty() { 0 } else { sv::Completion::fuzzy_match(Some(&name), &word)? };
                let risky = v["detail"].as_str().is_some_and(|d| d.starts_with("unsafe"));
                Some(((risky, !name.starts_with(&word), !name.contains(&word), v["sortText"].as_str().unwrap_or("").to_owned(), n, name), p))
            })
            .collect();
        fit.sort_by(|a, b| a.0.cmp(&b.0));
        fit.into_iter().take(200).map(|f| f.1.clone().upcast()).collect()
    }

    impl CompletionProviderImpl for Provider {
        fn title(&self) -> Option<glib::GString> {
            None
        }
        fn is_trigger(&self, i: &gtk::TextIter, c: char) -> bool {
            let mut before = *i;
            c == '.' || c == ':' && before.backward_chars(2) && before.char() == ':'
        }
        fn populate(&self, context: &sv::CompletionContext) -> Result<gio::ListModel, glib::Error> {
            // GtkSourceView opens its window right away and never recovers from an empty
            // list: so there is one row, "…", until rust-analyzer has answered.
            let s = gio::ListStore::new::<sv::CompletionProposal>();
            s.append(&glib::Object::new::<super::Proposal>());
            self.all.take();
            let turn = self.turn.get() + 1;
            self.turn.set(turn);
            self.waits.set(true);
            let (me, context, list) = (self.obj().clone(), context.clone(), s.clone());
            glib::spawn_future_local(async move {
                let e = me.imp().editor.borrow().upgrade();
                let found = match e {
                    Some(e) => e.ask_here("textDocument/completion", json!({})).await.unwrap_or_default(),
                    None => Value::Null,
                };
                let me = me.imp();
                if me.turn.get() != turn {
                    return;
                }
                me.waits.set(false);
                me.all.replace(found["items"].as_array().or(found.as_array()).into_iter().flatten().map(|v| { let p: super::Proposal = glib::Object::new(); p.imp().0.replace(v.clone()); p }).collect());
                let now = sort(&me.all.borrow(), &context.word());
                list.splice(0, list.n_items(), &now);
            });
            Ok(s.upcast())
        }
        fn refilter(&self, context: &sv::CompletionContext, model: &gio::ListModel) {
            if let Some(s) = model.downcast_ref::<gio::ListStore>().filter(|_| !self.waits.get()) {
                let now = sort(&self.all.borrow(), &context.word());
                s.splice(0, s.n_items(), &now);
            }
        }
        fn display(&self, context: &sv::CompletionContext, p: &sv::CompletionProposal, cell: &sv::CompletionCell) {
            let Some(p) = p.downcast_ref::<super::Proposal>() else { return };
            let v = p.imp().0.borrow();
            match cell.column() {
                sv::CompletionColumn::Icon if v.is_null() => cell.set_text(None),
                sv::CompletionColumn::Icon => cell.set_icon_name(match v["kind"].as_u64().unwrap_or(0) {
                    2..=4 => "system-run-symbolic",
                    5 | 6 | 10 => "atelier-pill-symbolic",
                    7 | 8 | 13 | 22 => "application-x-addon-symbolic",
                    9 => "folder-symbolic",
                    15 => "insert-text-symbolic",
                    _ => "text-x-generic-symbolic",
                }),
                sv::CompletionColumn::TypedText => {
                    let label = v["label"].as_str().unwrap_or("…");
                    match sv::Completion::fuzzy_highlight(label, &context.word().to_lowercase()) {
                        Some(a) => cell.set_text_with_attributes(label, &a),
                        None => cell.set_text(Some(label)),
                    }
                }
                sv::CompletionColumn::After => cell.set_text(v["labelDetails"]["description"].as_str().or(v["detail"].as_str()).map(|t| short(t, 48)).as_deref()),
                sv::CompletionColumn::Details => cell.set_text(v["documentation"]["value"].as_str().or(v["documentation"].as_str()).map(|t| short(t, 160)).as_deref()),
                _ => cell.set_text(None),
            }
        }
        fn activate(&self, context: &sv::CompletionContext, p: &sv::CompletionProposal) {
            let (Some(p), Some(e), Some((mut a, mut b))) = (p.downcast_ref::<super::Proposal>(), self.editor.borrow().upgrade(), context.bounds()) else { return };
            let v = p.imp().0.borrow().clone();
            if v.is_null() {
                return;
            }
            let new = v["textEdit"]["newText"].as_str().or(v["insertText"].as_str()).or(v["label"].as_str()).unwrap_or("").to_owned();
            e.buffer.begin_user_action();
            e.buffer.delete(&mut a, &mut b);
            match sv::Snippet::new_parsed(&new).ok().filter(|_| v["insertTextFormat"] == 2) {
                Some(s) => e.view.push_snippet(&s, Some(&mut a)),
                None => e.buffer.insert(&mut a, &new),
            }
            e.buffer.end_user_action();
            // It may need a `use` line, which rust-analyzer works out only now.
            glib::spawn_future_local(async move {
                let Some(l) = e.lsp() else { return };
                if let Some(v) = l.ask("completionItem/resolve", v).await {
                    if v["additionalTextEdits"].as_array().is_some_and(|a| !a.is_empty()) {
                        apply(&e.buffer, &v["additionalTextEdits"]);
                    }
                }
            });
        }
    }

    #[derive(Default)]
    pub struct Hover {
        pub editor: RefCell<Weak<Editor>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Hover {
        const NAME: &'static str = "AtelierHover";
        type Type = super::Hover;
        type Interfaces = (sv::HoverProvider,);
    }
    impl ObjectImpl for Hover {}
    impl HoverProviderImpl for Hover {
        fn populate_future(&self, context: &sv::HoverContext, display: &sv::HoverDisplay) -> Pin<Box<dyn std::future::Future<Output = Result<(), glib::Error>>>> {
            let (e, context, display) = (self.editor.borrow().upgrade(), context.clone(), display.clone());
            Box::pin(async move {
                let nothing = || glib::Error::new(gio::IOErrorEnum::NotFound, "nothing");
                let (e, i) = e.zip(context.iter()).ok_or_else(nothing)?;
                // GtkSourceView may ask twice for one place.
                let turn = e.hovers.get() + 1;
                e.hovers.set(turn);
                let p = e.place(&i);
                let v = e.lsp().ok_or_else(nothing)?.ask("textDocument/hover", p).await.ok_or_else(nothing)?;
                let t = v["contents"]["value"].as_str().ok_or_else(nothing)?;
                if e.hovers.get() != turn {
                    return Err(nothing());
                }
                let t: String = t.chars().take(900).collect();
                display.append(&gtk::Label::builder().label(t).wrap(true).max_width_chars(76).xalign(0.0).css_classes(["hover"]).build());
                Ok(())
            })
        }
    }
}

glib::wrapper! { pub struct Proposal(ObjectSubclass<imp::Proposal>) @implements sv::CompletionProposal; }
glib::wrapper! { pub struct Provider(ObjectSubclass<imp::Provider>) @implements sv::CompletionProvider; }
glib::wrapper! { pub struct Hover(ObjectSubclass<imp::Hover>) @implements sv::HoverProvider; }

use gtk::subclass::prelude::ObjectSubclassIsExt;
impl Provider {
    fn new(e: &Rc<Editor>) -> Self {
        let p: Self = glib::Object::new();
        p.imp().editor.replace(Rc::downgrade(e));
        p
    }
}
impl Hover {
    fn new(e: &Rc<Editor>) -> Self {
        let p: Self = glib::Object::new();
        p.imp().editor.replace(Rc::downgrade(e));
        p
    }
}
