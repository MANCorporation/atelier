//! What is outside: Atelier is a Satchel, so MAN runs and adds the apps it makes, and the
//! SDK comes with it. Started from its folder instead, it does the same things itself.
use satchel::workshop;
use satchel_format::Problem;
use std::io::Read;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// Running as a Satchel?
pub fn satchel() -> bool {
    std::env::var_os("SATCHEL").is_some()
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// The folder all apps are made in; as a Satchel the only one Atelier sees.
pub fn workshop() -> PathBuf {
    home().join("Atelier")
}

const LIBRARY: &str = ".satchel-sdk";

/// Puts the SDK in place: the compiler into Atelier's own folder, the library beside the
/// projects, where `satchel build` in a terminal finds it too. Call it before anything else.
pub fn prepare() {
    if !satchel() {
        return;
    }
    let packed = satchel::resource("sdk.tar");
    let mine = satchel::data_dir().join("sdk");
    let version = std::fs::read_to_string(satchel::resource("sdk.version")).unwrap_or_default();
    let ready = |p: &Path| std::fs::read_to_string(p.join("version")).is_ok_and(|v| v == version);
    let unpack = |to: &Path, part: &str| -> std::io::Result<()> {
        let new = to.with_extension("new");
        let _ = std::fs::remove_dir_all(&new);
        std::fs::create_dir_all(&new)?;
        let ok = Command::new("tar").arg("-mxf").arg(&packed).arg("-C").arg(&new).args(["--strip-components=1", part]).status()?.success();
        if !ok {
            return Err(std::io::Error::other("the SDK could not be unpacked"));
        }
        std::fs::write(new.join("version"), &version)?;
        let _ = std::fs::remove_dir_all(to);
        std::fs::rename(&new, to)
    };
    let library = workshop().join(LIBRARY);
    for (to, part) in [(&mine, "tools"), (&library, "library")] {
        if !ready(to) {
            if let Err(e) = unpack(to, part) {
                eprintln!("atelier: {}: {e}", to.display());
            }
        }
    }
    // With the projects, not in Atelier's own data: whoever deletes that must not lose the key,
    // because without it their apps cannot be updated.
    std::env::set_var("SATCHEL_KEY", workshop().join(".developer.key"));
    std::env::set_var("SATCHEL_SDK_TOOLS", &mine);
    std::env::set_var("SATCHEL_SDK", &library);
}

/// A project made where the SDK was installed for the whole computer goes on working here.
pub fn heal(root: &Path) {
    let old = "\"/usr/share/satchel-sdk/crates/satchel\"";
    let file = root.join("Cargo.toml");
    if satchel() && root.parent() == Some(&workshop()) && !Path::new("/usr/share/satchel-sdk/crates/satchel").exists() {
        if let Ok(t) = std::fs::read_to_string(&file) {
            if t.contains(old) {
                let _ = std::fs::write(&file, t.replace(old, &format!("\"../{LIBRARY}/crates/satchel\"")));
            }
        }
    }
}

/// The projects in the folder Atelier.
pub fn projects() -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(workshop()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.join("satchel.toml").is_file() && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))).collect();
    all.sort();
    all
}

/// A path as MAN knows it: from the folder Atelier on.
fn inside(p: &Path) -> Result<String, Problem> {
    p.strip_prefix(workshop()).ok().and_then(|p| p.to_str()).map(str::to_owned).ok_or_else(|| Problem::new("This app is not in the folder Atelier.", "Move its folder into Atelier in your home folder."))
}

fn problem(e: satchel::Error) -> Problem {
    Problem::new(e.message, e.fix)
}

/// Something running outside Atelier's own process.
pub enum Running {
    Child(Child),
    /// Run by MAN; closing it ends the program.
    Stream(UnixStream),
}

type Pipe = Box<dyn Read + Send>;

fn runtime() -> std::ffi::OsString {
    std::env::var_os("SATCHEL_RUN").unwrap_or_else(|| "satchel-run".into())
}

/// Opens a built app, and what it prints.
pub fn run(root: &Path, stage: &Path) -> Result<(Running, Vec<Pipe>), Problem> {
    if satchel() {
        let s = workshop::run(&inside(root)?).map_err(problem)?;
        let r = s.try_clone().map_err(|e| Problem::new(e.to_string(), "Try again."))?;
        return Ok((Running::Stream(s), vec![Box::new(r)]));
    }
    let mut c = Command::new(runtime()).arg("--dev").arg(stage).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|_| Problem::new("MAN’s Satchel support is missing.", "The app is built, but running it needs MAN with the package man-satchel."))?;
    let pipes: Vec<Pipe> = vec![Box::new(c.stdout.take().unwrap()), Box::new(c.stderr.take().unwrap())];
    Ok((Running::Child(c), pipes))
}

/// The exit code in the last line MAN adds, if this is that line.
pub fn end(line: &str) -> Option<i32> {
    line.split_once(workshop::END).and_then(|(_, n)| n.trim().parse().ok())
}

/// Puts a finished `.satch` into the Satchels folder; as a Satchel, MAN asks first.
pub fn install(file: &Path) -> Result<(), Problem> {
    if satchel() { workshop::install(&inside(file)?).map_err(problem) } else { satchel_build::install(file).map(drop) }
}

pub fn reveal(file: &Path) -> Result<(), Problem> {
    workshop::reveal(&inside(file)?).map_err(problem)
}

pub fn plugins() -> Vec<(String, String)> {
    if satchel() {
        return workshop::plugins().unwrap_or_default();
    }
    let Ok(o) = Command::new(runtime()).arg("--list").output() else { return vec![] };
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap_or_default();
    v.as_array().into_iter().flatten().filter(|a| a["manifest"]["plugin"] == "atelier").filter_map(|a| Some((a["id"].as_str()?.into(), a["manifest"]["name"].as_str()?.into()))).collect()
}

pub fn plugin(id: &str) -> Option<(Running, Box<dyn std::io::Write + Send>, Pipe)> {
    if satchel() {
        let s = workshop::plugin(id).ok()?;
        let (w, r) = (s.try_clone().ok()?, s.try_clone().ok()?);
        return Some((Running::Stream(s), Box::new(w), Box::new(r)));
    }
    let mut c = Command::new(runtime()).args([id, "--plugin"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let (w, r) = (c.stdin.take()?, c.stdout.take()?);
    Some((Running::Child(c), Box::new(w), Box::new(r)))
}

impl Running {
    pub fn stop(&mut self) {
        match self {
            Self::Child(c) => drop((c.kill(), c.wait())),
            Self::Stream(s) => drop(s.shutdown(Shutdown::Both)),
        }
    }
    /// After its output ended: did it go well? `code`: what MAN's last line said.
    pub fn went_well(&mut self, code: Option<i32>) -> bool {
        match self {
            Self::Child(c) => c.wait().is_ok_and(|s| s.success()),
            Self::Stream(_) => code == Some(0),
        }
    }
}
