//! OS operations shared by the CLI and the children owned by hc.
use super::*;
use std::process::Child;

mod unicode;
pub use unicode::nfc;

#[cfg(windows)]
pub use fs::remove_dir as unlink_dir;
#[cfg(unix)]
pub use fs::remove_file as unlink_dir;
#[cfg(unix)]
pub use std::os::unix::fs::symlink;

#[cfg(unix)]
pub use libc::{mktime, timegm};
#[cfg(windows)]
unsafe extern "C" {
    #[link_name = "_mkgmtime64"]
    pub fn timegm(t: *mut libc::tm) -> i64;
    #[link_name = "_mktime64"]
    pub fn mktime(t: *mut libc::tm) -> i64;
}

pub fn home() -> Result<PathBuf> {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    Ok(env::var_os(key).context(key)?.into())
}

#[cfg(unix)]
pub fn executable_file(_: &Path, meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.mode() & 0o111 != 0
}
#[cfg(windows)]
pub fn executable_file(path: &Path, _: &fs::Metadata) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| {
            ["exe", "cmd", "bat", "com"]
                .iter()
                .any(|x| x.eq_ignore_ascii_case(ext))
        })
}

pub fn program(command: &str) -> Option<PathBuf> {
    let suffixes: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ".com", ""]
    } else {
        &[""]
    };
    let path = env::var_os("PATH").unwrap_or_default();
    let extra = env::var_os("HERDR_BOTS_BIN")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    extra
        .into_iter()
        .chain(env::split_paths(&path))
        .find_map(|dir| {
            suffixes
                .iter()
                .map(|ext| dir.join(format!("{command}{ext}")))
                .find(|p| {
                    p.metadata()
                        .is_ok_and(|m| m.is_file() && executable_file(p, &m))
                })
        })
}

// On Windows the database and its files inherit the user profile's ACL.
pub fn private_dir(path: &Path) -> io::Result<()> {
    let opts = &mut fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(opts, 0o700);
    opts.create(path)
}
pub fn private_file(path: &Path, executable: bool) -> io::Result<fs::File> {
    let mut opts = fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, if executable { 0o700 } else { 0o600 });
    #[cfg(windows)]
    let _ = executable;
    opts.write(true).create_new(true).open(path)
}

pub fn read_regular(path: &Path, single_link: bool) -> Result<fs::File> {
    let mut opts = fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut opts, libc::O_NOFOLLOW | libc::O_NONBLOCK);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::custom_flags(&mut opts, 0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    let file = opts.read(true).open(path)?;
    let meta = file.metadata()?;
    ensure!(meta.is_file(), "通常ファイルを選んでください");
    #[cfg(unix)]
    ensure!(
        !single_link || std::os::unix::fs::MetadataExt::nlink(&meta) == 1,
        "ハードリンクは使えません"
    );
    #[cfg(windows)]
    windows::check_file(&file, single_link)?;
    Ok(file)
}

#[cfg(unix)]
pub struct ProcessGroup(i32);
#[cfg(unix)]
impl ProcessGroup {
    pub fn spawn(cmd: &mut Command) -> io::Result<(Child, Self)> {
        use std::os::unix::process::CommandExt;
        let child = cmd.process_group(0).spawn()?;
        let group = Self(child.id() as i32);
        Ok((child, group))
    }
    pub fn kill(&self) {
        // The group belongs exclusively to the short-lived check.
        unsafe {
            libc::kill(-self.0, libc::SIGKILL);
        }
    }
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{ProcessGroup, read_agent, symlink};

pub fn command(program: &str) -> Command {
    #[cfg(windows)]
    if let Some(path) = self::program(program) {
        return Command::new(path);
    }
    Command::new(program)
}

// Use Git for Windows' own tools. No WSL launch or PATH changes are needed.
pub fn utility(name: &str) -> Result<Command> {
    #[cfg(windows)]
    {
        let git = program("git").context("Git for Windows が見つかりません")?;
        for dir in git.ancestors().skip(1).take(3) {
            let exe = dir.join("usr/bin").join(format!("{name}.exe"));
            if exe.is_file() {
                return Ok(Command::new(exe));
            }
        }
        bail!("Git for Windows の {name}.exe が見つかりません")
    }
    #[cfg(unix)]
    Ok(Command::new(
        if name == "sh" {
            Path::new("/bin")
        } else {
            Path::new("/usr/bin")
        }
        .join(name),
    ))
}

// canonicalize() gives a verbatim name on Windows. Paths handed to Git,
// hc, the mod and SQLite must also compare equal to ordinary drive paths.
pub trait Resolved {
    fn resolved(&self) -> io::Result<PathBuf>;
}
impl Resolved for Path {
    fn resolved(&self) -> io::Result<PathBuf> {
        self.canonicalize().map(ordinary_path)
    }
}
pub fn link_target(path: &Path) -> io::Result<PathBuf> {
    fs::read_link(path).map(ordinary_path)
}
fn ordinary_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    if let Some(raw) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        if raw.as_bytes().get(1) == Some(&b':') {
            return PathBuf::from(raw);
        }
        if let Some(unc) = raw.strip_prefix(r"UNC\") {
            return PathBuf::from(format!(r"\\{unc}"));
        }
    }
    path
}
