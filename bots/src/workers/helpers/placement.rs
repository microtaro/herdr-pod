//! Local fresh helper placement. Only the caller's admitted catalog is visible.
//! Catalog entries separate the live workspace from the source of a Git checkout.
use super::*;

const MISSING: &str = "selector_not_found: 委任された作業場所を指定してください";

pub(crate) fn select(p: &V, caller: &str, members: &[V], managed: &[V]) -> Result<V> {
    let place = if p["worktree"].is_null() {
        "current"
    } else {
        p.field("worktree", 4096)?
    };
    let child = place == "new-child";
    let create = child || place == "new-top-level";
    ensure!(
        p["cwd"].is_null() && p["setupSource"].is_null(),
        "invalid_argument: cwd と setupSource は指定できません"
    );
    if !create {
        ensure!(
            ["repo", "name", "baseBranch", "setup"]
                .iter()
                .all(|k| p[*k].is_null()),
            "invalid_argument: 作成オプションには new-child か new-top-level を指定してください"
        );
        if place == "current" {
            return Ok(V::Null);
        }
    } else {
        ensure!(
            p["setup"].is_null() || p["setup"] == "skip",
            "初期設定は所有者の設定に従うか skip を指定してください"
        );
        for key in ["name", "baseBranch"] {
            if !p[key].is_null() {
                let value = p.field(key, 512)?;
                ensure!(
                    !value.starts_with('-') && !value.contains(char::is_control),
                    "invalid_argument: {key}"
                );
            }
        }
    }
    let target = if create {
        if p["repo"].is_null() {
            let source = members
                .iter()
                .chain(managed)
                .find(|m| m["workspace"] == caller && m.yes("git"))
                .context("invalid_argument: フォルダーからの作成には --repo を指定してください")?;
            members
                .iter()
                .find(|m| m["path"] == source["path"])
                .context(MISSING)?
        } else {
            unique(members.iter(), p.field("repo", 4096)?, true)?
        }
    } else {
        unique(members.iter().chain(managed), place, false)?
    };
    ensure!(
        !create || target.yes("git"),
        "invalid_argument: Git の作業先を指定してください"
    );
    let mut result = json!({"member":target["id"], "repo":target["path"], "git":target["git"]});
    if create {
        result["base"] = p["baseBranch"]
            .as_str()
            .or_else(|| target["startRef"].as_str().filter(|v| !v.is_empty()))
            .map_or(V::Null, V::from);
        if child {
            result["parent"] = json!(caller);
        }
    } else {
        result["cwd"] = target["workspace"].clone();
    }
    Ok(result)
}

fn unique<'a>(
    mut entries: impl Iterator<Item = &'a V>,
    selector: &str,
    repo: bool,
) -> Result<&'a V> {
    let value = selector.strip_prefix("id:").unwrap_or(selector);
    ensure!(!value.is_empty(), "{MISSING}");
    let mut matches = entries.by_ref().filter(|m| {
        m["id"] == value
            || m[if repo { "path" } else { "workspace" }] == value
            || (!selector.starts_with("id:") && m["name"] == value)
    });
    let target = matches.next().context(MISSING)?;
    ensure!(
        matches.next().is_none(),
        "invalid_argument: 作業場所を一つに絞ってください"
    );
    Ok(target)
}

#[test]
fn local_helper_targets() -> Result<()> {
    let members = [
        json!({"id":"a","path":"/one","workspace":"/one","git":true}),
        json!({"id":"b","name":"two","path":"/two","workspace":"/task/two","git":true,"startRef":"main"}),
        json!({"id":"c","name":"docs","path":"/docs","workspace":"/docs","git":false}),
    ];
    let managed = [json!({"id":"chat","path":"/two","workspace":"/copy","git":true})];
    let plan = |p: V| select(&p, "/copy", &members, &managed);
    assert!(plan(json!({}))?.is_null());
    assert!(plan(json!({"worktree":"current"}))?.is_null());
    for target in ["two", "id:b", "/task/two"] {
        assert_eq!(plan(json!({"worktree":target}))?["cwd"], "/task/two");
    }
    assert_eq!(plan(json!({"worktree":"id:chat"}))?["cwd"], "/copy");
    assert_eq!(plan(json!({"worktree":"docs"}))?["cwd"], "/docs");
    assert_eq!(
        plan(json!({"worktree":"new-child"}))?,
        json!({"repo":"/two","member":"b","base":"main","parent":"/copy","git":true})
    );
    assert_eq!(
        plan(json!({"worktree":"new-top-level","repo":"id:a"}))?,
        json!({"repo":"/one","member":"a","base":null,"git":true})
    );
    assert_eq!(
        select(
            &json!({"worktree":"new-child","repo":"/two","baseBranch":"topic"}),
            "/docs",
            &members,
            &[]
        )?,
        json!({"repo":"/two","member":"b","base":"topic","parent":"/docs","git":true})
    );
    assert!(select(&json!({"worktree":"new-child"}), "/docs", &members, &[]).is_err());
    for p in [
        json!({"worktree":"new-child","repo":"docs"}),
        json!({"worktree":"new-child","repo":"/unknown"}),
        json!({"worktree":"id:"}),
        json!({"worktree":""}),
        json!({"worktree":"/two"}),
        json!({"worktree":"current","repo":"a"}),
        json!({"worktree":"docs","setup":"run"}),
        json!({"worktree":"docs","baseBranch":"other"}),
        json!({"cwd":"/other"}),
        json!({"worktree":"new-child","repo":"two","setup":"run"}),
    ] {
        assert!(plan(p.clone()).is_err(), "{p}");
    }
    assert!(select(&json!({"worktree":"two"}), "/one", &members, &members).is_err());
    Ok(())
}
