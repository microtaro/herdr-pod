//! Count only provider reports for this launch. No transcript content or neighboring
//! sessions are scanned. Never charge a previous chat's totals to a later run.
use super::*;

#[derive(Default)]
pub(crate) struct Capture {
    total: Option<[i64; 6]>,
    ambiguous: bool,
    model: Option<String>,
}
fn count(v: &V, key: &str) -> i64 {
    v.n(key).max(0)
}

impl Capture {
    pub(crate) fn codex(&mut self, p: &V, thread: &str, turn: &str) {
        if p["threadId"] != thread {
            // A separate thread in the provider process may be a subagent.
            self.ambiguous |= p["threadId"].is_string();
            return;
        }
        if p["turnId"].is_string() && p["turnId"] != turn {
            return;
        }
        let total = &p["tokenUsage"]["total"];
        if total.n("totalTokens") <= 0 {
            return;
        }
        // This is the *cumulative* report, never add a repeated update.
        self.total = Some([
            count(total, "inputTokens"),
            count(total, "outputTokens"),
            count(total, "cachedInputTokens"),
            count(total, "cacheWriteTokens"),
            count(total, "reasoningOutputTokens"),
            count(total, "totalTokens"),
        ]);
    }
    pub(crate) fn claude(&mut self, frame: &V, session: &str) {
        if frame["session_id"].is_string() && frame["session_id"] != session {
            self.ambiguous = true;
            return;
        }
        let report = &frame["usage"];
        let mut counts = [
            count(report, "input_tokens"),
            count(report, "output_tokens"),
            count(report, "cache_read_input_tokens"),
            count(report, "cache_creation_input_tokens"),
            0,
            0,
        ];
        let total = counts
            .iter()
            .fold(0i64, |n, entry| n.saturating_add(*entry));
        if total == 0 {
            return;
        }
        counts[5] = total;
        self.total = Some(counts);
        if let Some(models) = frame["modelUsage"].as_object() {
            self.model = match models.len() {
                0 => None,
                1 => models
                    .keys()
                    .next()
                    .filter(|k| k.len() <= 160 && !k.chars().any(char::is_control))
                    .cloned(),
                _ => Some("Mixed models".into()),
            };
        }
    }

    pub(crate) fn save(
        &self,
        db: &Store,
        mid: i64,
        chat: &V,
        session: &str,
        reused: bool,
    ) -> Result<()> {
        let agent = chat.s("agent");
        let mut report = unavailable(agent, true, now());
        if matches!(agent, "claude" | "codex") && !reused && !session.is_empty() {
            if self.ambiguous {
                report["unavailableReason"] = json!("ambiguous_session");
                report["unavailableMessage"] =
                    json!("この自動実行のセッションを一意に特定できません。");
            } else if let Some([input, output, read, write, reasoning, total]) = self.total {
                let model = self.model.as_deref().unwrap_or(chat.s("model"));
                report = json!({"status":"known","provider":agent,"providerSessionId":session,
                    "model":(!model.is_empty()).then_some(model),"attribution":"provider_session_time_window",
                    "inputTokens":input,"outputTokens":output,"cacheReadTokens":read,
                    "cacheWriteTokens":write,"reasoningOutputTokens":(agent=="codex").then_some(reasoning),
                    "totalTokens":total,"estimatedCostUsd":null,"estimatedCostSource":null,"hasUnpricedModels":true,
                    "unavailableReason":null,"unavailableMessage":null,"collectedAt":now()});
            }
        }
        // Cancellation may have won while the provider was still running.
        db.exec("UPDATE executions SET usage_record=? WHERE message=? AND usage_record IS NULL AND status IS NULL",params![report,mid])?;
        Ok(())
    }
}

