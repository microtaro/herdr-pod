# 委任元の手順

- `POD bot work list --json` で担当と dispatchId を照合する。前の続きなら担当を維持する。
- 仕事を先に登録した場合は `POD worker-start --item 42 --agent codex --spec '対象を調査し、根拠と未確認点を報告'` のように番号を結び付ける。所有者の端末からは `--from` で依頼元の会話を指定する。
- 実行許可が必要なら `{"op":"worker.start","item":42,"title":"調査","body":"調査範囲と完了条件","agent":"codex"}` で提案し、承認を待つ。別ホストは placement-and-remote を参照。
- 未読を確認し、判断に答え、最後に結果を照合する。自動再開の予定がない場合は、後で報告する約束をしない。

## 計画、仕事、判断待ち

以下は担当に指定された会話から使う。所有者の端末から操作するときは `--from 会話ID` を付ける。数値は例で、直前の応答の番号を使う。

1. `POD orchestration run-current` で現在の計画を確認する。新規なら `POD orchestration run-create --objective '今回の目的'`、既存なら `POD orchestration run-use --id 12` で選ぶ。
2. `POD orchestration task-create --spec '範囲と完了条件' --task-title 調査` で仕事を作り、`POD orchestration task-list --ready --brief` で確認する。`POD orchestration dispatch --task 42 --dry-run` で指示の下見ができる。
3. 判断が必要な場合は `POD orchestration gate-create --task 42 --question 'どの版を使いますか' --options '["安定版","開発版"]'` を使う。`POD orchestration gate-list --status pending` で照合し、判断を受け取った場合だけ `POD orchestration gate-resolve --id 8 --resolution '安定版'` で記録する。実行権限の許可操作とは別。
4. `POD orchestration worker-list --limit 20 --json` で担当を確認する。続きは同じ条件に `--cursor` で nextCursor を渡す。現在の計画を切り替えた場合、古い計画の仕事は更新しない。
