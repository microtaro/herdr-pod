# 仕事の確認と更新

`POD bot work list` は自分が開始した作業と再利用できる作業場所を表示する。端末の所有者は `--bot 名前` も指定する。別ホストに送った依頼は手元の最終記録なので、状態が不明なら再送前に照会する。`POD bot asks` で自分の質問を確認する。どちらも `--json` に対応する。work list に asOf があればターン開始時点の一覧。最新の状態を再確認するまで更新・削除の根拠にしない。

- 新しい仕事は `{"op":"item.add","title":"調査","goal":"再現条件を示す"}`。後で着手するなら state に planned を指定する。
- `{"op":"work","item":42}` で履歴を取得する。nextCursor があれば after に渡す。進捗は `{"op":"item.comment","item":42,"body":"対象を特定"}`。
- 判断を仕事に残す設定なら `{"op":"item.ask","item":42,"reason":"対象版を選ぶ","questions":[{"prompt":"対象は？","options":["安定版","開発版"],"recommended":0}]}`。チャットで聞く設定なら直接尋ねる。
- 完了条件を満たしたら `{"op":"item.set","item":42,"state":"done","note":"根拠"}`。
- 本人がこの会話で過去の仕事との関連を切るよう明示した場合だけ `POD bot work forget` を使う。実行中の仕事を停止する操作とは区別する。
