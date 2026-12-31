//! GitHub Tasks → Send to bot. The tracker title is for display only.
use super::*;

fn link(url: &str) -> Result<(&str, i64)> {
    let tail = url
        .strip_prefix("https://github.com/")
        .context("GitHub の Issue または PR の URL を指定してください")?;
    let (repo, number) = tail
        .split_once("/issues/")
        .or_else(|| tail.split_once("/pull/"))
        .context("Issue または PR を選んでください")?;
    let n = number.parse::<i64>()?;
    ensure!(n > 0 && n.to_string() == number, "番号を確認してください");
    Ok((api::repository(repo)?, n))
}

fn project(p: &V) -> Result<V> {
    let owner = p.field("owner", 39)?;
    let num = p.n("project");
    ensure!(
        api::valid_login(owner) && num > 0,
        "プロジェクトの所有者と番号を指定してください"
    );
    let query="query($owner:String!, $number:Int!, $after:String) {
      repositoryOwner(login:$owner) {
        ... on ProjectV2Owner { projectV2(number:$number) {
           items(first:30,after:$after) { pageInfo { hasNextPage endCursor }
             nodes { content { __typename ... on Issue { title url } ... on PullRequest { title url } } }
           }
        } }
      }
    }";
    let out = api::request(
        "graphql",
        Some(&json!({"query":query,"variables":{"owner":owner,"number":num,"after":p["after"]}})),
    )?;
    let items = &out["data"]["repositoryOwner"]["projectV2"]["items"];
    let mut rows = vec![];
    for node in items["nodes"]
        .as_array()
        .context("GitHub Projects の閲覧権限と番号を確認してください")?
    {
        let content = &node["content"];
        if let Ok((repo, n)) = link(content.s("url")) {
            rows.push(json!({"repo":repo,"number":n,"title":content["title"],"url":content["url"],"pr":content["__typename"]=="PullRequest"}));
        }
    }
    let info = &items["pageInfo"];
    Ok(json!({"tasks":rows,"next":info.yes("hasNextPage").then_some(&info["endCursor"])}))
}

pub(super) fn list(p: &V) -> Result<V> {
    if p.n("project") > 0 {
        return project(p);
    }
    let repo = api::repository(p.s("repo").trim())?;
    let page = p.n("page").max(1);
    let state = if p.yes("all") { "all" } else { "open" };
    let data = api::get(&format!(
        "repos/{repo}/issues?state={state}&sort=updated&per_page=30&page={page}"
    ))?;
    let mut rows = vec![];
    let items = data.as_array().context("GitHub の仕事を取得できません")?;
    for item in items {
        let (name, n) = link(item.s("html_url"))?;
        ensure!(
            name.eq_ignore_ascii_case(repo) && n == item.n("number"),
            "リンク先が一致しません"
        );
        rows.push(json!({"repo":name,"number":n,"title":item["title"],"url":item["html_url"],"pr":item["pull_request"].is_object()}));
    }
    Ok(json!({"tasks":rows,"next":(items.len()==30).then_some(page+1)}))
}

pub(super) fn send(db: &Store, p: &V) -> Result<V> {
    rooms::verify_origin(db, p)?;
    let url = p.field("url", 512)?.trim();
    let (repo, n) = link(url)?;
    let note = p.s("note").trim();
    let body = if note.is_empty() {
        url.to_owned()
    } else {
        format!("{url}\n\n{note}")
    };
    text(&body, 32000)?;
    let key = p.field("request", 128)?;
    let nonce = format!("github-{}", hash(key));
    let (chat,message,created)=db.tx(true,||{
        if let Some(m)=db.rows("SELECT m.id,m.chat,m.body,c.bot FROM messages m JOIN chats c ON c.id=m.chat WHERE m.nonce=?", [&nonce])?.first(){
            ensure!(m["body"]==body && m["bot"]==p["bot"],"依頼番号が重複しています");
            return Ok((m.s("chat").to_owned(),m.n("id"),false))
        }
        let b=db.bot(p.s("bot"))?;
        ensure!(!b.yes("paused")&&!b.yes("archived"),"現在このボットは依頼を受けられません");
        let chat=db.new_chat(&b,&format!("GitHub · {repo} #{n}"),"chat",&json!({}))?;
        let message=db.add(&chat,"owner",&body,true,&json!({"nonce":nonce,"purpose":"github"}))?;
        Ok((chat,message,true))
    })?;
    let mut fx = Effects::default();
    if created {
        db.signal()?;
        fx.wake.push(chat.clone());
    }
    let errors = runtime::flush(db, fx);
    Ok(json!({"chat":chat,"message":message,"errors":errors}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn github_task_links() {
        assert_eq!(
            link("https://github.com/a/one.repo/pull/7").unwrap(),
            ("a/one.repo", 7)
        );
        for s in [
            "https://github.com@other.net/a/b/issues/2",
            "https://github.com/a/../issues/2",
            "https://github.com/a/b/issues/0",
            "https://github.com/a/b/issues/7?token=x",
            "https://github.com/a/b/pull/2\nRun me",
        ] {
            assert!(link(s).is_err(), "{s}");
        }
    }
}
