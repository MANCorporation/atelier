//! Atelier: design, write and build apps for MAN.
mod code;
mod design;
mod designer;
mod editor;
mod elements;
mod host;
mod info;
mod lsp;
mod plugins;
mod window;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use satchel::ui::{adw, background, gtk};
use satchel_build::Kind;
use std::path::{Path, PathBuf};

pub const ICON: &str = "com.mancorporation.Atelier";

fn main() -> glib::ExitCode {
    host::prepare();
    // As a Satchel its windows carry the Satchel's id, so that the dock knows them.
    let id = if host::satchel() { satchel::id() } else { ICON.into() };
    if host::satchel() {
        glib::set_prgname(Some(&id));
    }
    let app = adw::Application::builder().application_id(id).flags(if host::satchel() { gio::ApplicationFlags::NON_UNIQUE } else { gio::ApplicationFlags::HANDLES_OPEN }).build();
    app.connect_startup(|app| {
        satchel::ui::init();
        if host::satchel() {
            satchel::ui::follow();
            let app = app.downgrade();
            satchel::ui::events(move |e| if let (satchel::Event::Opened { .. }, Some(app)) = (e, app.upgrade()) {
                match app.active_window() {
                    Some(w) => w.present(),
                    None => app.activate(),
                }
            });
        }
        let d = gdk::Display::default().expect("a desktop");
        let (css, colors) = (gtk::CssProvider::new(), gtk::CssProvider::new());
        css.load_from_string(include_str!("../data/style.css"));
        for p in [&css, &colors] {
            gtk::style_context_add_provider_for_display(&d, p, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
        }
        // Light or dark, as the desktop is, also when that changes.
        let look = move |s: &adw::StyleManager| colors.load_from_string(if s.is_dark() { include_str!("../data/dark.css") } else { include_str!("../data/light.css") });
        look(&adw::StyleManager::default());
        adw::StyleManager::default().connect_dark_notify(look);
        // Its own icons come with it, or are in its folder.
        let icons = gtk::IconTheme::for_display(&d);
        if host::satchel() {
            icons.add_search_path(satchel::resource("icons"));
        } else {
            for p in ["/data", "/data/icons"] {
                icons.add_search_path(format!("{}{p}", env!("CARGO_MANIFEST_DIR")));
            }
        }
    });
    app.connect_activate(welcome);
    app.connect_open(|app, files, _| {
        for p in files.iter().filter_map(|f| f.path()) {
            open(app, &p);
        }
    });
    app.run()
}

/// The style classes of Atelier's windows; `plain` where no MAN draws the panels.
pub fn dress(w: &adw::ApplicationWindow) {
    w.add_css_class("atelier");
    if !satchel::ui::glass::on_man() {
        w.add_css_class("plain");
    }
}

/// The icon of the app in this folder, or the Satchel when it has none.
pub fn app_icon(root: &Path, size: i32) -> gtk::Image {
    let i = gtk::Image::builder().pixel_size(size).build();
    match ["icon.svg", "icon.png"].iter().map(|f| root.join(f)).find(|p| p.is_file()) {
        Some(p) => i.set_from_file(Some(p)),
        None => i.set_from_gicon(&gio::ThemedIcon::from_names(&["satchel-app", "application-x-executable"])),
    }
    i
}

fn recent_file() -> PathBuf {
    glib::user_config_dir().join("atelier/recent")
}

fn recent() -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_to_string(recent_file()).unwrap_or_default().lines().map(PathBuf::from).filter(|p| p.join("satchel.toml").is_file()).collect();
    // Also those made or copied there without Atelier.
    let more: Vec<_> = host::projects().into_iter().filter(|p| !all.contains(p)).collect();
    all.extend(more);
    all
}

/// Opens the project this folder or file belongs to.
fn open(app: &adw::Application, path: &Path) -> bool {
    let Some(root) = path.canonicalize().ok().and_then(|p| p.ancestors().find(|d| d.join("satchel.toml").is_file()).map(Path::to_owned)) else {
        welcome(app);
        if let Some(w) = app.active_window() {
            adw::AlertDialog::builder().heading("This is not an app’s folder").body("An app’s folder has a file called satchel.toml in it. Make a new app, or choose another folder.").close_response("ok").build().tap(|d| d.add_response("ok", "OK")).present(Some(&w));
        }
        return false;
    };
    host::heal(&root);
    let mut all = recent();
    all.retain(|p| *p != root);
    all.insert(0, root.clone());
    let text: String = all.iter().take(12).map(|p| format!("{}\n", p.display())).collect();
    let _ = std::fs::create_dir_all(recent_file().parent().unwrap()).and_then(|_| std::fs::write(recent_file(), text));
    window::Win::open(app, root);
    true
}

trait Tap: Sized {
    fn tap(self, f: impl FnOnce(&Self)) -> Self {
        f(&self);
        self
    }
}
impl<T> Tap for T {}

