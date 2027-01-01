# どこで実行するか

- 通常の Bot がこのホストで直接委任できるのは自動委任が許可された現在の作業場所だけ。場所を変える場合は `act current` で `{"op":"worker.start","item":42,"title":"独立調査","body":"範囲と完了条件","agent":"codex","worktree":"new-child","repo":"id:候補ID"}` を提案する。既存の場所なら repo を外し、worktree に id:候補ID を設定する。
- 所有者の端末では `POD worker-start --from 会話ID --worktree new-child --repo id:候補ID --spec '担当範囲'`。親のない場所は new-top-level。既存の場所には `--worktree id:候補ID` を指定する。補助 Worker の起動が許可された Worker は会話に渡された候補と範囲を守り、--from は省く。
- 別ホストは `POD bot list --json` の同じ行から server.on と対象 ID を取り、`POD orchestration worker-start --on ホスト --agent codex --worktree id:対象ID --spec '依頼文'` とする。ホスト名や ID を推測しない。`--environment local` は実行環境の指定。接続先は `--on` で選ぶ。
- 別ホストで作る場合は対象 Bot の Git プロジェクトを `--repo id:対象ID` で指定する。ホスト間の親子付けはできないため、new-child も独立した作業場所になり警告が出る。別ホストに手元の --item を付けない。
- 長文は `--spec` の代わりに `--spec-file -` で標準入力から渡せる。所有者の端末ではファイルのパスも指定できる。
- approval_required なら所有者の確認を待つ。sending は送信中。受領や完了を推測しない。再送前に委任の状態を照合する。接続先に必要な内容だけを渡す。

`POD orchestration worker-list --include-remote --json` は今のページにある委任先の状態を確認する。hostErrors がある行では最終記録と現在の状態を区別する。別ホスト自身の一覧は所有者が `POD orchestration worker-list --on ホスト --json` で照会する。両方の指定は併用できない。別ホストで発行された受付番号は所有者が `POD orchestration request-show --on ホスト --request 受付番号` で確認する。

編集範囲が重なる場合は既存の変更を保持する。期間付きの作業一覧は発見用。接続先を確認し、そのホストで期間指定なしの `POD worktree ps --json` から再利用先を選ぶ。新しい作業場所の作成と初期化は別の判断で、作成が成功しても初期化に失敗した場所を複製しない。
