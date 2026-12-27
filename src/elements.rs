//! The library: what can be dragged into a window, and what can be set on each.
use crate::design::{string_list, Doc, Element};

pub struct Kind {
    pub group: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    class: &'static str,
    id: &'static str,
    size: [i32; 2],
    props: &'static [(&'static str, &'static str)],
    styles: &'static [&'static str],
}

macro_rules! kinds { ($($g:literal $n:literal $i:literal $c:literal $id:literal $s:tt $p:tt $st:tt;)*) => {
    pub const KINDS: &[Kind] = &[$(Kind { group: $g, name: $n, icon: $i, class: $c, id: $id, size: $s, props: &$p, styles: &$st }),*];
} }
kinds! {
    "Glass" "Frosted Glass" "atelier-frost-symbolic" "AdwBin" "frost" [260, 140] [] ["glass-frost"];
    "Glass" "Glass Tile" "atelier-tile-symbolic" "AdwBin" "tile" [220, 120] [] ["glass"];
    "Glass" "Glass Button" "atelier-glass-button-symbolic" "GtkButton" "button" [150, 46] [("label", "Button")] ["glass", "glass-press"];
    "Glass" "Glass Pill" "atelier-pill-symbolic" "GtkLabel" "pill" [120, 38] [("label", "Pill")] ["glass-pill"];
    "Words" "Title" "atelier-title-symbolic" "GtkLabel" "title" [240, 44] [("label", "Title")] ["title-1"];
    "Words" "Text" "atelier-text-symbolic" "GtkLabel" "text" [200, 28] [("label", "Text")] [];
    "Buttons" "Button" "atelier-button-symbolic" "GtkButton" "button" [130, 40] [("label", "Button")] [];
    "Buttons" "Main Button" "atelier-main-button-symbolic" "GtkButton" "button" [150, 46] [("label", "Continue")] ["suggested-action", "pill"];
    "Buttons" "Icon Button" "atelier-icon-button-symbolic" "GtkButton" "button" [40, 40] [("icon-name", "starred-symbolic")] ["circular"];
    "Buttons" "Switch" "atelier-switch-symbolic" "GtkSwitch" "switch_" [52, 30] [("halign", "center"), ("valign", "center")] [];
    "Buttons" "Check Box" "atelier-check-symbolic" "GtkCheckButton" "check" [150, 32] [("label", "Check")] [];
    "Entering" "Text Field" "atelier-field-symbolic" "GtkEntry" "field" [220, 38] [("placeholder-text", "Write here")] [];
    "Entering" "Password" "atelier-password-symbolic" "GtkPasswordEntry" "password" [220, 38] [("placeholder-text", "Password"), ("show-peek-icon", "true")] [];
    "Entering" "Search" "atelier-search-symbolic" "GtkSearchEntry" "search" [240, 38] [("placeholder-text", "Search")] [];
    "Entering" "Text Area" "atelier-area-symbolic" "GtkTextView" "area" [260, 140] [("wrap-mode", "word-char"), ("top-margin", "10"), ("left-margin", "10")] ["card"];
    "Entering" "Slider" "atelier-slider-symbolic" "GtkScale" "slider" [220, 36] [] [];
    "Entering" "Number" "atelier-number-symbolic" "GtkSpinButton" "number" [140, 38] [] [];
    "Entering" "Choice" "atelier-choice-symbolic" "GtkDropDown" "choice" [180, 38] [] [];
    "Entering" "Calendar" "atelier-calendar-symbolic" "GtkCalendar" "calendar" [300, 250] [] [];
    "Showing" "Picture" "atelier-picture-symbolic" "GtkPicture" "picture" [200, 150] [("content-fit", "cover")] [];
    "Showing" "Icon" "atelier-icon-symbolic" "GtkImage" "icon" [64, 64] [("icon-name", "face-smile-symbolic"), ("pixel-size", "48")] [];
    "Showing" "Progress Bar" "atelier-progress-symbolic" "GtkProgressBar" "progress" [240, 12] [("fraction", "0.4"), ("valign", "center")] [];
    "Showing" "Busy" "atelier-busy-symbolic" "AdwSpinner" "busy" [36, 36] [] [];
    "Showing" "List" "atelier-list-symbolic" "GtkListBox" "list" [260, 200] [("selection-mode", "none")] ["boxed-list"];
    "Showing" "Line" "atelier-line-symbolic" "GtkSeparator" "line" [240, 2] [] [];
}

pub fn make(name: &str, doc: &Doc) -> Option<Element> {
    let k = KINDS.iter().find(|k| k.name == name)?;
    let mut e = Element { class: k.class.into(), id: doc.name(k.id), rect: [0, 0, k.size[0], k.size[1]], styles: k.styles.iter().map(|s| s.to_string()).collect(), ..Default::default() };
    k.props.iter().for_each(|(n, v)| e.set(n, v));
    match name {
        "Slider" | "Number" => e.more.push("<property name=\"adjustment\"><object class=\"GtkAdjustment\"><property name=\"lower\">0</property><property name=\"upper\">100</property><property name=\"value\">40</property><property name=\"step-increment\">1</property></object></property>".into()),
        "Choice" => e.more.push(string_list(&["One", "Two", "Three"])),
        "List" => e.more.extend(["First", "Second"].map(|t| format!("<child><object class=\"AdwActionRow\"><property name=\"title\">{t}</property></object></child>"))),
        _ => {}
    }
    Some(e)
}

