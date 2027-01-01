# 質問・報告・承認

委任元から同じ担当への追加依頼は `POD orchestration send --to dispatch:委任ID --type dispatch --subject '調査の続き' --body '追加で確認する範囲と完了条件'`。対象と直前の委任が一致することを先に確認する。本人が閉じた担当は再開を頼まれるまで起こさない。受付結果が分からないときは別の ID で再送しない。

本文と件名にシェルの展開が入らないようにする。長い本文は `--body-file`、開始時の依頼は `--spec-file` で標準入力を指定できる。PowerShell では文字コードと引用符に注意する。

Worker は以下の JSON を会話の `act current` に一件ずつ渡す。

- 進捗は `{"op":"progress","note":"対象を特定、修正中"}`。受信箱の確認は `{"op":"check","peek":true}`。
- 委任元への質問は `{"op":"ask","question":"どの版を対象にしますか","options":"安定版,開発版"}`。そのターンを終了し、回答が届いてから進める。
- 所有者の判断が必要な場合は `{"op":"decision_gate","question":"公開しますか","options":["はい","いいえ"]}`。承認されるまで実行しない。
- 終了報告は worker-teardown を参照。Bot 本人の仕事の状態変更や他の会話への再送はしない。
