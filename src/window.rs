//! A project's window.
use crate::designer::{Ask, Designer};
use crate::editor::{apply, iter_at_byte, replace, Editor, Help, Note};
use crate::info::Info;
use crate::lsp::{self, Lsp};
use crate::plugins::{self, Plugin};
use crate::{code, design::Doc, host};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use satchel::ui::{adw, background, gtk};
use satchel_build::{Change, Event, Finding, Project};
use satchel_format::Problem;
use serde_json::{json, Value};
use sourceview5::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Title, action, keys. An empty title is a line.
type Items = &'static [(&'static str, &'static str, &'static str)];
const LINE: (&str, &str, &str) = ("", "", "");
pub const MENUS: &[(&str, Items)] = &[
    ("File", &[("New App…", "new-app", "<Control><Shift>n"), ("Open App…", "open-app", "<Control>o"), LINE, ("New Window Design…", "new-design", "<Control>n"), ("New Rust File…", "new-file", ""), LINE, ("Save", "save", "<Control>s"), ("Save All", "save-all", "<Control><Alt>s"), LINE, ("Close Tab", "close-tab", "<Control>w"), ("Close App", "close-app", "<Control><Shift>w")]),
    ("Edit", &[("Undo", "undo", "<Control>z"), ("Redo", "redo", "<Control><Shift>z"), LINE, ("Find…", "find", "<Control>f"), ("Find in the Whole App…", "find-all", "<Control><Shift>f"), LINE, ("Comment Out", "comment", "<Control>slash"), ("Tidy Up", "tidy", "<Control><Shift>i"), ("Rename Everywhere…", "rename", "F2")]),
    ("View", &[("Design or Code", "flip", "<Control><Alt>d"), ("Files", "files", "<Control>0"), ("Issues and Output", "bottom", "<Control>j"), LINE, ("Open Quickly…", "quick", "<Control>p"), ("All Commands…", "commands", "<Control><Shift>p"), ("Go to Where It Is Made", "definition", "F12"), ("Next Issue", "next-issue", "F8")]),
    ("Design", &[("Show Code", "show-code", ""), ("Try It", "try", "<Control>t"), LINE, ("Duplicate", "duplicate", "<Control>d"), ("Delete", "delete", ""), ("Bring to Front", "front", ""), ("Send to Back", "back", ""), LINE, ("Align Left", "left", ""), ("Middle Across", "middle-across", ""), ("Align Right", "right", ""), ("Align Top", "top", ""), ("Middle Down", "middle-down", ""), ("Align Bottom", "bottom-edge", "")]),
    ("Product", &[("Run", "run", "<Control>r"), ("Stop", "stop", "<Control>period"), ("Check", "check", "<Control>b"), LINE, ("Build .satch", "build", "<Control><Shift>b"), ("Build and Add to Satchels", "install", "<Control><Shift>r"), ("Show Build in Files", "reveal", ""), LINE, ("App Settings", "settings", "<Control>comma")]),
    ("Plugins", &[("New Plugin…", "new-plugin", "")]),
    ("Help", &[("Satchel SDK Guide", "guide", "F1"), ("About Atelier", "about", "")]),
];

struct Page {
    path: PathBuf,
    editor: Option<Rc<Editor>>,
    designer: Option<Rc<Designer>>,
    _info: Option<Rc<Info>>,
    stack: gtk::Stack,
    tab: adw::TabPage,
}

#[derive(Clone)]
struct Issue {
    error: bool,
    message: String,
    file: Option<PathBuf>,
    line: usize,
    column: usize,
    code: String,
    meaning: Option<String>,
    fix: Option<String>,
    change: Option<Change>,
}

impl From<Finding> for Issue {
    fn from(f: Finding) -> Self {
        Self { error: f.error, message: f.message, file: f.file, line: f.line, column: f.column, code: f.code, meaning: f.meaning, fix: f.fix, change: f.change }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Goal {
    Check,
    Run,
    Satch,
    Install,
}

enum News {
    Step(String),
    Finding(Finding),
    Done(Result<Option<PathBuf>, Problem>),
}

pub struct Win {
    win: adw::ApplicationWindow,
    root: PathBuf,
    tabs: adw::TabView,
    pages: RefCell<Vec<Rc<Page>>>,
    files: gtk::ListBox,
    paths: RefCell<Vec<(PathBuf, bool)>>,
    unfolded: RefCell<HashSet<PathBuf>>,
    side: gtk::Revealer,
    bottom: gtk::Revealer,
    lists: gtk::Stack,
    issues: gtk::ListBox,
    output: gtk::TextView,
    activity: gtk::Box,
    status: gtk::Label,
    progress: gtk::ProgressBar,
    toasts: adw::ToastOverlay,
    help: Help,
    found: RefCell<Vec<Issue>>,
    live: RefCell<HashMap<PathBuf, Vec<Issue>>>,
    shown: RefCell<Vec<Issue>>,
    at_issue: Cell<usize>,
    busy: Cell<bool>,
    again: Cell<bool>,
    child: RefCell<Option<host::Running>>,
    runs: Cell<u32>,
    built: RefCell<Option<PathBuf>>,
    plugins: RefCell<Vec<(Rc<Plugin>, String)>>,
    plugin_menu: gio::Menu,
    monitors: RefCell<Vec<gio::FileMonitor>>,
}

fn hidden(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "target" | "build" | "Cargo.lock")
}

/// All of the app's own files.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut all: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| !hidden(&e.file_name().to_string_lossy())).collect();
    all.sort_by_key(|e| (!e.path().is_dir(), e.file_name().to_string_lossy().to_lowercase()));
    for e in all {
        // Never through a link: it can lead anywhere, or back here.
        match e.file_type() {
            Ok(t) if t.is_dir() => walk(&e.path(), out),
            Ok(t) if t.is_file() => out.push(e.path()),
            _ => {}
        }
    }
}

/// A round switch between the pages of a stack.
fn segments(s: &gtk::Stack) -> gtk::StackSwitcher {
    let w = gtk::StackSwitcher::builder().stack(s).build();
    w.remove_css_class("linked");
    w.add_css_class("segments");
    // Flat, or MAN makes a white glass button of each.
    std::iter::successors(w.first_child(), |b| b.next_sibling()).for_each(|b| b.add_css_class("flat"));
    w
}

fn icon_for(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or("") {
        _ if p.ends_with("satchel.toml") => "emblem-system-symbolic",
        "rs" => "atelier-code-symbolic",
        "ui" => "atelier-window-symbolic",
        "svg" | "png" | "jpg" | "jpeg" | "webp" => "image-x-generic-symbolic",
        "wav" | "ogg" | "mp3" => "audio-x-generic-symbolic",
        _ => "text-x-generic-symbolic",
    }
}

/// The colour of a file's picture, from style.css.
fn color_for(p: &Path) -> &'static str {
    match icon_for(p) {
        "emblem-system-symbolic" => "k-settings",
        "atelier-code-symbolic" => "k-code",
        "atelier-window-symbolic" => "k-window",
        "text-x-generic-symbolic" => "k-other",
        _ => "k-media",
    }
}

