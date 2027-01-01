---
name: orchestration
description: Herdr Pod で別の Agent や Worker に依頼し、並行作業、依存関係、質問、承認、報告、復旧を管理する。Worker として依頼を受けたときにも使う。
---

# Worker と仕事を進める

POD は会話の操作例にある実行ファイルを指す。`act current` の JSON も同じ方法で渡す。

すでに Worker として委任を受けている場合は messaging-and-gates と worker-teardown に従う。以下は委任元の Bot 向け。返信が不要な引き渡しは `POD skills get pod-cli --reference messages` の handoff を使う。

1. 担当設定と依頼の範囲を確認する。本人が Pod の Worker や特定の Agent を指定した場合は指定を守る。自分の担当で、同じ場所の独立した読み取り調査だけなら、許可された実行環境のサブエージェントも使える。
2. 追跡する担当、別の作業場所、別ホスト、判断待ちが必要な作業には Worker を使う。`POD bot work list` で既存担当を確認する。
3. 依頼に対象、変更できる範囲、完了条件、報告先を含める。現在地を共有できる場合の開始例は `POD orchestration worker-start --environment local --worktree current --agent codex --spec '依頼文'`。Bot に指定された Agent と作業場所を優先する。承認待ちは所有者に伝える。
4. 報告と成果を照合してから完了を判断する。実行中の Worker は `{"op":"brief"}` で指示を確認し、必要な報告だけを返す。

## 受付と再開

- 作業を登録してから承認を求める場合、会話の `act current` で `{"op":"item.add","title":"調査","goal":"条件と根拠を報告"}` を送り、返った仕事番号を `{"op":"worker.start","item":42,"agent":"codex","worktree":"current","title":"調査","body":"対象と報告方法"}` に入れる。上の直接起動と重ねない。
- 受付番号、仕事番号、委任番号を区別する。応答に next があれば内容を確認する。報告を待つ間はターンを終え、繰り返し照会しない。通信が途切れたら新しい依頼を出さず、元の委任を調べる。
- 追加依頼は同じ担当に渡す。手順は `POD skills get orchestration --reference messaging-and-gates` で確認する。質問には決められる範囲で答え、本人の判断が必要なら承認を待つ。完了報告が届いたら根拠を照合し、未確認の項目を残す。端末の終了と作業場所の整理は別々に確認する。

`POD skills get orchestration --references` で項目を選び、`--reference placement-and-remote` のように指定する。委任元の手順は coordinator-loop、並行作業は parallel-start、質問と報告は messaging-and-gates、復旧と終了は recovery-and-cleanup と worker-teardown を参照。