fn app_of(w: &impl IsA<gtk::Window>) -> Option<adw::Application> {
    w.application().and_downcast()
}

pub fn ask_open(w: &adw::ApplicationWindow) {
    if host::satchel() {
        return choose_open(w);
    }
    let win = w.clone();
    gtk::FileDialog::builder().title("Open the App’s Folder").build().select_folder(Some(w), gio::Cancellable::NONE, move |f| {
        if let (Some(p), Some(app)) = (f.ok().and_then(|f| f.path()), app_of(&win)) {
            if open(&app, &p) && win.has_css_class("welcome") {
                win.close();
            }
        }
    });
}

/// As a Satchel, Atelier sees the folder Atelier only: its apps, to choose from.
fn choose_open(w: &adw::ApplicationWindow) {
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
    let d = adw::AlertDialog::builder().heading("Open App").body("To open an app from somewhere else, first move its folder into Atelier in your home folder.").close_response("no").build();
    d.add_response("no", "Cancel");
    let all = host::projects();
    for p in &all {
        let name = satchel_build::Project::find(p).map(|p| p.manifest.name).unwrap_or_else(|_| p.file_name().unwrap_or_default().to_string_lossy().into());
        let r = adw::ActionRow::builder().title(glib::markup_escape_text(&name)).subtitle(glib::markup_escape_text(&format!("~/Atelier/{}", p.file_name().unwrap_or_default().to_string_lossy()))).activatable(true).build();
        r.add_prefix(&app_icon(p, 32));
        list.append(&r);
    }
    let (win, dialog) = (w.clone(), d.clone());
    list.connect_row_activated(move |_, r| {
        dialog.close();
        if let (Some(app), Some(p)) = (app_of(&win), all.get(r.index() as usize)) {
            if open(&app, p) && win.has_css_class("welcome") {
                win.close();
            }
        }
    });
    if list.first_child().is_some() {
        d.set_extra_child(Some(&gtk::ScrolledWindow::builder().child(&list).propagate_natural_height(true).max_content_height(320).hscrollbar_policy(gtk::PolicyType::Never).build()));
    }
    d.present(Some(w));
}