impl Win {
    pub fn open(app: &adw::Application, root: PathBuf) -> Rc<Self> {
        let menus = gio::Menu::new();
        let mut plugin_menu = gio::Menu::new();
        for (title, items) in MENUS {
            let m = gio::Menu::new();
            let mut section = gio::Menu::new();
            for (t, action, _) in *items {
                if t.is_empty() {
                    m.append_section(None, &std::mem::take(&mut section));
                } else {
                    section.append(Some(t), Some(&format!("win.{action}")));
                }
            }
            m.append_section(None, &section);
            if *title == "Plugins" {
                plugin_menu = gio::Menu::new();
                m.prepend_section(None, &plugin_menu);
            }
            menus.append_submenu(Some(title), &m);
        }
        let status = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).label("Ready").build();
        let progress = gtk::ProgressBar::builder().css_classes(["osd"]).visible(false).pulse_step(0.06).build();
        let activity = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).css_classes(["activity"]).build();
        status.set_vexpand(true);
        activity.append(&status);
        activity.append(&progress);
        let press = gtk::GestureClick::new();
        activity.add_controller(press.clone());
        let button = |icon: &str, tip: &str, action: &str| gtk::Button::builder().icon_name(icon).tooltip_text(tip).action_name(format!("win.{action}")).css_classes(["go"]).valign(gtk::Align::Center).build();
        let head = adw::HeaderBar::builder().title_widget(&activity).build();
        head.pack_start(&gtk::Button::builder().icon_name("sidebar-show-symbolic").tooltip_text("Show or hide the files").action_name("win.files").build());
        head.pack_start(&gtk::PopoverMenuBar::from_model(Some(&menus)));
        let build = gtk::Button::builder().label("Build").tooltip_text("Make the .satch file to share").action_name("win.build").css_classes(["go", "suggested-action"]).valign(gtk::Align::Center).build();
        head.pack_end(&build);
        head.pack_end(&button("media-playback-stop-symbolic", "Stop", "stop"));
        head.pack_end(&button("media-playback-start-symbolic", "Build and run", "run"));

        let tabs = adw::TabView::new();
        let bar = adw::TabBar::builder().view(&tabs).autohide(false).expand_tabs(false).build();
        let empty = adw::StatusPage::builder().icon_name("com.mancorporation.Atelier").title("Choose a file on the left").description("window.ui is your window. main.rs is what it does.").vexpand(true).build();
        let middle = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).vexpand(true).build();
        middle.add_named(&empty, Some("empty"));
        middle.add_named(&tabs, Some("tabs"));
        tabs.connect_n_pages_notify({ let s = middle.clone(); move |t| s.set_visible_child_name(if t.n_pages() > 0 { "tabs" } else { "empty" }) });

        let issues = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["issues"]).build();
        issues.set_placeholder(Some(&gtk::Label::builder().label("No issues").margin_top(30).margin_bottom(30).css_classes(["dim-label"]).build()));
        let output = gtk::TextView::builder().editable(false).cursor_visible(false).wrap_mode(gtk::WrapMode::WordChar).left_margin(14).right_margin(14).top_margin(8).bottom_margin(8).css_classes(["output"]).build();
        let lists = gtk::Stack::builder().transition_type(gtk::StackTransitionType::SlideLeftRight).vexpand(true).build();
        lists.add_titled(&gtk::ScrolledWindow::builder().child(&issues).build(), Some("issues"), "Issues");
        lists.add_titled(&gtk::ScrolledWindow::builder().child(&output).build(), Some("output"), "Output");
        let low = gtk::Box::builder().orientation(gtk::Orientation::Vertical).height_request(240).css_classes(["lower"]).build();
        let low_bar = gtk::CenterBox::builder().margin_top(6).margin_bottom(4).build();
        low_bar.set_center_widget(Some(&segments(&lists)));
        low_bar.set_end_widget(Some(&gtk::Button::builder().icon_name("pan-down-symbolic").tooltip_text("Hide").action_name("win.bottom").css_classes(["flat"]).margin_end(8).build()));
        low.append(&low_bar);
        low.append(&lists);
        let bottom = gtk::Revealer::builder().child(&low).transition_type(gtk::RevealerTransitionType::SlideUp).transition_duration(280).vexpand(false).build();

        let project = Project::find(&root).ok();
        let name = project.as_ref().map(|p| p.manifest.name.clone()).unwrap_or_else(|| root.file_name().unwrap_or_default().to_string_lossy().into());
        let files = gtk::ListBox::builder().css_classes(["files"]).build();
        // The app this window is about, above its files.
        let who = gtk::Box::builder().spacing(10).margin_top(10).margin_bottom(8).margin_start(12).margin_end(8).build();
        who.append(&crate::app_icon(&root, 36));
        let names = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
        let line = |t: &str, class: &str| gtk::Label::builder().label(t).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes([class]).build();
        names.append(&line(&name, "app-name"));
        names.append(&line(&project.map(|p| format!("Version {}", p.manifest.version)).unwrap_or_else(|| "Satchel".into()), "app-about"));
        who.append(&names);
        let more = gio::Menu::new();
        more.append(Some("New Window Design…"), Some("win.new-design"));
        more.append(Some("New Rust File…"), Some("win.new-file"));
        who.append(&gtk::MenuButton::builder().icon_name("list-add-symbolic").tooltip_text("Add a file").menu_model(&more).valign(gtk::Align::Center).css_classes(["flat"]).build());
        let left = gtk::Box::builder().orientation(gtk::Orientation::Vertical).width_request(232).build();
        left.append(&gtk::WindowHandle::builder().child(&who).build());
        left.append(&gtk::ScrolledWindow::builder().child(&files).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build());
        let side = gtk::Revealer::builder().child(&left).transition_type(gtk::RevealerTransitionType::SlideRight).transition_duration(240).hexpand(false).reveal_child(true).css_classes(["sidebar-pane"]).build();
        // Hidden, it leaves no edge behind.
        side.connect_child_revealed_notify(|s| s.set_visible(s.is_child_revealed()));
        let work = gtk::Box::builder().orientation(gtk::Orientation::Vertical).hexpand(true).css_classes(["content-pane"]).overflow(gtk::Overflow::Hidden).build();
        work.append(&head);
        work.append(&bar);
        work.append(&middle);
        work.append(&bottom);
        let all = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        all.append(&side);
        all.append(&work);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&all));
        let win = adw::ApplicationWindow::builder().application(app).title(format!("{name} – Atelier")).default_width(1320).default_height(840).content(&toasts).icon_name("com.mancorporation.Atelier").build();
        crate::dress(&win);

        let me = Rc::new(Self {
            win, tabs, pages: RefCell::default(), files, paths: RefCell::default(), unfolded: RefCell::new([root.join("src"), root.join("resources")].into()), root, side, bottom, lists, issues, output, activity, status, progress, toasts,
            help: Help::default(), found: RefCell::default(), live: RefCell::default(), shown: RefCell::default(), at_issue: Cell::new(0), busy: Cell::new(false), again: Cell::new(false), child: RefCell::default(), runs: Cell::new(0), built: RefCell::default(), plugins: RefCell::default(), plugin_menu, monitors: RefCell::default(),
        });
        me.connect(app, &press);
        me.list_files();
        for f in ["src/main.rs", "src/window.ui"] {
            if me.root.join(f).is_file() {
                me.show(&me.root.join(f));
            }
        }
        me.start_help();
        me.make(Goal::Check);
        me.win.present();
        me
    }

    fn connect(self: &Rc<Self>, app: &adw::Application, press: &gtk::GestureClick) {
        for (_, items) in MENUS {
            for (_, name, keys) in items.iter().filter(|i| !i.0.is_empty()) {
                let a = gio::SimpleAction::new(name, None);
                let w = Rc::downgrade(self);
                a.connect_activate(move |_, _| if let Some(m) = w.upgrade() { m.act(name) });
                self.win.add_action(&a);
                if !keys.is_empty() {
                    app.set_accels_for_action(&format!("win.{name}"), &[keys]);
                }
            }
        }
        let open = gio::SimpleAction::new("open-file", Some(glib::VariantTy::STRING));
        let w = Rc::downgrade(self);
        open.connect_activate(move |_, p| if let (Some(m), Some(p)) = (w.upgrade(), p.and_then(|p| p.get::<String>())) { drop(m.show(&m.root.join(p))) });
        self.win.add_action(&open);

        let w = Rc::downgrade(self);
        press.connect_released(move |_, _, _, _| if let Some(m) = w.upgrade() { m.act("bottom") });
        let w = Rc::downgrade(self);
        self.files.connect_row_activated(move |_, r| {
            let Some(m) = w.upgrade() else { return };
            let Some((p, dir)) = m.paths.borrow().get(r.index() as usize).cloned() else { return };
            if !dir {
                m.show(&p);
                return;
            }
            let closed = m.unfolded.borrow_mut().remove(&p);
            if !closed {
                m.unfolded.borrow_mut().insert(p);
            }
            m.list_files();
        });
        let w = Rc::downgrade(self);
        self.tabs.connect_close_page(move |t, tab| {
            if let Some(m) = w.upgrade() {
                let i = m.pages.borrow().iter().position(|p| p.tab == *tab);
                if let Some(p) = i.map(|i| m.pages.borrow_mut().remove(i)) {
                    if let Some(e) = &p.editor {
                        m.store(&p);
                        e.closed();
                    }
                }
            }
            t.close_page_finish(tab, true);
            glib::Propagation::Stop
        });
        let w = Rc::downgrade(self);
        self.issues.connect_row_activated(move |_, r| if let Some(m) = w.upgrade() { m.go_to(r.index() as usize) });
        let w = Rc::downgrade(self);
        self.win.connect_is_active_notify(move |win| if let Some(m) = w.upgrade().filter(|_| win.is_active()) { m.catch_up() });
        // The window owns everything, until it closes.
        let me = RefCell::new(Some(self.clone()));
        self.win.connect_close_request(move |_| {
            if let Some(m) = me.take() {
                m.save_all();
                m.stop();
                m.monitors.take();
                m.plugins.take();
                m.help.take();
            }
            glib::Propagation::Proceed
        });
        let w = Rc::downgrade(self);
        plugins::start(move |p, commands| if let Some(m) = w.upgrade() { m.add_plugin(p, commands) });
    }

    fn start_help(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        let l = Lsp::start(&self.root, move |method, v| {
            let Some(m) = w.upgrade() else { return };
            match method {
                "textDocument/publishDiagnostics" => m.hear(v),
                "experimental/serverStatus" => {
                    let knows = v["quiescent"] == true;
                    m.activity.set_tooltip_text(Some(if knows { "Show issues and output" } else { "Learning the code; help while typing comes in a moment" }));
                }
                _ => {}
            }
        });
        if l.is_none() {
            let t = adw::Toast::builder().title("Help while typing is not set up yet").button_label("Set Up").timeout(0).build();
            let w = Rc::downgrade(self);
            t.connect_button_clicked(move |_| if let Some(m) = w.upgrade() { m.set_up() });
            self.toasts.add_toast(t);
        }
        self.help.replace(l);
        self.pages.borrow().iter().filter_map(|p| p.editor.as_ref()).for_each(|e| e.introduce());
    }

    /// Fetches the part of Rust that helps while typing.
    fn set_up(self: &Rc<Self>) {
        self.say("Setting up… this takes a minute");
        let w = Rc::downgrade(self);
        background(|| satchel_build::set_up().map_err(|e| format!("{} {}", e.message, e.fix)), move |r| if let Some(m) = w.upgrade() {
            match r {
                Ok(()) => { m.start_help(); m.say("Help while typing is ready") }
                Err(e) => m.say(&format!("It did not work: {e}")),
            }
        });
    }

    pub fn act(self: &Rc<Self>, name: &str) {
        let page = self.page();
        let editor = page.as_ref().and_then(|p| p.editor.clone());
        let designer = page.as_ref().and_then(|p| p.designer.clone());
        match name {
            "new-app" => crate::ask_new(&self.win, satchel_build::Kind::Window),
            "new-plugin" => crate::ask_new(&self.win, satchel_build::Kind::Plugin),
            "open-app" => crate::ask_open(&self.win),
            "new-design" => self.new_file(true),
            "new-file" => self.new_file(false),
            "save" => if let Some(p) = page { self.save(&p) },
            "save-all" => { self.save_all(); self.make(Goal::Check) }
            "close-tab" => if let Some(p) = page { self.tabs.close_page(&p.tab) },
            "close-app" => self.win.close(),
            "undo" => if let Some(e) = editor { e.buffer.undo() },
            "redo" => if let Some(e) = editor { e.buffer.redo() },
            "find" => if let (Some(p), Some(e)) = (page, editor) { p.stack.set_visible_child_name("code"); e.start_find() },
            "find-all" => self.find_all(),
            "comment" => if let Some(e) = editor { e.toggle_comment() },
            "tidy" => if let Some(e) = editor { glib::spawn_future_local(async move { e.tidy().await }); },
            "rename" => if let Some(e) = editor { self.rename(e) },
            "definition" => if let Some(e) = editor { self.definition(e) },
            "flip" => if let Some(p) = page.filter(|p| p.stack.child_by_name("visual").is_some()) { p.stack.set_visible_child_name(if p.stack.visible_child_name().as_deref() == Some("code") { "visual" } else { "code" }) },
            "files" => {
                self.side.set_visible(true);
                self.side.set_reveal_child(!self.side.reveals_child());
            }
            "bottom" => self.bottom.set_reveal_child(!self.bottom.reveals_child()),
            "quick" => self.quick(),
            "commands" => self.commands(),
            "next-issue" => { let n = self.shown.borrow().len(); if n > 0 { self.go_to(self.at_issue.get() % n); self.at_issue.set(self.at_issue.get() % n + 1) } }
            "run" => self.make(Goal::Run),
            "stop" => self.stop(),
            "check" => { self.save_all(); self.make(Goal::Check) }
            "build" => self.make(Goal::Satch),
            "install" => self.make(Goal::Install),
            "reveal" => self.reveal(),
            "settings" => drop(self.show(&self.root.join("satchel.toml"))),
            "guide" => {
                let guide = "https://github.com/MANCorporation/satchel-sdk#readme";
                if host::satchel() { background(move || satchel::open_url(guide), |_| ()) } else { gtk::UriLauncher::new(guide).launch(Some(&self.win), gio::Cancellable::NONE, |_| ()) }
            }
            "about" => adw::AboutDialog::builder().application_name("Atelier").application_icon(crate::ICON).version(env!("CARGO_PKG_VERSION")).developer_name("MAN Corporation").comments("Design, write and build apps for MAN.").copyright("© 2026 MAN Corporation. All rights reserved.").license_type(gtk::License::Custom).license(include_str!("../LICENSE")).build().present(Some(&self.win)),
            _ => {
                let Some(d) = designer else { return self.say("Open a window design first.") };
                match name {
                    "show-code" => d.show_code(),
                    "try" => d.try_it(),
                    "duplicate" => d.duplicate(),
                    "delete" => d.delete(),
                    "front" => d.order(true),
                    "back" => d.order(false),
                    "left" => d.align(0, 0),
                    "middle-across" => d.align(0, 1),
                    "right" => d.align(0, 2),
                    "top" => d.align(1, 0),
                    "middle-down" => d.align(1, 1),
                    "bottom-edge" => d.align(1, 2),
                    _ => {}
                }
            }
        }
    }

    fn say(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::builder().title(glib::markup_escape_text(text)).timeout(4).build());
    }

    // ── files and tabs ──

    fn list_files(self: &Rc<Self>) {
        fn add(m: &Rc<Win>, dir: &Path, depth: i32, out: &mut Vec<(PathBuf, bool)>, watch: &mut Vec<PathBuf>) {
            watch.push(dir.into());
            let mut all: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| !hidden(&e.file_name().to_string_lossy())).map(|e| e.path()).collect();
            all.sort_by_key(|p| (!p.ends_with("satchel.toml"), !p.is_dir(), p.file_name().map(|n| n.to_string_lossy().to_lowercase())));
            for p in all {
                let (dir, open) = (p.is_dir(), m.unfolded.borrow().contains(&p));
                let row = gtk::Box::builder().spacing(8).margin_start(2 + depth * 16).build();
                let arrow = gtk::Image::builder().icon_name("pan-end-symbolic").css_classes(if open { vec!["arrow", "open"] } else { vec!["arrow"] }).build();
                arrow.set_opacity(if dir { 1.0 } else { 0.0 });
                row.append(&arrow);
                let icon = gtk::Image::from_icon_name(if !dir { icon_for(&p) } else if open { "folder-open-symbolic" } else { "folder-symbolic" });
                icon.add_css_class(if dir { "k-folder" } else { color_for(&p) });
                row.append(&icon);
                let name = if p.ends_with("satchel.toml") { "App Settings".into() } else { p.file_name().unwrap_or_default().to_string_lossy() };
                row.append(&gtk::Label::builder().label(name).ellipsize(gtk::pango::EllipsizeMode::End).xalign(0.0).build());
                m.files.append(&row);
                out.push((p.clone(), dir));
                if dir && open {
                    add(m, &p, depth + 1, out, watch);
                }
            }
        }
        self.files.remove_all();
        let (mut out, mut watch) = (Vec::new(), Vec::new());
        add(self, &self.root, 0, &mut out, &mut watch);
        self.paths.replace(out);
        let monitors = watch.iter().filter_map(|d| gio::File::for_path(d).monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE).ok());
        let monitors: Vec<_> = monitors.inspect(|mon| {
            let w = Rc::downgrade(self);
            mon.connect_changed(move |_, f, _, e| {
                let name = f.basename().unwrap_or_default().to_string_lossy().into_owned();
                if matches!(e, gio::FileMonitorEvent::Created | gio::FileMonitorEvent::Deleted) && !hidden(&name) {
                    let w = w.clone();
                    glib::idle_add_local_once(move || if let Some(m) = w.upgrade() { m.list_files() });
                }
            });
        }).collect();
        self.monitors.replace(monitors);
    }

    fn page(&self) -> Option<Rc<Page>> {
        let t = self.tabs.selected_page()?;
        self.pages.borrow().iter().find(|p| p.tab == t).cloned()
    }

    fn open_page(&self, path: &Path) -> Option<Rc<Page>> {
        self.pages.borrow().iter().find(|p| p.path == path).cloned()
    }

    fn show(self: &Rc<Self>, path: &Path) -> Option<Rc<Page>> {
        if let Some(p) = self.open_page(path) {
            self.tabs.set_selected_page(&p.tab);
            return Some(p);
        }
        let name = path.file_name()?.to_string_lossy().into_owned();
        let stack = gtk::Stack::builder().transition_type(gtk::StackTransitionType::RotateLeftRight).transition_duration(320).vexpand(true).build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let (mut editor, mut designer, mut info) = (None, None, None);
        if matches!(icon_for(path), "image-x-generic-symbolic") {
            stack.add_named(&gtk::Picture::builder().file(&gio::File::for_path(path)).content_fit(gtk::ContentFit::ScaleDown).build(), Some("visual"));
        } else {
            let e = match Editor::open(path, self.help.clone()) {
                Ok(e) => e,
                Err(e) => {
                    self.say(&format!("{name}: {e}"));
                    return None;
                }
            };
            let visual: Option<gtk::Widget> = if name == "satchel.toml" {
                let i = Info::new(&e.buffer, self.root.clone());
                Some(info.insert(i).root.clone().upcast())
            } else if name.ends_with(".ui") {
                let (w, p) = (Rc::downgrade(self), path.to_owned());
                let d = Designer::new(&e.buffer, self.root.join("resources"), move |a| if let Some(m) = w.upgrade() { m.asked(&p, a) });
                Some(designer.insert(d).root.clone().upcast())
            } else {
                None
            };
            if let Some(v) = visual {
                stack.add_titled(&v, Some("visual"), if info.is_some() { "Settings" } else { "Design" });
                stack.add_titled(&e.root, Some("code"), "Code");
                let bar = gtk::CenterBox::builder().css_classes(["page-bar"]).build();
                bar.set_center_widget(Some(&segments(&stack)));
                root.append(&bar);
            } else {
                stack.add_named(&e.root, Some("code"));
            }
            editor = Some(e);
        }
        root.append(&stack);
        let tab = self.tabs.append(&root);
        tab.set_title(&name);
        tab.set_icon(Some(&gio::ThemedIcon::new(icon_for(path))));
        if let Some(e) = &editor {
            let (t, n) = (tab.clone(), name.clone());
            e.buffer.connect_modified_changed(move |b| t.set_title(&if b.is_modified() { format!("● {n}") } else { n.clone() }));
        }
        let page = Rc::new(Page { path: path.into(), editor, designer, _info: info, stack, tab });
        self.pages.borrow_mut().push(page.clone());
        self.tabs.set_selected_page(&page.tab);
        self.notes(&page);
        Some(page)
    }

    fn store(&self, p: &Page) -> bool {
        let Some(e) = p.editor.as_ref().filter(|e| e.buffer.is_modified()) else { return true };
        match e.save() {
            Ok(()) => true,
            Err(why) => {
                self.say(&format!("{} was not saved: {why}", p.path.display()));
                false
            }
        }
    }

    fn save(self: &Rc<Self>, p: &Rc<Page>) {
        let (m, p) = (self.clone(), p.clone());
        glib::spawn_future_local(async move {
            if let Some(e) = &p.editor {
                e.tidy().await;
            }
            if m.store(&p) {
                m.make(Goal::Check);
            }
        });
    }

    fn save_all(&self) -> bool {
        let all = self.pages.borrow().clone();
        all.iter().map(|p| self.store(p)).fold(true, |a, b| a && b)
    }

    /// Another program changed files: show them as they are now.
    fn catch_up(&self) {
        for p in self.pages.borrow().iter() {
            if let Some(e) = p.editor.as_ref().filter(|e| !e.buffer.is_modified()) {
                if let Some(now) = std::fs::read_to_string(&p.path).ok().filter(|t| *t != e.text()) {
                    replace(&e.buffer, &now);
                    e.buffer.set_modified(false);
                }
            }
        }
    }

    fn new_file(self: &Rc<Self>, design: bool) {
        let me = self.clone();
        self.prompt(if design { "New Window Design" } else { "New Rust File" }, "Small letters, numbers and _, like “settings”.", "", move |name| {
            if !code::good_name(&name) || name == "main" {
                return me.say("Use small letters, numbers and _, and start with a letter.");
            }
            let src = me.root.join("src");
            let (rs, ui) = (src.join(format!("{name}.rs")), src.join(format!("{name}.ui")));
            if rs.exists() || design && ui.exists() {
                return me.say("There is already a file with this name.");
            }
            let text = if design { format!("use satchel::ui::Design;\nuse satchel::ui::gtk::{{self, prelude::*}};\n\n/// What {name}.ui shows; put it into a window.\npub fn view() -> gtk::Widget {{\n    let design = Design::load(include_str!(\"{name}.ui\"));\n\n    design.content()\n}}\n") } else { String::new() };
                    let done = std::fs::write(&rs, text).and_then(|_| if design { std::fs::write(&ui, Doc::default().xml()) } else { Ok(()) });
            if let Err(e) = done {
                return me.say(&format!("Not made: {e}"));
            }
            // main.rs has to know about it.
            if let Some(e) = me.show(&src.join("main.rs")).and_then(|p| p.editor.clone()) {
                let t = e.text();
                let at = t.lines().take_while(|l| l.starts_with("//!") || l.starts_with("#![")).map(|l| l.len() + 1).sum::<usize>().min(t.len());
                e.buffer.insert(&mut iter_at_byte(&e.buffer, at), &format!("mod {name};\n"));
                let _ = e.save();
            }
            me.show(if design { &ui } else { &rs });
        });
    }

    fn prompt(&self, title: &str, body: &str, text: &str, done: impl Fn(String) + 'static) {
        let e = gtk::Entry::builder().text(text).activates_default(true).build();
        let d = adw::AlertDialog::builder().heading(title).body(body).extra_child(&e).default_response("ok").close_response("no").build();
        d.add_responses(&[("no", "Cancel"), ("ok", "OK")]);
        d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        let t = e.clone();
        d.connect_response(Some("ok"), move |_, _| done(t.text().trim().to_owned()));
        d.present(Some(&self.win));
        e.grab_focus();
    }

    // ── the designer asks ──

    fn asked(self: &Rc<Self>, ui: &Path, a: Ask) {
        match a {
            Ask::Say(t) => self.say(&t),
            Ask::Renamed(old, new) => {
                for (p, text) in self.rust_for(ui) {
                    let now = code::rename(&text, &old, &new);
                    if now == text {
                        continue;
                    }
                    match self.open_page(&p).and_then(|p| p.editor.clone()) {
                        Some(e) => replace(&e.buffer, &now),
                        None => if let Err(e) = std::fs::write(&p, now) { self.say(&format!("{}: {e}", p.display())) },
                    }
                }
            }
            Ask::Code(e) => {
                let name = ui.file_name().unwrap_or_default().to_string_lossy();
                for (p, text) in self.rust_for(ui) {
                    let Some((now, at)) = code::handler(&text, &name, &e) else { continue };
                    if let Some(ed) = self.show(&p).and_then(|p| p.editor.clone()) {
                        replace(&ed.buffer, &now);
                        ed.reveal(&iter_at_byte(&ed.buffer, at));
                    }
                    return;
                }
                self.say(&format!("No code shows this window yet. Write: Design::load(include_str!(\"{name}\"))"));
            }
        }
    }

    /// The Rust files that load this design, with their text as it is now.
    fn rust_for(&self, ui: &Path) -> Vec<(PathBuf, String)> {
        let mut all = Vec::new();
        walk(&self.root.join("src"), &mut all);
        let key = format!("include_str!(\"{}\")", ui.file_name().unwrap_or_default().to_string_lossy());
        all.into_iter().filter(|p| p.extension().is_some_and(|e| e == "rs") && p.parent() == ui.parent()).filter_map(|p| { let t = self.text(&p)?; t.contains(&key).then_some((p, t)) }).collect()
    }

    fn text(&self, p: &Path) -> Option<String> {
        match self.open_page(p).and_then(|p| p.editor.clone()) {
            Some(e) => Some(e.text()),
            None => std::fs::read_to_string(p).ok(),
        }
    }

    // ── building and running ──

    fn activity(&self, text: &str, look: &str) {
        self.status.set_label(text);
        for c in ["busy", "good", "bad"] {
            self.activity.remove_css_class(c);
        }
        if !look.is_empty() {
            self.activity.add_css_class(look);
        }
        self.progress.set_visible(look == "busy");
    }

    fn make(self: &Rc<Self>, goal: Goal) {
        if self.busy.get() {
            // The running check is about older text; the next one starts by itself.
            if goal == Goal::Check { self.again.set(true) } else { self.say("Still busy with the last build. Try again in a moment.") }
            return;
        }
        if goal != Goal::Check && !self.save_all() {
            return;
        }
        if goal == Goal::Run {
            self.stop();
        }
        self.busy.set(true);
        self.activity(if goal == Goal::Check { "Checking…" } else { "Building…" }, "busy");
        let (tell, news) = async_channel::unbounded();
        let root = self.root.clone();
        std::thread::spawn(move || {
            let work = || -> Result<Option<PathBuf>, Problem> {
                let p = Project::find(&root)?;
                let built = p.build(matches!(goal, Goal::Satch | Goal::Install), |e| {
                    let _ = tell.send_blocking(match e {
                        Event::Step(s) => News::Step(s.into()),
                        Event::Finding(f) => News::Finding(f),
                    });
                })?;
                if built.is_none() || matches!(goal, Goal::Check | Goal::Run) {
                    return Ok(built);
                }
                let out = p.pack(&satchel_build::key_path())?;
                // Read back what others will read.
                satchel_format::Opened::open(&out)?;
                if goal == Goal::Install {
                    host::install(&out)?;
                }
                Ok(Some(out))
            };
            let r = work();
            let _ = tell.send_blocking(News::Done(r));
        });
        let w = Rc::downgrade(self);
        let pulse = glib::timeout_add_local(std::time::Duration::from_millis(60), { let p = self.progress.clone(); move || { p.pulse(); glib::ControlFlow::Continue } });
        glib::spawn_future_local(async move {
            let mut found: Vec<Issue> = Vec::new();
            while let Ok(n) = news.recv().await {
                let Some(m) = w.upgrade() else { break };
                match n {
                    News::Step(s) => m.status.set_label(&format!("Building… {s}")),
                    News::Finding(f) => found.push(f.into()),
                    News::Done(r) => {
                        m.busy.set(false);
                        m.finish(goal, r, std::mem::take(&mut found));
                    }
                }
            }
            pulse.remove();
        });
    }

    fn finish(self: &Rc<Self>, goal: Goal, r: Result<Option<PathBuf>, Problem>, mut found: Vec<Issue>) {
        let done = match r {
            Ok(d) => d,
            Err(p) => {
                // What satchel.toml or Cargo.toml says wrong comes with its line.
                let line = p.message.split_once("line ").and_then(|l| l.1.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()).unwrap_or(0);
                let file = if p.message.contains("Cargo.toml") { Some("Cargo.toml") } else if Project::find(&self.root).is_err() { Some("satchel.toml") } else { None };
                found.push(Issue { error: true, message: p.message, file: file.map(|f| self.root.join(f)), line, column: 1, code: String::new(), meaning: None, fix: Some(p.fix), change: None });
                None
            }
        };
        let errors = found.iter().filter(|i| i.error).count();
        let warnings = found.len() - errors;
        self.found.replace(found);
        self.refresh();
        match (&done, errors) {
            (None, n) => {
                self.activity(&if n == 1 { "1 error".to_owned() } else { format!("{n} errors") }, "bad");
                self.lists.set_visible_child_name("issues");
                self.bottom.set_reveal_child(true);
            }
            (Some(_), _) if goal == Goal::Check => self.activity(&match warnings { 0 => "No errors".to_owned(), 1 => "No errors, 1 warning".into(), n => format!("No errors, {n} warnings") }, ""),
            (Some(p), _) if goal == Goal::Run => self.run(p),
            (Some(p), _) => {
                self.activity("Built", "good");
                self.built.replace(Some(p.clone()));
                let size = std::fs::metadata(p).map_or(0.0, |m| m.len() as f64 / 1e6);
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                let t = adw::Toast::builder().title(glib::markup_escape_text(&if goal == Goal::Install { if host::satchel() { format!("{name} is built, and MAN asked to add it") } else { format!("{name} is in your Satchels now") } } else { format!("{name} is ready to share ({size:.1} MB)") })).button_label("Show in Files").action_name("win.reveal").timeout(8).build();
                self.toasts.add_toast(t);
            }
        }
        if self.again.replace(false) {
            self.make(Goal::Check);
        }
    }

    fn print(&self, text: &str) {
        let b = self.output.buffer();
        b.insert(&mut b.end_iter(), text);
        // Keep the newest part only.
        if b.char_count() > 400_000 {
            b.delete(&mut b.start_iter(), &mut b.iter_at_offset(100_000));
        }
        let m = b.create_mark(None, &b.end_iter(), false);
        self.output.scroll_to_mark(&m, 0.0, false, 0.0, 1.0);
        b.delete_mark(&m);
    }

    fn run(self: &Rc<Self>, stage: &Path) {
        self.output.buffer().set_text("");
        let (child, pipes) = match host::run(&self.root, stage) {
            Ok(c) => c,
            Err(p) => {
                self.found.replace(vec![Issue { error: true, message: p.message, file: None, line: 0, column: 0, code: String::new(), meaning: None, fix: Some(p.fix), change: None }]);
                self.refresh();
                self.lists.set_visible_child_name("issues");
                self.bottom.set_reveal_child(true);
                return self.activity("Cannot run here", "bad");
            }
        };
        let (tell, lines) = async_channel::unbounded();
        for r in pipes {
            let tell = tell.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(r);
                let mut l = Vec::new();
                while r.read_until(b'\n', &mut l).unwrap_or(0) > 0 {
                    if tell.send_blocking(String::from_utf8_lossy(&l).into_owned()).is_err() {
                        return;
                    }
                    l.clear();
                }
            });
        }
        drop(tell);
        let id = self.runs.get() + 1;
        self.runs.set(id);
        self.child.replace(Some(child));
        self.activity("Running", "good");
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let (mut panic, mut code): (Option<Issue>, _) = (None, None);
            while let Ok(l) = lines.recv().await {
                let Some(m) = w.upgrade() else { return };
                let last = host::end(&l);
                let l = if last.is_some() { l.split('\0').next().unwrap_or("").to_owned() } else { l };
                code = last.or(code);
                m.print(&l);
                // thread 'main' panicked at src/main.rs:12:5:
                if let Some(p) = panic.as_mut().filter(|p| p.message.is_empty()) {
                    p.message = l.trim().into();
                } else if let Some((_, at)) = l.split_once("panicked at ").filter(|_| panic.is_none()) {
                    let mut parts = at.trim().trim_end_matches(':').rsplitn(3, ':');
                    let (c, n, f) = (parts.next(), parts.next(), parts.next());
                    let num = |t: Option<&str>| t.and_then(|t| t.parse().ok()).unwrap_or(0);
                    let file = f.map(|f| m.root.join(f)).filter(|f| f.is_file());
                    panic = Some(Issue { error: true, message: String::new(), line: num(n), column: num(c), code: file.as_ref().and_then(|f| m.text(f)).and_then(|t| Some(t.lines().nth(num(n).checked_sub(1)?)?.trim().to_owned())).unwrap_or_default(), file, meaning: Some("The app stopped here while it was running.".into()), fix: None, change: None });
                }
            }
            let Some(m) = w.upgrade() else { return };
            // Stopped by hand, or already another run?
            let mine = m.runs.get() == id && m.child.borrow().is_some();
            let ok = if mine { m.child.take().is_some_and(|mut c| c.went_well(code)) } else { true };
            if let Some(p) = panic {
                m.found.borrow_mut().push(p);
                m.refresh();
                m.lists.set_visible_child_name("issues");
                m.bottom.set_reveal_child(true);
                m.activity("The app stopped with an error", "bad");
            } else if !ok {
                m.lists.set_visible_child_name("output");
                m.bottom.set_reveal_child(true);
                m.activity("The app ended with an error", "bad");
            } else if mine && !m.busy.get() {
                m.activity("Ready", "");
            }
        });
    }

    fn stop(&self) {
        if let Some(mut c) = self.child.take() {
            c.stop();
            self.activity("Stopped", "");
        }
    }

    fn reveal(&self) {
        let p = self.built.borrow().clone().or_else(|| Project::find(&self.root).ok().map(|p| p.output())).filter(|p| p.is_file());
        match p {
            Some(p) if host::satchel() => { if let Err(e) = host::reveal(&p) { self.say(&e.message) } }
            Some(p) => gtk::FileLauncher::new(Some(&gio::File::for_path(p))).open_containing_folder(Some(&self.win), gio::Cancellable::NONE, |_| ()),
            None => self.say("Nothing is built yet. Press Build."),
        }
    }

    // ── issues ──

    /// rust-analyzer found something while typing.
    fn hear(self: &Rc<Self>, v: &Value) {
        let Some(p) = v["uri"].as_str().and_then(lsp::path) else { return };
        let text = self.text(&p).unwrap_or_default();
        let list = v["diagnostics"].as_array().into_iter().flatten().filter(|d| d["severity"] == 1).map(|d| {
            let line = d["range"]["start"]["line"].as_u64().unwrap_or(0) as usize;
            let code = text.lines().nth(line).unwrap_or("");
            let byte = d["range"]["start"]["character"].as_u64().unwrap_or(0) as usize;
            Issue { error: true, message: d["message"].as_str().unwrap_or("").into(), file: Some(p.clone()), line: line + 1, column: code.get(..byte).map_or(1, |s| s.chars().count() + 1), code: code.trim().into(), meaning: None, fix: None, change: None }
        }).collect();
        self.live.borrow_mut().insert(p, list);
        self.refresh();
    }

    fn refresh(self: &Rc<Self>) {
        // For text that was changed since the last check only the live words count.
        let changed: HashSet<PathBuf> = self.pages.borrow().iter().filter(|p| p.editor.as_ref().is_some_and(|e| e.buffer.is_modified())).map(|p| p.path.clone()).collect();
        let mut all: Vec<Issue> = self.found.borrow().iter().filter(|i| i.file.as_ref().is_none_or(|f| !changed.contains(f))).cloned().collect();
        for f in &changed {
            all.extend(self.live.borrow().get(f).into_iter().flatten().cloned());
        }
        all.sort_by_key(|i| !i.error);
        self.issues.remove_all();
        for i in &all {
            self.issues.append(&self.card(i));
        }
        let n = all.len();
        self.lists.page(&self.lists.child_by_name("issues").unwrap()).set_title(&if n > 0 { format!("Issues ({n})") } else { "Issues".into() });
        self.shown.replace(all);
        self.at_issue.set(0);
        let pages = self.pages.borrow().clone();
        pages.iter().for_each(|p| self.notes(p));
    }

    fn notes(&self, p: &Page) {
        if let Some(e) = &p.editor {
            e.set_notes(self.shown.borrow().iter().filter(|i| i.file.as_deref() == Some(&p.path) && i.line > 0).map(|i| Note { line: i.line, column: i.column, error: i.error, text: match &i.fix { Some(f) => format!("{}\nHow to fix it: {f}", i.message), None => i.message.clone() } }).collect());
        }
    }

    fn card(self: &Rc<Self>, i: &Issue) -> gtk::ListBoxRow {
        let v = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).hexpand(true).build();
        let line = |t: &str, class: &[&str]| gtk::Label::builder().label(t).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(false).css_classes(class.to_vec()).build();
        v.append(&line(&i.message, &["heading"]));
        if let Some(f) = &i.file {
            let f = f.strip_prefix(&self.root).unwrap_or(f).display();
            v.append(&line(&if i.line > 0 { format!("{f}, line {}", i.line) } else { f.to_string() }, &["dim-label", "caption"]));
        }
        if !i.code.is_empty() {
            let l = line(&i.code, &["issue-code"]);
            l.set_halign(gtk::Align::Start);
            v.append(&l);
        }
        if let Some(m) = &i.meaning {
            v.append(&line(m, &[]));
        }
        if let Some(f) = &i.fix {
            v.append(&line(&format!("How to fix it: {f}"), &["fix"]));
        }
        let h = gtk::Box::builder().spacing(12).css_classes(["issue"]).build();
        h.append(&gtk::Image::builder().icon_name(if i.error { "dialog-error-symbolic" } else { "dialog-warning-symbolic" }).valign(gtk::Align::Start).css_classes([if i.error { "is-error" } else { "is-warning" }]).build());
        h.append(&v);
        if let Some(c) = i.change.clone() {
            let b = gtk::Button::builder().label("Fix It").valign(gtk::Align::Center).css_classes(["go", "suggested-action", "pill"]).build();
            let w = Rc::downgrade(self);
            b.connect_clicked(move |_| if let Some(m) = w.upgrade() { m.fix(&c) });
            h.append(&b);
        }
        gtk::ListBoxRow::builder().child(&h).activatable(i.file.is_some()).css_classes(["issue-row"]).build()
    }

    fn fix(self: &Rc<Self>, c: &Change) {
        let Some(p) = self.show(&c.file) else { return };
        let Some(e) = p.editor.clone() else { return };
        let mut t = e.text();
        if e.buffer.is_modified() || t.get(c.start..c.end).is_none() {
            return self.say("The text changed since the last check. Save, and try again.");
        }
        t.replace_range(c.start..c.end, &c.text);
        replace(&e.buffer, &t);
        e.reveal(&iter_at_byte(&e.buffer, c.start));
        self.save(&p);
    }

    fn go_to(self: &Rc<Self>, n: usize) {
        let Some(i) = self.shown.borrow().get(n).cloned() else { return };
        let Some(p) = i.file.and_then(|f| self.show(&f)) else { return };
        if let Some(e) = p.editor.as_ref().filter(|_| i.line > 0) {
            p.stack.set_visible_child_name("code");
            e.go(i.line, i.column);
        }
    }

    // ── finding ──

    /// A list to type into: title, words below, icon, what it does.
    fn choose(&self, hint: &str, items: Vec<(String, String, String, Rc<dyn Fn()>)>) {
        let list = gtk::ListBox::builder().css_classes(["boxed-list"]).valign(gtk::Align::Start).build();
        let search = gtk::SearchEntry::builder().placeholder_text(hint).build();
        let v = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_top(16).margin_bottom(16).margin_start(16).margin_end(16).build();
        v.append(&search);
        v.append(&gtk::ScrolledWindow::builder().child(&list).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build());
        let d = adw::Dialog::builder().child(&v).content_width(620).content_height(460).title(hint).build();
        let (items, now) = (Rc::new(items), Rc::new(RefCell::new(Vec::<usize>::new())));
        let fill = {
            let (items, now, list) = (items.clone(), now.clone(), list.clone());
            move |q: &str| {
                let q = q.to_lowercase();
                let mut fit: Vec<usize> = (0..items.len()).filter(|i| items[*i].0.to_lowercase().contains(&q) || items[*i].1.to_lowercase().contains(&q)).collect();
                fit.sort_by_key(|i| !items[*i].0.to_lowercase().starts_with(&q));
                fit.truncate(100);
                list.remove_all();
                for i in &fit {
                    let (t, s, icon, _) = &items[*i];
                    let r = adw::ActionRow::builder().title(glib::markup_escape_text(t)).subtitle(glib::markup_escape_text(s)).title_lines(1).activatable(true).build();
                    r.add_prefix(&gtk::Image::from_icon_name(icon));
                    list.append(&r);
                }
                list.select_row(list.row_at_index(0).as_ref());
                now.replace(fit);
            }
        };
        fill("");
        search.connect_search_changed(move |s| fill(&s.text()));
        let go = {
            let (d, items, now) = (d.clone(), items, now);
            move |n: i32| {
                let f = now.borrow().get(n as usize).map(|i| items[*i].3.clone());
                d.close();
                if let Some(f) = f {
                    f();
                }
            }
        };
        search.connect_activate({ let (l, go) = (list.clone(), go.clone()); move |_| go(l.selected_row().map_or(0, |r| r.index())) });
        list.connect_row_activated(move |_, r| go(r.index()));
        let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        keys.connect_key_pressed({
            let l = list.clone();
            move |_, k, _, _| {
                let by = match k { gdk::Key::Down => 1, gdk::Key::Up => -1, _ => return glib::Propagation::Proceed };
                if let Some(r) = l.row_at_index((l.selected_row().map_or(0, |r| r.index()) + by).max(0)) {
                    l.select_row(Some(&r));
                }
                glib::Propagation::Stop
            }
        });
        search.add_controller(keys);
        d.present(Some(&self.win));
        search.grab_focus();
    }

    fn quick(self: &Rc<Self>) {
        let mut all = Vec::new();
        walk(&self.root, &mut all);
        let items = all.into_iter().map(|p| {
            let w = Rc::downgrade(self);
            let short = p.strip_prefix(&self.root).unwrap_or(&p).display().to_string();
            (p.file_name().unwrap_or_default().to_string_lossy().into_owned(), short, icon_for(&p).into(), Rc::new(move || if let Some(m) = w.upgrade() { m.show(&p); }) as Rc<dyn Fn()>)
        }).collect();
        self.choose("Open Quickly", items);
    }

    fn commands(self: &Rc<Self>) {
        let mut items: Vec<(String, String, String, Rc<dyn Fn()>)> = Vec::new();
        for (menu, list) in MENUS {
            for (t, a, keys) in list.iter().filter(|i| !i.0.is_empty() && i.1 != "commands") {
                let w = Rc::downgrade(self);
                let keys = gtk::accelerator_parse(*keys).map(|(k, m)| gtk::accelerator_get_label(k, m).to_string()).unwrap_or_default();
                items.push((t.to_string(), if keys.is_empty() { menu.to_string() } else { format!("{menu}  ·  {keys}") }, "system-run-symbolic".into(), Rc::new(move || if let Some(m) = w.upgrade() { m.act(a) })));
            }
        }
        for (n, (p, c)) in self.plugins.borrow().iter().enumerate() {
            let w = Rc::downgrade(self);
            items.push((c.clone(), p.name.clone(), "application-x-addon-symbolic".into(), Rc::new(move || if let Some(m) = w.upgrade() { let _ = gtk::prelude::WidgetExt::activate_action(&m.win, &format!("win.plugin-{n}"), None); })));
        }
        self.choose("All Commands", items);
    }

    fn find_all(self: &Rc<Self>) {
        let mut all = Vec::new();
        walk(&self.root, &mut all);
        let mut items: Vec<(String, String, String, Rc<dyn Fn()>)> = Vec::new();
        for p in all {
            let Some(t) = self.text(&p).filter(|t| t.len() < 1 << 20) else { continue };
            let short = p.strip_prefix(&self.root).unwrap_or(&p).display().to_string();
            for (n, l) in t.lines().enumerate().filter(|l| !l.1.trim().is_empty()) {
                let (w, p) = (Rc::downgrade(self), p.clone());
                items.push((l.trim().chars().take(160).collect(), format!("{short}, line {}", n + 1), icon_for(&p).into(), Rc::new(move || if let Some(g) = w.upgrade().and_then(|m| m.show(&p)) {
                    g.stack.set_visible_child_name("code");
                    if let Some(e) = &g.editor {
                        e.go(n + 1, 1);
                    }
                })));
            }
        }
        self.choose("Find in the Whole App", items);
    }

    fn definition(self: &Rc<Self>, e: Rc<Editor>) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            let v = e.ask_here("textDocument/definition", json!({})).await.unwrap_or_default();
            let v = if v.is_array() { v[0].clone() } else { v };
            let p = v["uri"].as_str().or(v["targetUri"].as_str()).and_then(lsp::path);
            let r = if v["targetSelectionRange"].is_object() { &v["targetSelectionRange"] } else { &v["range"] };
            match p.and_then(|p| me.show(&p)).and_then(|p| p.editor.clone()) {
                Some(e) => e.go(r["start"]["line"].as_u64().unwrap_or(0) as usize + 1, r["start"]["character"].as_u64().unwrap_or(0) as usize + 1),
                None => me.say("Put the cursor on a name first."),
            }
        });
    }

    fn rename(self: &Rc<Self>, e: Rc<Editor>) {
        let me = self.clone();
        let mut a = e.buffer.iter_at_mark(&e.buffer.get_insert());
        let mut b = a;
        if !a.starts_word() { a.backward_word_start(); }
        if !b.ends_word() { b.forward_word_end(); }
        let word = e.buffer.text(&a, &b, false);
        self.prompt("Rename Everywhere", "", &word, move |new| {
            let (me, e) = (me.clone(), e.clone());
            glib::spawn_future_local(async move {
                let Some(v) = e.ask_here("textDocument/rename", json!({ "newName": new })).await else { return me.say("This cannot be renamed to that.") };
                let mut edits: Vec<(PathBuf, Value)> = v["changes"].as_object().into_iter().flatten().filter_map(|(u, e)| Some((lsp::path(u)?, e.clone()))).collect();
                edits.extend(v["documentChanges"].as_array().into_iter().flatten().filter_map(|c| Some((lsp::path(c["textDocument"]["uri"].as_str()?)?, c["edits"].clone()))));
                for (p, list) in edits.into_iter().filter(|(p, _)| p.starts_with(&me.root)) {
                    if let Some(e) = me.show(&p).and_then(|p| p.editor.clone()) {
                        apply(&e.buffer, &list);
                    }
                }
            });
        });
    }

    // ── plugins ──

    fn add_plugin(self: &Rc<Self>, p: &Rc<Plugin>, commands: &[Value]) {
        let section = gio::Menu::new();
        for c in commands.iter().take(40) {
            let (Some(id), Some(title)) = (c["id"].as_str().map(str::to_owned), c["title"].as_str()) else { continue };
            let n = self.plugins.borrow().len();
            self.plugins.borrow_mut().push((p.clone(), title.into()));
            let a = gio::SimpleAction::new(&format!("plugin-{n}"), None);
            let (w, p) = (Rc::downgrade(self), p.clone());
            a.connect_activate(move |_, _| if let Some(m) = w.upgrade() { m.use_plugin(&p, &id) });
            self.win.add_action(&a);
            let own: HashSet<&str> = MENUS.iter().flat_map(|m| m.1).map(|i| i.2).collect();
            // A plugin cannot take over Atelier's own keys.
            if let (Some(k), Some(app)) = (c["keys"].as_str().filter(|k| !k.is_empty() && !own.contains(k)), self.win.application()) {
                app.set_accels_for_action(&format!("win.plugin-{n}"), &[k]);
            }
            section.append(Some(title), Some(&format!("win.plugin-{n}")));
        }
        self.plugin_menu.append_section(Some(&p.name), &section);
    }

    fn use_plugin(self: &Rc<Self>, p: &Rc<Plugin>, command: &str) {
        let Some(page) = self.page() else { return self.say("Open a file first.") };
        let Some(e) = page.editor.clone() else { return };
        let (m, p, command) = (self.clone(), p.clone(), command.to_owned());
        glib::spawn_future_local(async move {
            let text = e.text();
            let byte = |i: gtk::TextIter| e.buffer.text(&e.buffer.start_iter(), &i, true).len();
            let i = e.buffer.iter_at_mark(&e.buffer.get_insert());
            let (a, b) = e.buffer.selection_bounds().map_or((byte(i), byte(i)), |(a, b)| (byte(a), byte(b)));
            let file = page.path.strip_prefix(&m.root).unwrap_or(&page.path).display().to_string();
            let Some(answers) = p.ask(&command, &file, &text, (a, b)).await else { return m.say(&format!("{} did not answer.", p.name)) };
            let mut now = text.clone();
            for v in answers.as_array().into_iter().flatten() {
                if let Some(t) = v["replace"].as_str() {
                    now = format!("{}{t}{}", &text[..a], &text[b..]);
                } else if let Some(t) = v["replace_all"].as_str() {
                    now = t.into();
                } else if let Some(t) = v["message"].as_str() {
                    m.say(t);
                } else if v["issue"].is_object() {
                    let v = &v["issue"];
                    let line = v["line"].as_u64().unwrap_or(0) as usize;
                    let code = text.lines().nth(line.max(1) - 1).unwrap_or("").trim().to_owned();
                    m.found.borrow_mut().push(Issue { error: false, message: v["message"].as_str().unwrap_or("").into(), file: Some(page.path.clone()), line, column: 1, code, meaning: None, fix: v["fix"].as_str().filter(|f| !f.is_empty()).map(Into::into), change: None });
                    m.refresh();
                    m.bottom.set_reveal_child(true);
                }
            }
            if e.text() == text {
                replace(&e.buffer, &now);
            } else {
                m.say("The text changed while the plugin worked; nothing was replaced.");
            }
        });
    }
}

/// Is Rust ready? Done beside the window.
pub fn rust_ready(done: impl FnOnce(bool) + 'static) {
    background(|| satchel_build::has("cargo") && satchel_build::has("rust-analyzer"), done);
}
