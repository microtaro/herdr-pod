# 作業先と Herdr の操作

端末を調べる必要があるときは `hc --skill` を実行する。そこにある接続先の指定と、一覧、読み取り、実行結果の待ち方を使う。既存の端末への入力や停止は明示的に許可された自分の対象に限る。画面用の mod 開発手順は `herdr-app --skill` を使う。

Pod の作業場所は `POD bot work list --json` の workspaces で確認する。別ホストや独立した作業場所への委任は `POD skills get orchestration --reference placement-and-remote` に従う。hc で別の CLI を直接起動して委任や承認の記録を迂回しない。

同じ変更の続きは既存の担当と作業場所に戻す。別の仕事と競合するときは変更を退避・削除せず、許可済みの対象から独立した場所を作る。対象が複数あり特定できないときは依頼元に確認する。

- 現ホストの登録済みリポジトリは `POD repo list --json`。新しい場所を使う Worker には repos の workerSelector を `--repo` に渡す。
- 既存の場所は `POD worktree ps --since 7d --limit 20 --json`。worktrees の workerSelector がある行だけ `--worktree` に渡せる。会話を開く場合は chatId を確認する。期間を外せば古い記録も調べられる。
- 所有者が新規作成するときは `POD worktree create --repo id:登録ID --name ブランチ名 --json`。複数の登録先から選ぶ場合は `POD worktree create --project 登録ID --member api --member web --name ブランチ名 --json`。応答が途切れたら再作成前に一覧を確認する。Bot は作成せず、委任元に提案する。
