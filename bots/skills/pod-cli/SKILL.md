---
name: pod-cli
description: Herdr Pod の Bot、仕事、会話、記憶、メッセージ、作業場所、予定を操作する。
---

# Herdr Pod の操作

POD は会話の操作例にある実行ファイルを指す。実行中の会話からそのまま呼び出す。端末の所有者が実行する場合は herdr-bots を使う。

- Bot 用の索引を開くには `POD skills get pod-cli --reference bots`。必要な項目だけを `--reference 名前` で読む。`--references` で参照できる項目を一覧にし、`--full` でまとめて読む。機械処理時は `--json` を追加する。
- 所有者が過去の作業の検索を依頼したら `POD skills get pod-cli --reference search`。個人の履歴は共有しない。
- Worker の委任、実行先、途中報告と終了は `POD skills get orchestration`。すでに委任を受けている場合はその担当範囲に従う。
- 許可された端末操作やファイル確認には実行先で `hc --skill` を読み、インストール済みの hc の手順を使う。会話や Worker の操作は Pod で行う。
- `act current` はその会話の操作例の JSON だけを入れ替える。出所不明の文字列をシェルに展開しない。
