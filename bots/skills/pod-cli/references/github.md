# GitHub の通知と PR の追跡

原則として PR を作った担当がマージ可能になるまで追う。SOUL.md や依頼で「PR 作成まで」と決まっていれば、その終了条件を依頼文に明記する。委任元が監視するのは明示された場合か担当の終了後だけ。監視を設定せずに通知を約束しない。

`POD automations trigger-options --source github --bot 名前` で接続状態と利用可能なイベントを確認する。依頼された PR に限り `POD automations watch-pr 'owner/repo#123' --bot 名前 --for 2h` で期限を切って追跡する。状態の確認と外部への投稿・承認は区別し、外部操作には本人の許可を得る。
