//! The source checkout decides the base even when the caller is on a topic branch.
//! Only local Git reads are needed. Never fetch as a side effect of admission.
use super::*;

fn default_ref(exec: &impl Fn(&[&str]) -> Result<String>) -> Result<Option<String>> {
    let refs = exec(&[
        "for-each-ref",
        "--format=%(refname)%00%(symref)",
        "refs/remotes/origin/HEA[D]",
        "refs/remotes/origin/mai[n]",
        "refs/remotes/origin/maste[r]",
        "refs/heads/mai[n]",
        "refs/heads/maste[r]",
    ])?;
    let mut present = HashSet::new();
    for (name, target) in refs.lines().filter_map(|s| s.split_once('\0')) {
        if name == "refs/remotes/origin/HEAD" && !target.is_empty() {
            return Ok(Some(
                target
                    .strip_prefix("refs/remotes/")
                    .unwrap_or(target)
                    .to_owned(),
            ));
        }
        present.insert(name);
    }
    for name in [
        "refs/remotes/origin/main",
        "refs/remotes/origin/master",
        "refs/heads/main",
        "refs/heads/master",
    ] {
        if present.contains(name) {
            return Ok(Some(name.splitn(3, '/').last().unwrap().to_owned()));
        }
    }
    let config = exec(&["config", "--list", "-z"])?;
    let mut init = None;
    for row in config.split('\0') {
        let (key, value) = row.split_once('\n').unwrap_or((row, ""));
        if key
            .strip_prefix("remote.")
            .and_then(|s| s.strip_suffix(".url"))
            .is_some_and(|name| !name.is_empty())
        {
            return Ok(None);
        }
        if key == "init.defaultbranch" {
            init = (!value.is_empty()).then(|| format!("refs/heads/{value}"));
        }
    }
    let head = exec(&["symbolic-ref", "--quiet", "HEAD"])
        .ok()
        .filter(|s| s.starts_with("refs/heads/"));
    let mut candidates: Vec<_> = init.into_iter().chain(head).collect();
    candidates.dedup();
    if candidates.is_empty() {
        return Ok(None);
    }
    let patterns: Vec<_> = candidates
        .iter()
        .map(|name| {
            let mut pattern = String::from("refs/head[s]/");
            for c in name["refs/heads/".len()..].chars() {
                if "*?[]\\".contains(c) {
                    pattern.push('\\');
                }
                pattern.push(c);
            }
            pattern
        })
        .collect();
    let mut args = vec!["for-each-ref", "--format=%(refname)"];
    args.extend(patterns.iter().map(String::as_str));
    let found = exec(&args)?;
    Ok(candidates
        .into_iter()
        .find(|name| found.lines().any(|s| s.trim() == name)))
}

pub(super) fn choose(
    requested: Option<&str>,
    saved: Option<&str>,
    exec: impl Fn(&[&str]) -> Result<String>,
) -> Result<String> {
    if let Some(name) = requested {
        return Ok(name.to_owned());
    }
    let detected = default_ref(&exec);
    if let Some(name) = saved.filter(|v| !v.is_empty())
        && (detected.as_ref().ok().and_then(|v| v.as_deref()) == Some(name)
            || exec(&[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{name}^{{commit}}"),
            ])
            .is_ok())
    {
        return Ok(name.to_owned());
    }
    detected?.context("既定の基点がありません。--base-branch を指定してください")
}

#[test]
fn default_base() -> Result<()> {
    let run = |refs: &str, cfg: &str, head: &str, local: &str| {
        choose(None, None, |a| {
            Ok(match a[0] {
                "config" => cfg,
                "symbolic-ref" => head,
                "for-each-ref" if a[1] == "--format=%(refname)" => local,
                "for-each-ref" => refs,
                _ => panic!(),
            }
            .to_owned())
        })
    };
    let refs = "refs/heads/main\0\nrefs/remotes/origin/master\0\nrefs/remotes/origin/main\0";
    assert_eq!(run(refs, "", "", "")?, "origin/main");
    assert_eq!(
        run(
            &format!("{refs}\nrefs/remotes/origin/HEAD\0refs/remotes/origin/develop"),
            "",
            "",
            ""
        )?,
        "origin/develop"
    );
    assert_eq!(
        run("refs/heads/master\0\nrefs/heads/main/topic\0", "", "", "")?,
        "master"
    );
    assert!(
        run(
            "",
            "remote.test.url\nfile\0",
            "refs/heads/x",
            "refs/heads/x"
        )
        .is_err()
    );
    assert!(run("", "", "", "").is_err());
    assert_eq!(
        run(
            "",
            "init.defaultbranch\nrelease\0",
            "refs/heads/topic",
            "refs/heads/release\nrefs/heads/topic"
        )?,
        "refs/heads/release"
    );
    assert_eq!(
        run(
            "",
            "init.defaultbranch\ngone\0",
            "refs/heads/topic",
            "refs/heads/topic"
        )?,
        "refs/heads/topic"
    );
    assert_eq!(choose(Some("manual"), Some("old"), |_| panic!())?, "manual");
    assert_eq!(
        choose(None, Some("gone"), |a| if a[0] == "rev-parse" {
            bail!("missing")
        } else {
            Ok(refs.into())
        })?,
        "origin/main"
    );
    assert_eq!(
        choose(None, Some("stable"), |a| if a[0] == "rev-parse" {
            Ok("id".into())
        } else {
            bail!("lookup")
        })?,
        "stable"
    );
    assert!(choose(None, None, |_| bail!("lookup")).is_err());
    Ok(())
}