/// How a property is changed in the inspector.
pub enum Edit {
    Text,
    Switch,
    /// From, to, step.
    Number(f64, f64, f64),
    Icon,
    /// A file from the project's resources.
    File,
    /// The value of something inside, a number.
    Inner,
    Items,
    /// Value and what it is called.
    Pick(&'static [(&'static str, &'static str)]),
}

pub fn edits(class: &str) -> Vec<(&'static str, &'static str, Edit)> {
    use Edit::*;
    const SIDES: Edit = Pick(&[("0", "Left"), ("0.5", "Middle"), ("1", "Right")]);
    let mut v = match class {
        "GtkLabel" => vec![("label", "Text", Text), ("wrap", "Several Lines", Switch), ("xalign", "Side", SIDES), ("selectable", "Can Be Copied", Switch)],
        "GtkButton" => vec![("label", "Text", Text), ("icon-name", "Icon", Icon)],
        "GtkCheckButton" => vec![("label", "Text", Text), ("active", "On", Switch)],
        "GtkSwitch" => vec![("active", "On", Switch)],
        "GtkEntry" => vec![("text", "Text", Text), ("placeholder-text", "Hint", Text), ("max-length", "Most Letters", Number(0., 9999., 1.))],
        "GtkPasswordEntry" | "GtkSearchEntry" => vec![("placeholder-text", "Hint", Text)],
        "GtkTextView" => vec![("editable", "Can Be Changed", Switch), ("monospace", "Code Letters", Switch)],
        "GtkScale" | "GtkSpinButton" => vec![("lower", "Lowest", Inner), ("upper", "Highest", Inner), ("value", "At First", Inner)],
        "GtkDropDown" => vec![("model", "Choices, with commas", Items)],
        "GtkPicture" => vec![("file", "Picture", File), ("content-fit", "Shape", Pick(&[("cover", "Fill"), ("contain", "Whole Picture"), ("fill", "Stretch")])), ("alternative-text", "What It Shows", Text)],
        "GtkImage" => vec![("icon-name", "Icon", Icon), ("pixel-size", "Size", Number(8., 512., 4.))],
        "GtkProgressBar" => vec![("fraction", "How Far", Number(0., 1., 0.05)), ("show-text", "Show Percent", Switch)],
        _ => vec![],
    };
    v.push(("tooltip-text", "Help Text", Text));
    v
}

/// Looks that fit this kind of element.
pub fn looks(class: &str) -> &'static [(&'static str, &'static str)] {
    match class {
        "GtkLabel" => &[("title-1", "Huge"), ("title-2", "Large"), ("title-4", "Bold"), ("dim-label", "Quiet"), ("accent", "Accent"), ("monospace", "Code"), ("glass-pill", "Glass Pill")],
        "GtkButton" => &[("suggested-action", "Main"), ("destructive-action", "Danger"), ("pill", "Pill"), ("circular", "Round"), ("flat", "Flat"), ("glass", "Glass"), ("glass-press", "Springy")],
        "AdwBin" | "GtkBox" => &[("glass-frost", "Frosted"), ("glass", "Glass Tile"), ("glass-clear", "Clear"), ("glass-accent", "Accent"), ("card", "Card")],
        "GtkListBox" => &[("boxed-list", "Boxed")],
        "GtkTextView" => &[("card", "Card"), ("glass-clear", "Glass")],
        "GtkPicture" => &[("card", "Round Corners")],
        _ => &[],
    }
}

/// The function that listens, and the closure's names.
pub fn event(class: &str) -> Option<(&'static str, &'static str)> {
    Some(match class {
        "GtkButton" => ("connect_clicked", "_"),
        "GtkEntry" => ("connect_changed", "field"),
        "GtkPasswordEntry" => ("connect_changed", "field"),
        "GtkSearchEntry" => ("connect_search_changed", "field"),
        "GtkSwitch" => ("connect_active_notify", "switch"),
        "GtkCheckButton" => ("connect_toggled", "check"),
        "GtkScale" => ("connect_value_changed", "slider"),
        "GtkSpinButton" => ("connect_value_changed", "number"),
        "GtkDropDown" => ("connect_selected_notify", "choice"),
        "GtkCalendar" => ("connect_day_selected", "calendar"),
        "GtkListBox" => ("connect_row_activated", "_, row"),
        _ => return None,
    })
}

pub fn rust_type(class: &str) -> String {
    match (class.strip_prefix("Gtk"), class.strip_prefix("Adw")) {
        (Some(c), _) => format!("gtk::{c}"),
        (_, Some(c)) => format!("ui::adw::{c}"),
        _ => "gtk::Widget".into(),
    }
}
