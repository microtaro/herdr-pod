//! Inspect a single linked Worker checkout. Do not fetch objects, run
//! repository setup, refresh the index or evaluate an external clean filter.
use super::*;

fn command(cwd: &Path) -> Command {
    let mut cmd = Command::new("git");
    for (key, _) in env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            cmd.env_remove(key);
        }
    }
    cmd.arg("-C")
        .arg(cwd)
        .args([
            "--no-optional-locks",
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "protocol.allow=never",
            "-c",
            "core.quotePath=false",
            "-c",
            "submodule.recurse=false",
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .stdin(Stdio::null());
    cmd
}

fn output(cmd: &mut Command) -> Result<String> {
    let out = cmd.output()?;
    ensure!(
        out.status.success(),
        "Git　{}",
        cut(&String::from_utf8_lossy(&out.stderr), 400)
    );
    Ok(String::from_utf8(out.stdout)?)
}

struct Git<'a> {
    dir: &'a Path,
    filters: Vec<String>,
}

impl<'a> Git<'a> {
    fn new(dir: &'a Path) -> Result<Self> {
        let keys = output(command(dir).args(["config", "--null", "--list", "--name-only"]))?;
        let filters = keys
            .split_terminator('\0')
            .filter(|key| {
                key.starts_with("filter.")
                    && (key.ends_with(".process")
                        || key.ends_with(".clean")
                        || key.ends_with(".smudge"))
            })
            .map(|key| format!("{key}="))
            .collect();
        Ok(Self { dir, filters })
    }
    fn raw(&self, args: &[&str]) -> Result<String> {
        let mut cmd = command(self.dir);
        for filter in &self.filters {
            cmd.arg("-c").arg(filter);
        }
        output(cmd.args(args))
    }
    fn read(&self, args: &[&str]) -> Result<String> {
        Ok(self.raw(args)?.trim_end_matches(['\n', '\r']).to_owned())
    }
}

fn files(status: &str) -> Result<(Vec<&str>, Vec<&str>)> {
    let (mut dirty, mut ignored) = (vec![], vec![]);
    for entry in status.split_terminator('\0') {
        ensure!(
            entry.as_bytes().get(2) == Some(&b' '),
            "Git の変更一覧を確認できません"
        );
        let filename = &entry[3..];
        ensure!(!filename.is_empty(), "Git の変更名を確認できません");
        if entry.starts_with("!! ") {
            ignored.push(filename);
        } else {
            dirty.push(filename);
        }
    }
    Ok((dirty, ignored))
}

fn linked_record(list: &str, dir: &Path, branch: &str, head: &str) -> bool {
    let path = format!(
        "worktree {}",
        dir.to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/")
    );
    // The first entry is the main worktree, even with a bare source.
    let mut records = list
        .split("\0\0")
        .skip(1)
        .filter(|r| r.split('\0').next() == Some(&path));
    let Some(row) = records.next() else {
        return false;
    };
    records.next().is_none()
        && row.split('\0').skip(1).eq([
            format!("HEAD {head}"),
            format!("branch refs/heads/{branch}"),
        ])
}

fn validate_paths(source: &Path, dir: &Path) -> Result<()> {
    for path in [source, dir] {
        ensure!(
            path.is_absolute()
                && path.resolved()? == path
                && !path.to_string_lossy().contains(char::is_control),
            "作業先が変わりました"
        );
        platform::directory_identity(path)?;
    }
    ensure!(
        !dir.starts_with(source) && !source.starts_with(dir),
        "作業先が重なっています"
    );
    platform::file_identity(&dir.join(".git"))?;
    Ok(())
}

// The local cache may no longer identify a reopened PR. Match the
// repository, branch and exact reviewed tip. Never refresh through the network.
fn settled_review(pr: &V, origin: &str, branch: &str, head: &str, clock: i64) -> bool {
    let url = origin.trim_end_matches('/').trim_end_matches(".git");
    let Some(repo) = [
        "https://github.com/",
        "git@github.com:",
        "ssh://git@github.com/",
    ]
    .iter()
    .find_map(|s| url.strip_prefix(s)) else {
        return false;
    };
    if repo.is_empty()
        || !repo.eq_ignore_ascii_case(pr.s("repo"))
        || pr.n("number") <= 0
        || pr["branch"] != branch
        || pr["headSha"] != head
        || pr.yes("draft")
    {
        return false;
    }
    pr["state"] == "merged"
        || pr["state"] == "closed"
            && (0..300_000)
                .contains(&clock.saturating_sub(pr.n("verifiedAt").max(pr.n("fetchedAt"))))
            && (pr.n("verifiedAt") > 0 || pr.n("fetchedAt") > 0)
}

