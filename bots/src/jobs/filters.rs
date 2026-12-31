//! Match only explicitly saved conditions. A local GitHub route is already
//! authenticated by the synchronizer. Filters never widen that route's access.
use super::*;
pub(crate) const EVENTS: &[&str] = &[
    "issue_opened",
    "pr_opened",
    "pr_pushed",
    "pr_merged",
    "comment",
    "review_comment",
    "review",
    "mentioned",
    "review_requested",
    "assigned",
    "ci_failed",
    "ci_passed",
    "ci_finished",
    "pr_conflicted",
    "pr_closed",
    "pr_ready",
    "labeled",
    "issue_closed",
    "deploy_finished",
    "security_alert",
    "workflow_finished",
];
pub(crate) const LOCAL: &[&str] = &[
    "issue_opened",
    "pr_opened",
    "pr_merged",
    "comment",
    "review_comment",
    "mentioned",
    "ci_failed",
    "ci_passed",
    "ci_finished",
    "pr_closed",
    "issue_closed",
    "workflow_finished",
];
pub(crate) const NEVER: i64 = 253370764800000;

fn digits(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_digit())
}
fn list(rule: &V, k: &str) -> Result<Vec<String>> {
    let Some(v) = rule.get(k) else {
        return Ok(vec![]);
    };
    let a = v.as_array().context("条件を配列で指定してください")?;
    ensure!(!a.is_empty() && a.len() <= 10, "条件は1〜10件です");
    let mut list = vec![];
    for entry in a {
        let s = entry
            .as_str()
            .context("条件には文字列を指定してください")?
            .trim();
        ensure!(
            !s.is_empty() && s.encode_utf16().count() <= 128,
            "空の条件や128文字を超える条件は使えません"
        );
        list.push(s.to_owned());
    }
    list.sort();
    list.dedup();
    Ok(list)
}
pub(crate) fn pr(raw: &str) -> Result<String> {
    let re = regex::Regex::new(
        r"^(?:https://github\.com/([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+)/pull/([1-9][0-9]*)/?|([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+)#([1-9][0-9]*))$",
    )?;
    let m = re
        .captures(raw.trim())
        .context("owner/repo#番号 または GitHub の PR リンクを指定してください")?;
    let (repo, n) = if m.get(1).is_some() {
        (&m[1], &m[2])
    } else {
        (&m[3], &m[4])
    };
    Ok(format!(
        "{}#{}",
        repo.to_ascii_lowercase(),
        n.parse::<u64>()?
    ))
}
fn place(r: &V) -> String {
    format!("github:{}:{}", r.s("owner"), r.s("repo_id"))
}
fn person(routes: &[V], raw: &str) -> Result<String> {
    if digits(raw, 128) {
        return Ok(raw.to_owned());
    }
    let name = raw.strip_prefix('@').unwrap_or(raw);
    let mut matches = std::collections::BTreeSet::new();
    for r in routes {
        if r.s("login").eq_ignore_ascii_case(name) {
            matches.insert(r.s("owner").to_owned());
        }
        let members: V = serde_json::from_str(r.s("members"))?;
        for user in members.as_array().into_iter().flatten() {
            if user.s("login").eq_ignore_ascii_case(name) && digits(user.s("userId"), 128) {
                matches.insert(user.s("userId").to_owned());
            }
        }
    }
    ensure!(
        matches.len() == 1,
        "GitHub の許可済みメンバーを一意に特定できません。数値 ID を指定してください"
    );
    Ok(matches.pop_first().unwrap())
}
pub(crate) fn normalize(db: &Store, def: &mut V, patch: &V, p: &mut V, prior: &V) -> Result<()> {
    // Revalidate inherited filters when a different bot takes ownership.
    let inherited = def["on"].clone();
    if let Some(on) = patch.get("on").or_else(|| {
        (prior.is_null() && inherited.is_array()).then_some(&inherited)
    }) {
        let values = if on.is_null() {
            &[][..]
        } else {
            on.as_array()
                .context("イベントは配列で指定してください")?
                .as_slice()
        };
        ensure!(
            values.len() <= 20 && (values.is_empty() || def["bot"].is_object()),
            "イベントはボットごとに20件まで指定できます"
        );
        let routes=db.rows("SELECT r.owner,r.repo_id,r.repo,r.members,a.login FROM github_routes r JOIN github_accounts a ON a.user_id=r.owner WHERE bot=? AND r.enabled=1",params![def["bot"]["botId"]])?;
        let mut ids = std::collections::HashSet::new();
        let mut rules = vec![];
        // watch-pr retains the two additional state checks as facts for the
        // explicit deadline recheck. Neither is advertised as a live source.
        let watch = def["once"]["by"].is_number()
            && values.len() == 7
            && [
                "pr_conflicted",
                "pr_merged",
                "pr_closed",
                "review",
                "review_comment",
                "comment",
                "ci_finished",
            ]
            .iter()
            .all(|kind| {
                values.iter().any(|rule| {
                    rule.s("event") == *kind
                        && rule["subject"].is_string()
                        && rule["subject"] == values[0]["subject"]
                })
            });
        for raw in values {
            let mut rule = raw.clone();
            ensure!(
                raw.field("id", 512)?.encode_utf16().count() <= 128
                    && ids.insert(raw.s("id").to_owned()),
                "イベントの ID が重複しています"
            );
            if prior.as_array().is_some_and(|list| list.contains(raw)) {
                rules.push(rule);
                continue;
            }
            ensure!(
                raw.as_object().is_some_and(|o| o.keys().all(|k| matches!(
                    k.as_str(),
                    "id" | "event"
                        | "source"
                        | "in"
                        | "from"
                        | "exceptFrom"
                        | "fromOwner"
                        | "textContains"
                        | "subject"
                        | "label"
                        | "run"
                ))),
                "未対応の条件です"
            );
            let name = raw.s("event");
            ensure!(
                raw["source"] == "github" && EVENTS.contains(&name),
                "未対応のイベントです"
            );
            ensure!(
                raw.get("fromOwner").is_none_or(V::is_boolean)
                    && (!raw.yes("fromOwner") || name == "pr_opened"),
                "from=me は pr_opened 専用です"
            );
            for key in ["subject", "textContains", "label"] {
                if raw.get(key).is_some() {
                    let s = raw.field(key, 800)?;
                    ensure!(
                        s.encode_utf16().count() <= 200,
                        "イベント条件は200文字以内で指定してください"
                    );
                }
            }
            ensure!(
                raw.get("label").is_none() || name == "labeled",
                "label は labeled 専用です"
            );
            ensure!(
                raw.get("run").is_none() || name == "workflow_finished",
                "run は workflow_finished 専用です"
            );
            for key in ["from", "exceptFrom", "in"] {
                if raw.get(key).is_none() {
                    continue;
                }
                let mut values = list(raw, key)?;
                for s in &mut values {
                    if key != "in" {
                        *s = person(&routes, s)?;
                    } else {
                        let found = routes
                            .iter()
                            .filter(|r| place(r) == *s || r.s("repo").eq_ignore_ascii_case(s))
                            .collect::<Vec<_>>();
                        ensure!(
                            found.len() == 1,
                            "このボットに登録済みの GitHub リポジトリを1件指定してください"
                        );
                        *s = place(found[0]);
                    }
                }
                values.sort();
                values.dedup();
                rule[key] = json!(values);
            }
            if let Some(subject) = raw["subject"].as_str() {
                let subject = pr(subject)?;
                let repo = subject.split_once('#').unwrap().0;
                let found = routes
                    .iter()
                    .filter(|r| r.s("repo").eq_ignore_ascii_case(repo))
                    .collect::<Vec<_>>();
                ensure!(
                    found.len() == 1,
                    "対象リポジトリをこのボットの GitHub 連携で確認してください"
                );
                let key = place(found[0]);
                ensure!(
                    rule["in"].is_null() || rule["in"] == json!([key]),
                    "対象とリポジトリが一致しません"
                );
                rule["in"] = json!([key]);
                rule["subject"] = json!(subject);
            }
            if matches!(name, "ci_passed" | "ci_finished" | "pr_conflicted") {
                ensure!(
                    rule["subject"].is_string()
                        && rule["from"].is_null()
                        && rule["exceptFrom"].is_null(),
                    "対象の PR を指定し、人物の条件を外してください"
                );
            }
            if name == "workflow_finished" {
                ensure!(
                    digits(raw.s("run"), 20)
                        && rule["in"].as_array().is_some_and(|a| a.len() == 1)
                        && rule["in"][0].as_str().is_some_and(|v| v
                            .strip_prefix("github:")
                            .and_then(|p| p.split_once(':'))
                            .is_some_and(|(a, b)| digits(a, 32) && digits(b, 32)))
                        && ["subject", "from", "exceptFrom"]
                            .iter()
                            .all(|k| raw.get(*k).is_none()),
                    "ワークフローには登録済みリポジトリと実行番号を指定してください"
                );
            }
            ensure!(
                LOCAL.contains(&name) || watch,
                "このホストでは github.{name} を受信できません。trigger-options で対応するイベントを確認してください"
            );
            rules.push(rule);
        }
        if rules.is_empty() {
            def.as_object_mut().unwrap().remove("on");
        } else {
            def["on"] = json!(rules);
        }
    }
    let on = def["on"].as_array();
    if let Some(rules) = on {
        ensure!(
            def["bot"].is_object() && p["days"] != "once",
            "イベントにはボットを指定してください"
        );
        ensure!(
            !rules.iter().any(|v| v["event"] == "workflow_finished") || def["once"]["by"].is_i64(),
            "ワークフローには期限付きの待機が必要です"
        );
        if p.n("dtstart") >= NEVER && !def["once"].is_object() {
            p["days"] = json!("event");
            p["at"] = json!(format!("github.{}", rules[0].s("event")));
            p.as_object_mut().unwrap().remove("rrule");
            def.as_object_mut().unwrap().remove("localEvent");
        }
    } else if patch.get("on").is_some() && p.n("dtstart") >= NEVER {
        ensure!(
            def["once"]["by"].is_i64(),
            "予定またはイベントを残してください"
        );
    }
    Ok(())
}
pub(crate) fn matches(rule: &V, input: &V) -> bool {
    if rule["source"] != "github" || format!("github.{}", rule.s("event")) != input.s("event") {
        return false;
    }
    let includes = |key: &str, v: &V| {
        rule[key]
            .as_array()
            .is_some_and(|values| values.contains(v))
    };
    let actor = &input["_actorId"];
    (!rule["in"].is_array() || includes("in", &input["_placeId"]))
        && !includes("exceptFrom", actor)
        && (rule["event"] != "pr_opened" || !input.yes("_owner") || rule.yes("fromOwner"))
        && ((rule["from"].is_null() && !rule.yes("fromOwner"))
            || includes("from", actor)
            || rule.yes("fromOwner") && input.yes("_owner"))
        && (rule["subject"].is_null() || rule["subject"] == input["subject"])
        && (rule["label"].is_null() || rule["label"] == input["_label"])
        && (rule["run"].is_null() || rule["run"] == input["_run"])
        && (rule["textContains"].is_null()
            || input
                .s("body")
                .to_lowercase()
                .contains(&rule.s("textContains").to_lowercase()))
}

pub(crate) fn warning(db: &Store, def: &V, bot: &str) -> Result<Option<V>> {
    let Some(rules) = def["on"].as_array() else {
        return Ok(None);
    };
    if rules.is_empty() {
        return Ok(None);
    }
    let routes = db.rows(
        "SELECT owner,repo_id FROM github_routes WHERE bot=? AND enabled=1",
        [bot],
    )?;
    let unsupported = rules.iter().any(|r| !LOCAL.contains(&r.s("event")));
    let connected = db.features()?.github
        && !routes.is_empty()
        && rules.iter().all(|rule| {
            rule["in"]
                .as_array()
                .is_none_or(|places| places.iter().all(|k| routes.iter().any(|r| *k == place(r))))
        });
    let partial = db.features()?.github
        && rules.iter().any(|rule| {
            LOCAL.contains(&rule.s("event"))
                && routes.iter().any(|r| {
                    rule["in"]
                        .as_array()
                        .is_none_or(|places| places.contains(&json!(place(r))))
                })
        });
    Ok((unsupported || !connected)
        .then(|| json!({"unsupported":unsupported,"connected":connected,"source":"github","partial":partial})))
}