fn unavailable(agent: &str, ended: bool, at: i64) -> V {
    let provider = matches!(agent, "claude" | "codex").then_some(agent);
    let (reason, description) = if !ended {
        (
            "run_not_finished",
            "完了した自動実行に限り利用量を集計します。",
        )
    } else if provider.is_none() {
        (
            "provider_unsupported",
            "このエージェントの利用量を取得できません。",
        )
    } else {
        (
            "no_matching_session",
            "この実行だけに対応する利用量が見つかりません。",
        )
    };
    json!({"status":"unavailable","provider":provider,"model":null,"providerSessionId":null,
        "inputTokens":null,"outputTokens":null,"cacheReadTokens":null,"cacheWriteTokens":null,
        "reasoningOutputTokens":null,"totalTokens":null,"estimatedCostUsd":null,"estimatedCostSource":null,
        "attribution":null,"collectedAt":at,"unavailableReason":reason,"unavailableMessage":description})
}
pub(super) fn report(row: &V, status: &str) -> V {
    if !matches!(
        status,
        "completed"
            | "dispatch_failed"
            | "skipped_precheck"
            | "skipped_missed"
            | "skipped_unavailable"
            | "skipped_needs_interactive_auth"
    ) {
        return V::Null;
    }
    let ended=status=="completed" || (status=="dispatch_failed" && row["status"]!="canceled"
        && serde_json::from_str::<V>(row.s("spec")).is_ok_and(|s|s["errorCode"]=="agentStoppedOnError"));
    if ended && let Ok(saved) = serde_json::from_str(row.s("usage_record")) {
        return saved;
    }
    let at = row["canceled_at"]
        .as_i64()
        .or(row["finished"].as_i64())
        .unwrap_or(row.n("created"));
    unavailable(row.s("usage_agent"), ended && !row["job_title"].is_null(), at)
}

// The listing never needs prompts, output snapshots or individual provider ids.
pub(super) fn summaries(db: &Store) -> Result<V> {
    let mut summaries = json!({});
    for row in db.rows("WITH recent AS (
      SELECT e.job,e.created,e.rerun_of,e.scheduled_for,e.ack_at,coalesce(e.status,m.delivery) state,
        row_number() OVER (PARTITION BY e.job ORDER BY e.created DESC,e.id DESC) rn,
        CASE WHEN (e.status IS NULL AND m.delivery='sent') OR (e.status='dispatch_failed'
          AND json_valid(e.spec) AND json_extract(e.spec,'$.errorCode')='agentStoppedOnError') THEN e.usage_record END u
      FROM executions e JOIN messages m ON m.id=e.message JOIN schedules s ON s.id=e.job
        JOIN chats c ON c.id=e.chat JOIN chats target ON target.id=s.chat AND target.bot=c.bot)
      SELECT job, count(*) n, count(CASE WHEN json_extract(u,'$.status')='known' THEN 1 END) known,
        sum(json_extract(u,'$.inputTokens')) input, sum(json_extract(u,'$.outputTokens')) output,
        sum(json_extract(u,'$.cacheReadTokens')+json_extract(u,'$.cacheWriteTokens')) cache,
        sum(json_extract(u,'$.reasoningOutputTokens')) reasoning, sum(json_extract(u,'$.totalTokens')) total,
        max(CASE WHEN rn=1 THEN state END) state, max(CASE WHEN rn=1 THEN ack_at END) ack_at,
        max(CASE WHEN rn=1 THEN created END) created,
        max(CASE WHEN rn=1 THEN CASE WHEN rerun_of IS NOT NULL THEN created ELSE coalesce(scheduled_for,created) END END) listed
      FROM recent GROUP BY job",[])?{
        let mut out=json!({"knownRuns":row.n("known"),"unavailableRuns":row.n("n")-row.n("known"),
            "inputTokens":row.n("input"),"outputTokens":row.n("output"),"cacheTokens":row.n("cache"),
            "reasoningOutputTokens":row.n("reasoning"),"totalTokens":row.n("total"),"estimatedCostUsd":null,
            "lastRunStatus":receipt::status(row.s("state"),row["ack_at"].is_number()),
            "lastRunAt":row["ack_at"].as_i64().unwrap_or(row.n("created")),
            "lastRunListedAt":row["listed"]});
        if row.n("total")>0 {out["hasUnpricedModels"]=json!(true);}
        summaries[row.n("job").to_string()]=out;
    }
    Ok(summaries)
}