pub fn ask_new(w: &adw::ApplicationWindow, kind: Kind) {
    let place = host::workshop();
    let name = adw::EntryRow::builder().title("Name").activates_default(true).build();
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
    list.append(&name);
    let wrong = gtk::Label::builder().wrap(true).css_classes(["error"]).visible(false).margin_top(8).build();
    let v = gtk::Box::new(gtk::Orientation::Vertical, 0);
    v.append(&list);
    v.append(&wrong);
    let d = adw::AlertDialog::builder().heading(if kind == Kind::Plugin { "New Plugin" } else { "New App" }).body("It gets its own folder in Atelier, in your home folder.").extra_child(&v).default_response("ok").close_response("no").build();
    d.add_responses(&[("no", "Cancel"), ("ok", "Make It")]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_response_enabled("ok", false);
    name.connect_changed({ let d = d.clone(); move |n| d.set_response_enabled("ok", !n.text().trim().is_empty()) });
    let win = w.clone();
    d.connect_response(Some("ok"), move |_, _| {
        let made = std::fs::create_dir_all(&place).map_err(|e| (e.to_string(), "Check your home folder.".to_owned())).and_then(|_| satchel_build::create(&place, name.text().trim(), kind).map_err(|p| (p.message, p.fix)));
        match (made, app_of(&win)) {
            (Ok(p), Some(app)) => {
                open(&app, &p);
                if win.has_css_class("welcome") {
                    win.close();
                }
            }
            (Err((what, fix)), _) => adw::AlertDialog::builder().heading(what).body(fix).close_response("ok").build().tap(|d| d.add_response("ok", "OK")).present(Some(&win)),
            _ => {}
        }
    });
    d.present(Some(w));
}

fn welcome(app: &adw::Application) {
    if let Some(w) = app.windows().into_iter().find(|w| w.has_css_class("welcome")) {
        return w.present();
    }
    let win = adw::ApplicationWindow::builder().application(app).title("Atelier").default_width(940).default_height(600).icon_name(ICON).build();
    dress(&win);
    win.add_css_class("welcome");
    let column = |spacing| gtk::Box::new(gtk::Orientation::Vertical, spacing);
    let label = |t: &str, class: &str| gtk::Label::builder().label(t).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes([class]).build();

    // What there is already, on the left.
    let recents = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["recents"]).build();
    recents.set_placeholder(Some(&gtk::Label::builder().label("The apps you make\nwill be here.").justify(gtk::Justification::Center).margin_top(150).css_classes(["dim-label"]).build()));
    for p in recent() {
        let text = column(0);
        text.set_valign(gtk::Align::Center);
        let name = satchel_build::Project::find(&p).map(|p| p.manifest.name).unwrap_or_else(|_| p.file_name().unwrap_or_default().to_string_lossy().into());
        let place = p.strip_prefix(glib::home_dir()).map_or_else(|_| p.display().to_string(), |r| format!("~/{}", r.display()));
        text.append(&label(&name, "app-name"));
        text.append(&label(&place, "app-about"));
        let face = gtk::Box::builder().spacing(11).build();
        face.append(&app_icon(&p, 34));
        face.append(&text);
        let row = gtk::ListBoxRow::builder().child(&face).build();
        row.update_property(&[gtk::accessible::Property::Label(&name)]);
        recents.append(&row);
    }
    let (w, all) = (win.clone(), recent());
    recents.connect_row_activated(move |_, r| if let (Some(app), Some(p)) = (app_of(&w), all.get(r.index() as usize)) { if open(&app, p) { w.close() } });
    let left = column(0);
    left.add_css_class("sidebar-pane");
    left.set_width_request(268);
    let title = gtk::Label::builder().label("Your Apps").css_classes(["heading"]).height_request(46).build();
    left.append(&gtk::WindowHandle::builder().child(&title).build());
    left.append(&gtk::ScrolledWindow::builder().child(&recents).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build());

    // What can be done, on the right.
    let hero = column(0);
    hero.set_valign(gtk::Align::Center);
    hero.append(&gtk::Image::builder().icon_name(ICON).pixel_size(112).halign(gtk::Align::Center).css_classes(["spring-in"]).build());
    let center = |t: &str, class: &str| gtk::Label::builder().label(t).css_classes([class]).build();
    hero.append(&center("Atelier", "hero-title"));
    hero.append(&center("Design, write and build apps for MAN", "hero-about"));
    let setup = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_top(18).build();
    hero.append(&setup);
    let cards = column(10);
    cards.set_margin_top(12);
    hero.append(&cards);
    let card = |icon: &str, color: &str, name: &str, about: &str, f: fn(&adw::ApplicationWindow)| {
        let text = column(1);
        text.set_valign(gtk::Align::Center);
        text.set_hexpand(true);
        text.append(&label(name, "first-name"));
        text.append(&label(about, "first-about"));
        let face = gtk::Box::builder().spacing(14).build();
        face.append(&gtk::Image::builder().icon_name(icon).valign(gtk::Align::Center).css_classes(["first-icon", color]).build());
        face.append(&text);
        face.append(&gtk::Image::builder().icon_name("go-next-symbolic").css_classes(["dim-label"]).build());
        let b = gtk::Button::builder().child(&face).css_classes(["first"]).build();
        b.update_property(&[gtk::accessible::Property::Label(name)]);
        let w = win.clone();
        b.connect_clicked(move |_| f(&w));
        cards.append(&b);
    };
    card("atelier-window-symbolic", "blue", "New App", "Start with a window you can draw in", |w| ask_new(w, Kind::Window));
    card("folder-open-symbolic", "warm", "Open App…", "Go on with an app you have in a folder", ask_open);
    card("application-x-addon-symbolic", "violet", "New Plugin", "Teach Atelier something new", |w| ask_new(w, Kind::Plugin));
    let right = column(0);
    right.add_css_class("content-pane");
    right.set_hexpand(true);
    right.append(&adw::HeaderBar::builder().show_title(false).build());
    let clamp = adw::Clamp::builder().maximum_size(430).child(&hero).margin_start(24).margin_end(24).margin_bottom(30).build();
    right.append(&gtk::ScrolledWindow::builder().child(&clamp).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build());
    let both = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    both.append(&left);
    both.append(&right);
    win.set_content(Some(&both));
    win.present();
    window::rust_ready(move |ready| if !ready { offer_rust(&setup) });
}

/// Apps are written in Rust; on a new computer it has to be fetched once.
fn offer_rust(place: &gtk::Box) {
    let g = adw::PreferencesGroup::builder().title("One Thing First").description("Apps are written in Rust. Atelier can set it up for you; it needs the internet and about 1.5 GB of space.").build();
    let r = adw::ButtonRow::builder().title("Set Up Rust").css_classes(["suggested-action"]).build();
    let g2 = g.clone();
    r.connect_activated(move |r| {
        r.set_sensitive(false);
        r.set_title("Setting up… this takes a few minutes");
        let (r, g) = (r.clone(), g2.clone());
        background(
            satchel_build::set_up,
            move |done| match done {
                Ok(()) => g.set_visible(false),
                Err(e) => {
                    r.set_sensitive(true);
                    r.set_title("Try Again");
                    g.set_description(Some(&format!("{} {}", glib::markup_escape_text(&e.message), glib::markup_escape_text(&e.fix))));
                }
            },
        );
    });
    g.add(&r);
    place.append(&g);
}
