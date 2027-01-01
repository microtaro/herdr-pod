# 作業先と Herdr の操作

端末を調べる必要があるときは `hc --skill` を実行する。そこにある接続先の指定と、一覧、読み取り、実行結果の待ち方を使う。既存の端末への入力や停止は明示的に許可された自分の対象に限る。画面用の mod 開発手順は `herdr-app --skill` を使う。

Pod の作業場所は `POD bot work list --json` の workspaces で確認する。別ホストや独立した作業場所への委任は `POD skills get orchestration --reference placement-and-remote` に従う。hc で別の CLI を直接起動して委任や承認の記録を迂回しない。

同じ変更の続きは既存の担当と作業場所に戻す。別の仕事と競合するときは変更を退避・削除せず、許可済みの対象から独立した場所を作る。対象が複数あり特定できないときは依頼元に確認する。

- 現ホストの登録済みリポジトリは `POD repo list --json`。新しい場所を使う Worker には repos の workerSelector を `--repo` に渡す。
- 最近の作業は `POD worktree ps --since 7d --limit 20 --json`。所有者は hostId と集約時の hostScope.omittedHostIds を確認する。この一覧には再利用の宛先を含めない。同じホストで期間を外した `POD worktree ps --json` または `POD worktree list --json` を開き、workerSelector がある行だけ `--worktree` に渡す。

以下は所有者の端末で行う。Bot は候補を示し、作成・画面切替・整理を所有者に任せる。

- `POD worktree create --repo id:登録ID --name ブランチ名 --json`。複数なら `POD worktree create --project 登録ID --member api --member web --name ブランチ名 --json`。会話を開く場合は `--bot 名前 --activate` を付ける。直接作成では初期化を実行しない。`--setup inherit` は `--bot` が必要で、先頭の Git リポジトリの設定を確認する。初期化の実行には承認済みの worker-start が必要。
- 応答が途切れたら同じ依頼に `--retry-request 発行済みUUID` を付けて20分以内に照会する。新しい依頼で作り直さない。
- `POD worktree activate --worktree id:作業場所ID --chat 会話ID --json`。候補が1件なら --chat を省略できる。hostWindow の requested は表示依頼を受け付けた状態。none や unavailable では表示を確認できない。
- `POD workspace cleanup preview --json` で保持理由と対象を確認する。削除を明示的に決めた場合に限り、eligible の行の address と confirm を組にして `POD worktree rm --worktree 対象のaddress --confirm 確認値 --json` を実行する。状態が変わったら再度確認する。ブランチは残る。`POD workspace cleanup report --json` で削除の記録を確認できる。
