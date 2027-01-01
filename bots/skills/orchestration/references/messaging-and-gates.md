# 質問・報告・承認

Worker は以下の JSON を会話の `act current` に一件ずつ渡す。

- 進捗は `{"op":"progress","note":"対象を特定、修正中"}`。受信箱の確認は `{"op":"check","peek":true}`。
- 委任元への質問は `{"op":"ask","question":"どの版を対象にしますか","options":"安定版,開発版"}`。そのターンを終了し、回答が届いてから進める。
- 所有者の判断が必要な場合は `{"op":"decision_gate","question":"公開しますか","options":["はい","いいえ"]}`。承認されるまで実行しない。
- 終了報告は worker-teardown を参照。Bot 本人の仕事の状態変更や他の会話への再送はしない。