pub(super) fn inspect(
    source: &Path,
    dir: &Path,
    branch: &str,
    member: &V,
    review: &V,
) -> Result<V> {
    validate_paths(source, dir)?;
    let src = Git::new(source)?;
    let git = Git::new(dir)?;
    let reg = PathBuf::from(git.read(&["rev-parse", "--absolute-git-dir"])?);
    let common =
        PathBuf::from(src.read(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?);
    ensure!(
        reg.parent() == Some(common.join("worktrees").as_path())
            && reg.resolved()? == reg
            && Path::new(&git.read(&["rev-parse", "--show-toplevel"])?) == dir
            && Path::new(&src.read(&["rev-parse", "--show-toplevel"])?) == source,
        "登録された作業先を照合できません"
    );
    let head = git.read(&["rev-parse", "--verify", "HEAD"])?;
    let reference = format!("refs/heads/{branch}");
    ensure!(
        !branch.is_empty()
            && git.read(&["symbolic-ref", "--quiet", "HEAD"])? == reference
            && src.read(&["rev-parse", "--verify", "--end-of-options", &reference])? == head
            && linked_record(
                &src.raw(&["worktree", "list", "--porcelain", "-z"])?,
                dir,
                branch,
                &head
            ),
        "ブランチ、HEAD、作業先または固定状態を確認してください"
    );
    let remote = member["defaultRemote"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("origin");
    let default = if !member.s("startRef").is_empty() {
        member.s("startRef").to_owned()
    } else {
        format!("refs/remotes/{remote}/HEAD")
    };
    let base = src
        .read(&[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{default}^{{commit}}"),
        ])
        .ok();
    let ahead = base
        .as_ref()
        .map(|id| -> Result<i64> {
            Ok(git
                .read(&["rev-list", "--count", &format!("{id}..{head}")])?
                .parse()?)
        })
        .transpose()?;
    let merged = if review.is_null() {
        false
    } else {
        let pr = serde_json::from_str::<V>(review.as_str().unwrap_or("")).unwrap_or_default();
        let origin = src
            .read(&["remote", "get-url", "origin"])
            .unwrap_or_default();
        settled_review(&pr, &origin, branch, &head, now())
    };
    let unpushed = git
        .read(&["rev-list", "--count", &head, "--not", "--remotes"])?
        .parse::<i64>()?;
    // Skip-worktree and assume-unchanged can hide modifications from status.
    // A gitlink can hide the complete working directory of a submodule.
    let tracked = git.raw(&["ls-files", "-v", "--stage", "-z"])?;
    let hidden = tracked
        .split_terminator('\0')
        .any(|entry| !entry.starts_with("H ") || entry.starts_with("H 160000 "));
    let status = git.raw(&[
        "status",
        "--porcelain=v1",
        "-z",
        "--no-renames",
        "--untracked-files=all",
        "--ignored",
        "--ignore-submodules=none",
    ])?;
    let (dirty, ignored) = files(&status)?;
    let identity = hash(
        &json!([
            platform::directory_identity(source)?,
            platform::directory_identity(dir)?,
            platform::directory_identity(&reg)?,
            platform::file_identity(&dir.join(".git"))?
        ])
        .to_string(),
    );
    Ok(
        json!({"head":head,"identity":identity,"clean":dirty.is_empty()&&!hidden,
        "dirtyFiles":dirty,"ignoredFiles":ignored,"unverifiedIndex":hidden,
        "unpushed":unpushed,"aheadOfDefault":ahead,"landed":ahead==Some(0),"closedReview":merged,"defaultRef":default,"defaultHead":base}),
    )
}

pub(super) fn remove(source: &Path, dir: &Path) -> Result<()> {
    validate_paths(source, dir)?;
    // No fallback to --force or filesystem deletion. The named branch stays.
    let mut src = Git::new(source)?;
    src.filters.extend(Git::new(dir)?.filters);
    src.read(&[
        "worktree",
        "remove",
        "--",
        dir.to_str().context("作業先を確認してください")?,
    ])?;
    ensure!(!dir.try_exists()?, "削除後の状態を確認できません");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_cached_review_must_describe_this_exact_head() {
        let mut pr =
            json!({"branch":"b","headSha":"abc","number":32,"repo":"a/x","state":"merged"});
        let check = |p: &V| settled_review(p, "git@github.com:a/x.git", "b", "abc", 900_000);
        assert!(check(&pr));
        for (key, value) in [
            ("repo", "other/x"),
            ("headSha", "def"),
            ("branch", "main"),
            ("state", "open"),
            ("state", "closed"),
        ] {
            let mut copy = pr.clone();
            copy[key] = json!(value);
            assert!(!check(&copy));
        }
        pr["state"] = json!("closed");
        pr["verifiedAt"] = json!(600_000);
        assert!(!check(&pr));
        pr["verifiedAt"] = json!(600_001);
        assert!(check(&pr));
    }

    #[test]
    fn only_one_unlocked_linked_checkout() {
        let record = "worktree /tmp/test\0HEAD a\0branch refs/heads/x\0\0";
        let valid = format!("worktree /tmp/main\0HEAD a\0branch refs/heads/main\0\0{record}");
        let matches = |list: &str| linked_record(list, Path::new("/tmp/test"), "x", "a");
        assert!(matches(&valid));
        assert!(!matches(record));
        assert!(!matches(&format!("{valid}{record}")));
        for change in [
            "detached",
            "branch refs/heads/xy",
            "branch refs/heads/x\0locked",
        ] {
            assert!(!matches(&valid.replace("branch refs/heads/x", change)));
        }
        assert!(!matches(&valid.replace("HEAD a", "HEAD b")));
    }
    #[test]
    fn nul_delimited_names_cannot_hide_changes() {
        let (dirty, ignored) = files(" M name\n!! other\0?? file 1\0!! ignored\0").unwrap();
        assert_eq!(dirty, ["name\n!! other", "file 1"]);
        assert_eq!(ignored, ["ignored"]);
        assert!(files("x").is_err());
    }
}
