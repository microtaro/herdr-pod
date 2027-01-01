//! R274. Claude permission-mode ladder and retry facts, scoped to one process.
use super::*;

#[derive(Debug)]
enum Retry {
    Model(V),
    Fast(V),
    At(Instant),
}

#[derive(Default)]
pub(super) struct Facts {
    pub bypass: Option<bool>,
    auto_disabled: bool,
    retry: Option<Retry>,
    pub model: V,
    pub fast: V,
}

impl Facts {
    fn due(&self, at: Instant) -> bool {
        match &self.retry {
            Some(Retry::Model(model)) => *model != self.model,
            Some(Retry::Fast(fast)) => *fast != self.fast,
            Some(Retry::At(when)) => at >= *when,
            None => false,
        }
    }

    pub fn owed(&self, applied: Option<&str>, at: Instant) -> bool {
        if applied == Some(PLAN) || self.bypass == Some(true) {
            return false;
        }
        if self.bypass.is_none() {
            return applied.is_none();
        }
        if self.retry.is_some() {
            return self.due(at);
        }
        applied.is_none()
    }

    fn allowed(&self, mode: &'static str) -> &'static str {
        if mode == AUTO || (mode == FULL && self.bypass == Some(false)) {
            if self.auto_disabled { ASK } else { AUTO }
        } else {
            mode
        }
    }

    pub fn steps(&self, mode: &'static str, at: Instant) -> Vec<&'static str> {
        if mode != FULL || self.bypass == Some(true) {
            return vec![self.allowed(mode)];
        }
        let mut out = vec![ASK];
        if !self.auto_disabled && (self.retry.is_none() || self.due(at)) {
            out.push(AUTO);
        }
        if self.bypass.is_none() {
            out.push(FULL);
        }
        out
    }

    pub fn apply(
        &mut self,
        wanted: &'static str,
        mut exchange: impl FnMut(&[&str]) -> Result<Vec<V>>,
        clock: impl Fn() -> Instant,
    ) -> Result<&'static str> {
        let mut refused = std::collections::HashSet::new();
        loop {
            let modes = self.steps(wanted, clock());
            let replies = exchange(&modes)?;
            let now = clock();
            let mut applied = None;
            let mut unknown = false;
            let mut last_refusal = false;
            let mut temporary = false;
            for (index, &mode) in modes.iter().enumerate() {
                let reply = replies.get(index).unwrap_or(&V::Null);
                if accepted(reply) {
                    if mode == FULL {
                        self.bypass = Some(true);
                    }
                    if mode == AUTO {
                        self.auto_disabled = false;
                        self.retry = None;
                    }
                    applied = Some(mode);
                    unknown = false;
                    last_refusal = false;
                    continue;
                }
                let fallback = mode == AUTO && wanted == FULL;
                let denied = reply["subtype"] == "error";
                let code = reply.s("errorCode");
                let detail = reply.s("error");
                if denied && mode == FULL && bypass_refused(reply) {
                    self.bypass = Some(false);
                } else if denied
                    && mode == AUTO
                    && !bypass_refused(reply)
                    && (code == "auto_mode_settings"
                        || detail.contains("auto mode disabled by settings"))
                {
                    self.auto_disabled = true;
                    self.retry = None;
                } else if denied
                    && mode == AUTO
                    && !bypass_refused(reply)
                    && (fallback
                        || code.starts_with("auto_mode")
                        || detail.contains("Cannot set permission mode to auto"))
                {
                    temporary = true;
                    self.retry = Some(match code {
                        "auto_mode_model" => Retry::Model(self.model.clone()),
                        "auto_mode_fast_mode" => Retry::Fast(self.fast.clone()),
                        _ => Retry::At(now + Duration::from_secs(60)),
                    });
                } else {
                    unknown = true;
                    if fallback {
                        temporary = true;
                        self.retry = Some(Retry::At(now + Duration::from_secs(10)));
                    }
                    continue;
                }
                refused.insert(mode);
                last_refusal = true;
            }
            ensure!(
                !unknown,
                "Claude の権限の適用結果が不明なため送信を中止しました"
            );
            let next = self.allowed(wanted);
            if let Some(mode) = applied
                && (!last_refusal || temporary || mode == next)
            {
                return Ok(mode);
            }
            ensure!(
                !refused.contains(next) && refused.len() <= 2,
                "Claude が権限の変更を拒否しました"
            );
            // Re-enter exchange only after learning a new refusal. The
            // single writer rechecks ownership before every request.
        }
    }
}

#[test]
fn retry_and_refusals() -> Result<()> {
    let t = Instant::now();
    let later = |secs| t + Duration::from_secs(secs);
    let yes = json!({"subtype":"success"});
    let no = |code| json!({"subtype":"error","errorCode":code});
    for code in [
        "auto_mode_model",
        "auto_mode_fast_mode",
        "auto_mode_unavailable",
        "other",
    ] {
        let mut facts = Facts::default();
        let mode = facts.apply(
            FULL,
            |steps| {
                assert_eq!(steps, [ASK, AUTO, FULL]);
                Ok(vec![yes.clone(), no(code), no("bypass_restricted")])
            },
            || t,
        )?;
        assert_eq!(mode, ASK);
        assert_eq!(facts.steps(FULL, later(59)), [ASK]);
        assert!(!facts.owed(Some(ASK), later(59)));
        if code == "auto_mode_model" {
            facts.fast = json!(true);
            assert!(!facts.due(later(91)));
            facts.model = json!("new");
        } else if code == "auto_mode_fast_mode" {
            facts.model = json!("new");
            assert!(!facts.due(later(91)));
            facts.fast = json!(true);
        }
        assert!(facts.owed(Some(ASK), later(60)));
        assert_eq!(facts.steps(FULL, later(60)), [ASK, AUTO]);
        assert_eq!(
            facts.apply(FULL, |_| Ok(vec![yes.clone(), yes.clone()]), || later(60))?,
            AUTO
        );
        assert!(!facts.owed(Some(AUTO), later(900)));
    }
    let mut facts = Facts::default();
    assert!(
        facts
            .apply(
                FULL,
                |_| Ok(vec![yes.clone(), V::Null, no("bypass_not_launched")]),
                || t
            )
            .is_err()
    );
    assert!(!facts.due(later(9)));
    assert!(facts.due(later(10)));
    assert_eq!(
        facts.apply(
            FULL,
            |_| Ok(vec![yes.clone(), no("auto_mode_settings")]),
            || later(10)
        )?,
        ASK
    );
    assert_eq!(facts.steps(FULL, later(900)), [ASK]);
    assert_eq!(facts.steps(AUTO, later(900)), [ASK]);
    let mut facts = Facts {
        bypass: Some(true),
        ..Default::default()
    };
    let mut count = 0;
    let mode = facts.apply(
        FULL,
        |steps| {
            count += 1;
            if count == 1 {
                assert_eq!(steps, [FULL]);
                return Ok(vec![no("bypass_disabled")]);
            }
            assert_eq!(steps, [ASK, AUTO]);
            Ok(vec![yes.clone(), yes.clone()])
        },
        || t,
    )?;
    assert_eq!(mode, AUTO);
    assert_eq!(count, 2);
    let mut facts = Facts::default();
    assert!(
        facts
            .apply(AUTO, |_| Ok(vec![no("auto_mode_model")]), || t)
            .is_err()
    );
    assert_eq!(
        facts.apply(
            AUTO,
            |steps| Ok(if steps == [AUTO] {
                vec![no("auto_mode_settings")]
            } else {
                vec![yes.clone()]
            }),
            || t
        )?,
        ASK
    );
    Ok(())
}
