//! The words an agent writes during one turn. Every piece it finishes is kept
//! as its own row, and only the last one is the answer. A later piece used to
//! replace the earlier ones, so what was said along the way disappeared.
use super::*;

#[derive(Clone, Copy, Default, PartialEq)]
enum State {
    /// More words of this piece may come.
    #[default]
    Open,
    /// The provider has sent the piece in full.
    Whole,
    /// Already saved as a row. It is the answer when nothing follows.
    Kept,
}

/// Words that stay in the answer wherever they were said. Orca 1.4.329 folds
/// neither a plan nor a question that Codex asks without waiting, and its
/// structured-agent-session-turn-reply keeps such a question in the reply.
#[derive(Clone)]
struct Standing {
    text: String,
    /// The question without its choices.
    question: Option<String>,
}

#[derive(Clone, Default)]
pub(super) struct Prose {
    text: String,
    state: State,
    /// This piece is a plan.
    plan: bool,
    before: Vec<Standing>,
    after: Vec<Standing>,
}

impl Prose {
    pub(super) fn as_str(&self) -> &str {
        &self.text
    }
    /// Words that continue the piece, or begin one after a finished piece.
    pub(super) fn push(&mut self, words: &str, sink: &mut dyn Sink) -> Result<()> {
        if self.state != State::Open {
            self.begin(sink)?;
        }
        self.text.push_str(words);
        Ok(())
    }
    /// The next piece starts here.
    pub(super) fn begin(&mut self, sink: &mut dyn Sink) -> Result<()> {
        self.keep(sink)?;
        let text = std::mem::take(&mut self.text);
        if self.plan && !text.trim().is_empty() {
            self.before.push(Standing { text, question: None });
        }
        self.before.append(&mut self.after);
        self.state = State::Open;
        self.plan = false;
        Ok(())
    }
    /// The plan in full. Its streamed words need not match it.
    pub(super) fn plan(&mut self, text: &str, sink: &mut dyn Sink) -> Result<()> {
        self.whole(text, sink)?;
        self.plan = self.text == text;
        Ok(())
    }
    /// Codex asked something and goes on without the answer.
    pub(super) fn ask(&mut self, item: &V, sink: &mut dyn Sink) -> Result<()> {
        let mut questions = vec![];
        for q in item["questions"].as_array().into_iter().flatten().filter(|q| q["title"].is_string()) {
            let options: Vec<_> = q["options"].as_array().into_iter().flatten()
                .filter(|o| o.is_string()).map(|o| json!({"label":o})).collect();
            questions.push(json!({"question":q["title"],"options":options}));
        }
        let text = item.s("text").trim();
        if questions.is_empty() || text.is_empty() {
            return self.whole(item.s("text"), sink);
        }
        self.keep(sink)?;
        sink.event("asked", &json!({"text":text,"questions":questions}).to_string())?;
        let titles = questions.iter().map(|q| q.s("question")).collect::<Vec<_>>().join("\n\n");
        self.after.push(Standing { text: text.into(), question: Some(titles.trim().into()) });
        Ok(())
    }
    /// Everything this turn has to say, in its order. A question that the
    /// answer repeats word for word is told once.
    pub(super) fn full(&self) -> String {
        if self.before.is_empty() && self.after.is_empty() {
            return self.text.clone();
        }
        let asked: Vec<&str> = self.before.iter().chain(&self.after)
            .filter_map(|s| s.question.as_deref().map(|q| [s.text.as_str(), q])).flatten().collect();
        let mut out: Vec<&str> = vec![];
        for s in &self.before {
            if s.question.is_none() || !out.contains(&s.text.as_str()) { out.push(&s.text); }
        }
        let own = silence::text(&self.text).trim();
        if !own.is_empty() && !asked.contains(&own) { out.push(own); }
        for s in &self.after {
            if !out.contains(&s.text.as_str()) { out.push(&s.text); }
        }
        out.join("\n\n")
    }
    /// The full text of the piece. It replaces the words that streamed for it.
    pub(super) fn whole(&mut self, text: &str, sink: &mut dyn Sink) -> Result<()> {
        if text.trim().is_empty() || self.state == State::Kept && self.text == text {
            return Ok(());
        }
        if self.state != State::Open {
            self.begin(sink)?;
        }
        if self.text != text {
            text.clone_into(&mut self.text);
            sink.event("stream", text)?;
        }
        self.state = State::Whole;
        Ok(())
    }
    /// Save the piece as a row, because other work or other words follow it.
    pub(super) fn keep(&mut self, sink: &mut dyn Sink) -> Result<()> {
        if self.state != State::Kept && !self.text.trim().is_empty() {
            sink.event(if self.plan { "stands" } else { "said" }, &self.text)?;
            self.state = State::Kept;
        }
        Ok(())
    }
    /// A follow-up was read here. A piece still being written goes on.
    pub(super) fn settle(&mut self, sink: &mut dyn Sink) -> Result<()> {
        if self.state == State::Whole { self.keep(sink) } else { Ok(()) }
    }
    /// The final text as the provider reports it at the end of the turn.
    pub(super) fn answer(&mut self, text: &str, sink: &mut dyn Sink) -> Result<()> {
        if text.is_empty() || self.text == text {
            return Ok(());
        }
        // The report can join pieces that arrived one by one.
        if !text.contains(self.text.as_str()) {
            self.keep(sink)?;
        }
        text.clone_into(&mut self.text);
        self.state = State::Whole;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Rows(Vec<String>);
    impl Sink for Rows {
        fn tick(&mut self) -> Result<()> { Ok(()) }
        fn event(&mut self, kind: &str, body: &str) -> Result<()> {
            if matches!(kind, "said" | "stands" | "asked") { self.0.push(body.into()); }
            Ok(())
        }
        fn follow(&mut self) -> Result<Option<(i64, String)>> { Ok(None) }
        fn steered(&mut self, _: i64, _: bool, _: &str) -> Result<bool> { Ok(false) }
    }

    #[test]
    fn earlier_pieces_become_rows() -> Result<()> {
        let (mut p, mut rows) = (Prose::default(), Rows::default());
        // Claude sends the words, then the same piece in full, then a tool.
        p.push("まず", &mut rows)?;
        p.push("読む", &mut rows)?;
        p.whole("まず読む", &mut rows)?;
        assert!(rows.0.is_empty());
        p.keep(&mut rows)?;
        p.keep(&mut rows)?;
        // agy sends only words.
        p.push("次に", &mut rows)?;
        p.keep(&mut rows)?;
        p.whole("一つ目", &mut rows)?;
        p.whole("二つ目", &mut rows)?;
        p.answer("二つ目", &mut rows)?;
        assert_eq!(rows.0, ["まず読む", "次に", "一つ目"]);
        assert_eq!(p.as_str(), "二つ目");
        Ok(())
    }

    #[test]
    fn plans_and_questions_stay_in_the_answer() -> Result<()> {
        let question = json!({"text":"色は？\n- 赤\n- 青","questions":[{"title":"色は？","options":["赤","青"]}]});
        let (mut p, mut rows) = (Prose::default(), Rows::default());
        p.whole("聞いておきます", &mut rows)?;
        p.ask(&question, &mut rows)?;
        assert_eq!(p.as_str(), "聞いておきます");
        p.begin(&mut rows)?;
        p.whole("5 です", &mut rows)?;
        assert_eq!(p.full(), "色は？\n- 赤\n- 青\n\n5 です");
        assert_eq!(rows.0.len(), 2);
        // The question came last, or the answer only repeats it.
        let mut p = Prose::default();
        p.whole("5 です", &mut rows)?;
        p.ask(&question, &mut rows)?;
        assert_eq!(p.full(), "5 です\n\n色は？\n- 赤\n- 青");
        let mut p = Prose::default();
        p.ask(&question, &mut rows)?;
        p.whole("色は？", &mut rows)?;
        assert_eq!(p.full(), "色は？\n- 赤\n- 青");

        let mut p = Prose::default();
        p.push("# 案の途", &mut rows)?;
        p.plan("# 案\n1. 書く", &mut rows)?;
        assert_eq!(p.full(), "# 案\n1. 書く");
        p.begin(&mut rows)?;
        p.whole("進めてよいですか", &mut rows)?;
        assert_eq!(p.full(), "# 案\n1. 書く\n\n進めてよいですか");
        // An item without questions is an ordinary message.
        let mut p = Prose::default();
        p.ask(&json!({"text":"途中です","questions":null}), &mut rows)?;
        assert_eq!(p.full(), "途中です");
        Ok(())
    }

    #[test]
    fn words_before_the_last_tool_stay_the_answer() -> Result<()> {
        let (mut p, mut rows) = (Prose::default(), Rows::default());
        p.whole("結論", &mut rows)?;
        p.keep(&mut rows)?;
        p.whole("結論", &mut rows)?;
        p.answer("", &mut rows)?;
        assert_eq!((p.as_str(), rows.0.len()), ("結論", 1));
        p.answer("前置き\n結論", &mut rows)?;
        p.answer("別の結論", &mut rows)?;
        assert_eq!((p.as_str(), rows.0.len()), ("別の結論", 2));
        Ok(())
    }

    #[test]
    fn a_follow_up_does_not_split_a_piece() -> Result<()> {
        let (mut p, mut rows) = (Prose::default(), Rows::default());
        p.push("書きか", &mut rows)?;
        p.settle(&mut rows)?;
        p.push("け", &mut rows)?;
        p.whole("書きかけ", &mut rows)?;
        p.settle(&mut rows)?;
        assert_eq!(rows.0, ["書きかけ"]);
        Ok(())
    }
}
