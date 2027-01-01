---
name: orchestration
description: Worker への委任、作業場所の選択、承認、途中報告、結果の確認と復旧。
---

# Worker と仕事を進める

POD は会話の操作例にある実行ファイルを指す。`act current` の JSON も同じ方法で渡す。

すでに Worker として委任を受けている場合は messaging-and-gates と worker-teardown に従う。以下は委任元の Bot 向け。返信が不要な引き渡しは `POD skills get pod-cli --reference messages` の handoff を使う。

1. 担当設定と依頼の範囲を確認する。自分の担当で、同じ場所の独立した読み取り調査だけなら、許可された実行環境のサブエージェントも使える。
2. 追跡する担当、別の作業場所、別ホスト、判断待ちが必要な作業には Worker を使う。`POD bot work list` で既存担当を確認する。
3. 依頼に対象、変更できる範囲、完了条件、報告先を含める。開始は `POD orchestration worker-start --spec '依頼文'`。承認待ちは所有者に伝える。
4. 報告と成果を照合してから完了を判断する。実行中の Worker は `{"op":"brief"}` で指示を確認し、必要な報告だけを返す。

`POD skills get orchestration --references` で項目を選び、`--reference placement-and-remote` のように指定する。委任元の手順は coordinator-loop、並行作業は parallel-start、質問と報告は messaging-and-gates、復旧と終了は recovery-and-cleanup と worker-teardown を参照。
