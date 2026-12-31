// stablyai/orca 60ac12c0, MIT. See ORCA-LICENSE.
export const templates = [
  {
    "id": "pr-review",
    "name": "PR レビュー",
    "category": "コーディング",
    "face": "B1",
    "line": "レビューを依頼された PR を確認し、リスクのある変更を一覧にします。",
    "watches": "選んだリポジトリであなたのレビュー待ちの PR",
    "does": "各 PR をレビューし、リスクのある変更や不足しているテストをファイル名と行番号付きで一覧にします。",
    "reports": "ここで、レビュー依頼が来たとき",
    "english": {
      "name": "Pull request review",
      "line": "Reviews pull requests you’re asked to review and lists risky changes.",
      "watches": "Pull requests waiting on your review, in the repos you pick",
      "does": "Reviews each one and lists risky changes and missing tests, with file and line.",
      "reports": "Here, when a review is requested"
    },
    "firstChat": "対象のリポジトリを確認し、あなたのレビュー待ちのオープンな PR をレビューします。指摘事項はファイル名と行番号を添えてここに投稿します。GitHub にコメントするのは、あなたが許可した場合だけです。",
    "example1": "#4121：再試行カウンターがリセットされず、2 回目の障害で再試行が止まります。",
    "example2": "新規タイムアウト処理を確認するテストがありません。",
    "skills": [
      "pr-review-checklist"
    ],
    "apps": [
      "github"
    ],
    "events": [
      {
        "trigger": "PR のレビューを依頼されたとき",
        "action": "レビューしてここに投稿"
      }
    ],
    "times": []
  },
  {
    "id": "bug-investigation",
    "name": "バグ調査",
    "category": "コーディング",
    "face": "H1",
    "line": "報告されたバグを再現し、発生箇所を特定します。",
    "watches": "渡したバグ報告と、あなたに割り当てられた Linear の Issue",
    "does": "新規ワークスペースでバグを再現し、発生箇所を特定して修正案を提示します。",
    "reports": "ここで、再現手順と原因が分かったとき",
    "english": {
      "name": "Bug investigation",
      "line": "Reproduces a reported bug and finds where it starts.",
      "watches": "Bug reports you hand it, and Linear issues assigned to you",
      "does": "Reproduces the bug in a new workspace, finds where it starts, and proposes a fix.",
      "reports": "Here, when it has a repro and a cause"
    },
    "firstChat": "バグ報告または Issue のリンクを渡してください。新規ワークスペースで Agent を起動して再現手順を記録し、原因を報告します。修正を書くのは、あなたが同意した場合だけです。",
    "example1": "Windows で ORC-640 を再現。末尾に改行がないと、貼り付け時に最終行が欠落します。",
    "example2": "原因：貼り付け終了マーカーが最後のデータ断片より先に送信されます。修正を始めますか？",
    "skills": [
      "bug-reproduction"
    ],
    "apps": [
      "github",
      "linear"
    ],
    "events": [
      {
        "trigger": "Linear の Issue があなたに割り当てられたとき",
        "action": "Issue を調査"
      }
    ],
    "times": []
  },
  {
    "id": "dependency-updates",
    "name": "依存関係の更新",
    "category": "コーディング",
    "face": "M1",
    "line": "古いパッケージや脆弱性のあるパッケージを調べ、アップグレードを提案します。",
    "watches": "選んだリポジトリのパッケージ",
    "does": "セキュリティ情報と古いパッケージを緊急度順に一覧にします。同意を得てから、PR 1 件につき 1 グループを更新します。",
    "reports": "ここで、毎週月曜の午前 9 時",
    "english": {
      "name": "Dependency updates",
      "line": "Checks for outdated and vulnerable packages and proposes upgrades.",
      "watches": "Packages in the repos you pick",
      "does": "Lists advisories and outdated packages, most urgent first; upgrades one group per pull request once agreed.",
      "reports": "Here, Mondays at 9 AM"
    },
    "firstChat": "選んだリポジトリで、古いパッケージや脆弱性のあるパッケージを緊急度の高い順に一覧にします。あなたの同意後、Agent がグループごとに PR を 1 件作成します。",
    "example1": "セキュリティ情報 1 件：http-client 6.19 の深刻度が高い問題は 6.21 で修正済みです。",
    "example2": "4 件のマイナーアップグレードは、1 件の PR にまとめられます。",
    "skills": [
      "dependency-upgrade"
    ],
    "apps": [
      "github"
    ],
    "events": [],
    "times": [
      {
        "when": "毎週月曜の午前 9 時",
        "what": "新規セキュリティ情報とメジャーバージョン",
        "original": "Mondays at 9 AM New advisories and major versions"
      }
    ]
  },
  {
    "id": "unreviewed-work",
    "name": "未レビューの Agent の作業",
    "category": "コーディング",
    "face": "K2",
    "line": "Agent が完了した作業のうち、誰も確認していないものを毎日一覧にします。",
    "watches": "あなたの Orca ワークスペース",
    "does": "Agent の作業が完了したワークスペースのうち、誰もレビューしておらず、PR も作成されていない変更があるものを一覧にします。",
    "reports": "ここで、月曜から金曜の午前 9 時",
    "english": {
      "name": "Unreviewed agent work",
      "line": "A daily list of finished agent work nobody has looked at yet.",
      "watches": "Your Orca workspaces",
      "does": "Lists workspaces whose agent finished with changes nobody reviewed or opened a pull request for.",
      "reports": "Here, weekdays at 9 AM"
    },
    "firstChat": "Agent の作業が完了したワークスペースのうち、あなたがまだレビューも PR の作成もしていない変更があるものを一覧にします。Agent があなたの対応待ちのときは、Orca の既存の通知で分かります。ここでは完了した作業をまとめます。",
    "example1": "mobile-pairing は昨日完了。差分は 340 行で、PR はありません。",
    "example2": "今週はほかに 2 件が完了しました。",
    "skills": [],
    "apps": [],
    "events": [],
    "times": [
      {
        "when": "月曜から金曜の午前 9 時",
        "what": "レビュー待ちの完了済み作業",
        "original": "Weekdays at 9 AM Finished work waiting for review"
      }
    ]
  },
  {
    "id": "workspace-cleanup",
    "name": "ワークスペースの整理",
    "category": "コーディング",
    "face": "J1",
    "line": "作業が完了した、または放置されているワークスペースを探し、削除を提案します。",
    "watches": "あなたの Orca ワークスペースと関連する PR",
    "does": "完了済み、または放置されているワークスペースを、未コミットの変更とともに一覧にします。削除するのは、あなたが選んだものだけです。",
    "reports": "ここで、毎週金曜の午後 4 時",
    "english": {
      "name": "Workspace cleanup",
      "line": "Finds finished or abandoned workspaces and offers to remove them.",
      "watches": "Your Orca workspaces and their pull requests",
      "does": "Lists workspaces that are done or abandoned, with uncommitted changes; removes only the ones you pick.",
      "reports": "Here, Fridays at 4 PM"
    },
    "firstChat": "PR がマージされたか、2 週間変更されていないワークスペースを、未コミットの変更とともに一覧にします。削除するのは、あなたが選んだものだけです。",
    "example1": "6 件のワークスペースが完了。関連する PR は今週マージされました。",
    "example2": "2 件のフォルダーが 10 月 20 日から変更されていません。",
    "skills": [
      "workspace-hygiene"
    ],
    "apps": [
      "github"
    ],
    "events": [],
    "times": [
      {
        "when": "毎週金曜の午後 4 時",
        "what": "削除できるワークスペース",
        "original": "Fridays at 4 PM Workspaces ready to remove"
      }
    ]
  },
  {
    "id": "security-check",
    "name": "セキュリティチェック",
    "category": "コーディング",
    "face": "N1",
    "line": "マージ済みの変更に漏えいしたシークレットや危険なコードがないか調べます。",
    "watches": "選んだリポジトリでマージ済みの PR",
    "does": "シークレットの漏えい、インジェクション、認証の不備、安全でないデフォルト設定がないか調べます。",
    "reports": "ここで、毎週月曜の午前 9 時と PR のマージ時",
    "english": {
      "name": "Security check",
      "line": "Looks at merged changes for leaked secrets and risky code.",
      "watches": "Merged pull requests in the repos you pick",
      "does": "Checks them for leaked secrets, injection, missing auth and unsafe defaults.",
      "reports": "Here, Mondays at 9 AM and when a pull request merges"
    },
    "firstChat": "選んだリポジトリで先週マージされた PR をレビューし、再確認が必要な点をファイル名と行番号付きで一覧にします。",
    "example1": "#4133 は認証トークンを含むリクエストヘッダー全体をログに記録します。",
    "example2": "今週はほかにありません。",
    "skills": [
      "security-checklist"
    ],
    "apps": [
      "github"
    ],
    "events": [
      {
        "trigger": "PR がマージされたとき",
        "action": "変更を確認"
      }
    ],
    "times": [
      {
        "when": "毎週月曜の午前 9 時",
        "what": "先週マージされた変更",
        "original": "Mondays at 9 AM The week’s merged changes"
      }
    ]
  },
  {
    "id": "release",
    "name": "リリース準備",
    "category": "リリースと CI",
    "face": "D1",
    "line": "次のリリースを妨げている事項を追跡します。",
    "watches": "PR、チェック、ワークスペース",
    "does": "失敗しているチェック、レビュー待ちの PR、未解決のブロッカーを短い一覧にまとめます。",
    "reports": "ここで、月曜から金曜の朝",
    "english": {
      "name": "Release readiness",
      "line": "Tracks what’s blocking the next release.",
      "watches": "Pull requests, checks and workspaces",
      "does": "Keeps a short readiness list: failing checks, pull requests waiting for review, open blockers.",
      "reports": "Here, weekday mornings"
    },
    "firstChat": "失敗しているチェック、レビュー待ちの PR、未解決のブロッカーを短い一覧にまとめます。",
    "example1": "1.5 のリリースを妨げているチェックが 1 件。#4121 の型チェックです。",
    "example2": "レビューが必要な PR がまだ 2 件あります：#4108、#4130。",
    "skills": [
      "release-readiness"
    ],
    "apps": [
      "github"
    ],
    "events": [],
    "times": [
      {
        "when": "月曜から金曜の午前 9 時",
        "what": "リリース準備リスト",
        "original": "Weekdays at 9 AM Readiness list"
      }
    ]
  },
  {
    "id": "release-notes",
    "name": "リリースノート",
    "category": "リリースと CI",
    "face": "E1",
    "line": "マージされた PR をもとに、次のリリースノートを下書きします。",
    "watches": "前回のリリース以降にマージされた PR",
    "does": "ユーザー向けのリリースノートを新機能、修正、変更の 3 項目に分けて下書きします。",
    "reports": "ここで、依頼したとき",
    "english": {
      "name": "Release notes",
      "line": "Drafts the next release’s notes from merged pull requests.",
      "watches": "Pull requests merged since the last release",
      "does": "Drafts release notes for users in three groups: new, fixed, changed.",
      "reports": "Here, when you ask"
    },
    "firstChat": "前回のリリースタグを探し、新機能、修正、変更の 3 項目に分けて下書きします。ここで編集できます。",
    "example1": "1.5 の下書き：新機能 4 件、修正 9 件、変更 2 件。",
    "example2": "主な変更：ボット間でスキルを共有できるようになりました。",
    "skills": [
      "release-notes-style"
    ],
    "apps": [
      "github"
    ],
    "events": [],
    "times": []
  },
  {
    "id": "ci-failures",
    "name": "CI の失敗",
    "category": "リリースと CI",
    "face": "G1",
    "line": "チェックが失敗した理由を説明し、結果が不安定なチェックを一覧にします。",
    "watches": "選んだリポジトリでのチェックの実行結果",
    "does": "結果が不安定なチェックと実際の障害を区別し、各失敗の理由を説明して、不安定なチェックを一覧にします。",
    "reports": "ここで、毎週月曜の午前 9 時とチェックの失敗時",
    "english": {
      "name": "CI failures",
      "line": "Explains failed checks and keeps a list of flaky ones.",
      "watches": "Check runs in the repos you pick",
      "does": "Tells flaky checks from real failures, explains each failure, and keeps a list of flaky checks.",
      "reports": "Here, Mondays at 9 AM and when a check fails"
    },
    "firstChat": "過去 2 週間のチェック結果を確認し、不安定なチェックを一覧にします。あなたのオープンな PR で失敗したチェックについて、それぞれ原因を説明します。修正を始めるのは、あなたが同意した場合だけです。",
    "example1": "#4130 の型チェック：エクスポート名の変更が 2 か所の呼び出しに反映されていません。1 コミットで修正できます。",
    "example2": "今週最も不安定だったのは terminal-resize テストで、30 回中 4 回失敗しました。",
    "needsSetup": "GitHub ではまだ失敗をブランチ別に絞り込めません。そのためボットはリポジトリ内の失敗をすべて確認し、無関係なものを除外します。失敗 1 件につき 1 ターンを使います。",
    "skills": [
      "ci-failure-triage"
    ],
    "apps": [
      "github"
    ],
    "events": [
      {
        "trigger": "チェックが失敗したとき",
        "action": "不安定な結果か実際の障害かを報告"
      }
    ],
    "times": [
      {
        "when": "毎週月曜の午前 9 時",
        "what": "結果が不安定なチェック",
        "original": "Mondays at 9 AM Flaky checks"
      }
    ]
  },
  {
    "id": "deploy-watch",
    "name": "デプロイ監視",
    "category": "リリースと CI",
    "face": "I1",
    "line": "デプロイごとに変更点を投稿し、失敗したデプロイを知らせます。",
    "watches": "デプロイツールからの呼び出し",
    "does": "デプロイに含まれる PR から変更点をまとめ、失敗したデプロイを知らせます。",
    "reports": "ここで、デプロイのたびに",
    "english": {
      "name": "Deploy watch",
      "line": "Posts what changed in each deploy and flags failed ones.",
      "watches": "Calls from your deploy tool",
      "does": "Summarizes each deploy from the pull requests it shipped, and flags failed ones.",
      "reports": "Here, after each deploy"
    },
    "firstChat": "デプロイツールから呼び出す自動化のアドレスを渡します。その後、各デプロイに含まれる PR から概要をまとめます。",
    "example1": "14:02 の本番デプロイ：PR 5 件。リレーの再試行の修正を含みます。",
    "example2": "ステージングへのデプロイがマイグレーションで失敗。列がすでに存在します。",
    "needsSetup": "デプロイツール用のコネクターはありません。自動化のアドレスをデプロイツールに手動で追加します。",
    "skills": [],
    "apps": [
      "github"
    ],
    "events": [
      {
        "trigger": "デプロイツールから呼び出されたとき",
        "action": "デプロイの概要をまとめる"
      }
    ],
    "times": []
  },
  {
    "id": "support",
    "name": "サポートの振り分け",
    "category": "サポートとトリアージ",
    "face": "A1",
    "line": "誰も回答していない質問を一覧にします。",
    "watches": "選んだ Slack チャンネル",
    "does": "未回答の質問をリンク付きで一覧にし、すでに Linear の Issue があるものを示します。",
    "reports": "ここで、月曜から金曜の 2 時間おきに",
    "english": {
      "name": "Support triage",
      "line": "Keeps a list of questions nobody has answered.",
      "watches": "Slack channels you pick",
      "does": "Lists unanswered questions with links, and notes which already have a Linear issue.",
      "reports": "Here, every 2 hours on weekdays"
    },
    "firstChat": "選んだ Slack チャンネルの未回答の質問をリンク付きで一覧にし、すでに Issue があるものを示します。",
    "example1": "午前 11 時以降、#help に新規質問が 3 件。最も古いのは 2 時間前の「SSH のリモート接続が頻繁に切れる」です。",
    "example2": "「ボットをエクスポートできますか？」にはすでに SUP-212 があります。",
    "skills": [
      "issue-triage"
    ],
    "apps": [
      "slack",
      "linear"
    ],
    "events": [],
    "times": [
      {
        "when": "月曜から金曜の午前 9 時から午後 5 時まで、2 時間おき",
        "what": "未回答の質問",
        "original": "Weekdays, every 2 hours from 9 AM to 5 PM Unanswered questions"
      }
    ]
  },
  {
    "id": "feedback",
    "name": "フィードバックのまとめ",
    "category": "サポートとトリアージ",
    "face": "F1",
    "line": "フィードバックを毎週テーマ別にまとめます。",
    "watches": "Slack のフィードバック用チャンネル",
    "does": "フィードバックを引用と件数付きでテーマ別にまとめ、既存の Linear の Issue にリンクします。",
    "reports": "ここで、毎週月曜の午前 9 時",
    "english": {
      "name": "Feedback digest",
      "line": "Turns feedback into a weekly list of themes.",
      "watches": "Slack feedback channels",
      "does": "Groups feedback into themes with quotes and counts, and links existing Linear issues.",
      "reports": "Here, Mondays at 9 AM"
    },
    "firstChat": "選んだチャンネルの過去 1 か月のフィードバックをテーマごとにまとめ、件数と引用を添えます。",
    "example1": "最多テーマ：Windows のターミナルへの貼り付け。7 人、関連 Issue は ORC-640。",
    "example2": "今週は新たに 3 人がボットのエクスポートを希望しました。",
    "skills": [
      "feedback-themes"
    ],
    "apps": [
      "slack",
      "linear"
    ],
    "events": [],
    "times": [
      {
        "when": "毎週月曜の午前 9 時",
        "what": "今週のテーマ",
        "original": "Mondays at 9 AM Themes of the week"
      }
    ]
  },
  {
    "id": "bug-intake",
    "name": "バグ報告の受付",
    "category": "サポートとトリアージ",
    "face": "Q1",
    "line": "Slack のバグ報告を、再現手順付きで追跡できる Issue にまとめます。",
    "watches": "バグ報告用の Slack チャンネル",
    "does": "バグ報告ごとに再現手順付きの Linear Issue を下書きし、あなたの承認後に登録します。",
    "reports": "ここで、バグ報告があったとき",
    "english": {
      "name": "Bug report intake",
      "line": "Turns bug reports in Slack into tracked issues with repro steps.",
      "watches": "The Slack channel where bugs are reported",
      "does": "Drafts a Linear issue with repro steps for each bug report; files it once approved.",
      "reports": "Here, when a bug is reported"
    },
    "firstChat": "選んだチャンネルを読み、新規バグ報告ごとに Issue の下書きを作成します。Issue の登録は、あなたが承認した後だけです。",
    "example1": "下書き：「macOS 27 でスリープ復帰後にターミナルがフリーズする」。スレッドの再現手順を記載済み。",
    "example2": "ORC-702 と重複している可能性があります。",
    "skills": [
      "issue-triage"
    ],
    "apps": [
      "slack",
      "linear"
    ],
    "events": [
      {
        "trigger": "バグ報告用チャンネルに投稿があったとき",
        "action": "Issue を下書き"
      }
    ],
    "times": []
  },
  {
    "id": "issue-triage",
    "name": "GitHub Issue の振り分け",
    "category": "サポートとトリアージ",
    "face": "R3",
    "line": "新規 Issue にラベルを付け、重複を探し、不足している情報を尋ねます。",
    "watches": "選んだリポジトリの新規 Issue",
    "does": "新規 Issue ごとにラベルや重複候補を提案し、不足している情報を一覧にします。",
    "reports": "ここで、Issue が作成されたとき",
    "english": {
      "name": "GitHub issue triage",
      "line": "Labels new issues, finds duplicates and asks for missing details.",
      "watches": "New issues in the repos you pick",
      "does": "Proposes labels and duplicates, and lists missing details, for each new issue.",
      "reports": "Here, when an issue is opened"
    },
    "firstChat": "選んだリポジトリで過去 1 週間に追加された Issue を確認し、ラベルと重複候補をここに提案します。",
    "example1": "#2210：bug、windows。#2188 と重複。",
    "example2": "#2214 にバージョンと再現手順がありません。報告者に尋ねますか？",
    "skills": [
      "issue-triage"
    ],
    "apps": [
      "github"
    ],
    "events": [
      {
        "trigger": "Issue が作成されたとき",
        "action": "ラベルと重複候補を提案"
      }
    ],
    "times": []
  },
  {
    "id": "briefing",
    "name": "プロジェクト週報",
    "category": "計画とドキュメント",
    "face": "G1",
    "line": "選んだプロジェクトの週報を作成します。",
    "watches": "Linear のプロジェクトと GitHub のリポジトリ",
    "does": "変更点、進行を妨げている問題、判断が必要な事項をまとめます。",
    "reports": "ここで、毎週金曜の午後 3 時",
    "english": {
      "name": "Project briefing",
      "line": "A weekly brief on the projects you pick.",
      "watches": "Linear projects and GitHub repos",
      "does": "Writes what changed, what’s blocked and what needs a decision.",
      "reports": "Here, Fridays at 3 PM"
    },
    "firstChat": "選んだプロジェクトについて、変更点、進行を妨げている問題、判断が必要な事項をまとめます。",
    "example1": "Mobile v2：Issue 6 件をクローズ、2 件はデザイン待ち。",
    "example2": "判断が必要：ORC-902、プッシュ通知の許可を求める文言。",
    "skills": [
      "status-brief"
    ],
    "apps": [
      "github",
      "linear"
    ],
    "events": [],
    "times": [
      {
        "when": "毎週金曜の午後 3 時",
        "what": "週報",
        "original": "Fridays at 3 PM The brief"
      }
    ]
  },
  {
    "id": "docs-upkeep",
    "name": "ドキュメントの更新",
    "category": "計画とドキュメント",
    "face": "L2",
    "line": "マージ後のコードと一致しなくなったドキュメントを知らせます。",
    "watches": "選んだリポジトリのマージ済み PR とドキュメント",
    "does": "マージ後のコードと一致しなくなったドキュメントのページを、該当行とともに一覧にします。",
    "reports": "ここで、毎週水曜の午前 10 時",
    "english": {
      "name": "Docs upkeep",
      "line": "Flags docs that no longer match merged code.",
      "watches": "Merged pull requests and the docs in the repos you pick",
      "does": "Lists docs pages that no longer match what merged, with the line that is now wrong.",
      "reports": "Here, Wednesdays at 10 AM"
    },
    "firstChat": "先週マージされた PR を読み、記載が実態と合わなくなったドキュメントのページを一覧にします。",
    "example1": "docs/remote.md には SSH の再起動が必要とありますが、#4108 で不要になりました。",
    "example2": "ほかに 1 ページで古い設定名が使われています。",
    "skills": [],
    "apps": [
      "github"
    ],
    "events": [],
    "times": [
      {
        "when": "毎週水曜の午前 10 時",
        "what": "更新が必要なドキュメント",
        "original": "Wednesdays at 10 AM Docs to update"
      }
    ]
  },
  {
    "id": "spec-drafts",
    "name": "仕様書の下書き",
    "category": "計画とドキュメント",
    "face": "T1",
    "line": "議論の内容を、共有できる短い仕様書にまとめます。",
    "watches": "渡した Slack のスレッドとドキュメント",
    "does": "課題、決定事項、対象範囲、未解決の疑問点を 1 ページの仕様書にまとめます。",
    "reports": "ここで、依頼したとき",
    "english": {
      "name": "Spec drafting",
      "line": "Turns a discussion into a short spec you can share.",
      "watches": "Slack threads and docs you hand it",
      "does": "Drafts a one-page spec: problem, decision, scope, open questions.",
      "reports": "Here, when you ask"
    },
    "firstChat": "Slack のスレッドやドキュメントを渡してください。1 ページの仕様書を下書きし、未解決の点を尋ねます。",
    "example1": "下書き：「ボットの共有 v2」。決定事項 3 件、未解決の疑問点 2 件。",
    "example2": "ドキュメントとしてあなたの Drive に保存しました。",
    "skills": [
      "spec-format"
    ],
    "apps": [
      "slack",
      "google"
    ],
    "events": [],
    "times": []
  },
  {
    "id": "backlog-cleanup",
    "name": "バックログの整理",
    "category": "計画とドキュメント",
    "face": "P3",
    "line": "更新されていない Issue、重複、担当者のいない Issue を探します。",
    "watches": "選んだチームの Linear の Issue",
    "does": "更新されていない Issue、重複の可能性がある Issue、担当者のいない Issue を一覧にします。",
    "reports": "ここで、毎月 1 日",
    "english": {
      "name": "Backlog cleanup",
      "line": "Finds stale, duplicate and unowned issues.",
      "watches": "Linear issues for the team you pick",
      "does": "Lists stale issues, likely duplicates and issues with no owner.",
      "reports": "Here, on the 1st of each month"
    },
    "firstChat": "選んだチームから、60 日間更新のない Issue、重複の可能性がある Issue、担当者のいない Issue を一覧にします。",
    "example1": "8 月から更新されていない Issue が 14 件あります。",
    "example2": "ORC-511 と ORC-688 は同じバグと思われます。",
    "skills": [
      "issue-triage"
    ],
    "apps": [
      "linear"
    ],
    "events": [],
    "times": [
      {
        "when": "毎月 1 日の午前 9 時",
        "what": "整理対象の一覧",
        "original": "1st of each month at 9 AM Cleanup list"
      }
    ]
  },
  {
    "id": "incident-notes",
    "name": "インシデント記録",
    "category": "運用",
    "face": "H2",
    "line": "インシデント用のチャンネルで経過を記録し、報告書を下書きします。",
    "watches": "選んだインシデント用のチャンネルとそのスレッド",
    "does": "時刻付きで経過を記録し、個人の責任を追及しない報告書を下書きします。",
    "reports": "ここで、インシデントの発生中と収束後に",
    "english": {
      "name": "Incident notes",
      "line": "Keeps a timeline in an incident channel and drafts the write-up.",
      "watches": "The incident channel you pick, and its threads",
      "does": "Keeps a timestamped timeline, then drafts a blameless write-up.",
      "reports": "Here, during and after an incident"
    },
    "firstChat": "選んだインシデント用のチャンネルとそのスレッドを追い、時刻付きで経過を記録します。収束後に、個人の責任を追及しない報告書を下書きします。",
    "example1": "14:02 アラート発生、14:09 ロールバック開始、14:21 エラーが通常の水準に。",
    "example2": "報告書の下書きができました。",
    "skills": [
      "incident-timeline"
    ],
    "apps": [
      "slack"
    ],
    "events": [
      {
        "trigger": "インシデント用のチャンネルに投稿があったとき",
        "action": "経過の記録に追加"
      }
    ],
    "times": []
  },
  {
    "id": "oncall-handoff",
    "name": "オンコールの引き継ぎ",
    "category": "運用",
    "face": "B1",
    "line": "アラート、インシデント、未完了のフォローアップを毎週まとめます。",
    "watches": "アラート用チャンネルとインシデントの Issue",
    "does": "今週のアラートとインシデントをまとめ、未完了のフォローアップを一覧にします。",
    "reports": "ここで、毎週金曜の午後 4 時",
    "english": {
      "name": "On-call handoff",
      "line": "A weekly summary of alerts, incidents and open follow-ups.",
      "watches": "Your alert channel and incident issues",
      "does": "Summarizes the week’s alerts and incidents, and lists open follow-ups.",
      "reports": "Here, Fridays at 4 PM"
    },
    "firstChat": "アラート用チャンネルと過去 1 週間のインシデントの Issue を読み、引き継ぎ資料を作成します。",
    "example1": "アラート 12 件、インシデント 2 件。cell-3 のディスクアラートは 5 回発生しました。",
    "example2": "未完了のフォローアップが 3 件あります。",
    "needsSetup": "オンコール呼び出しツール用のコネクターはありません。Slack に投稿されたアラートだけを読みます。",
    "skills": [
      "incident-timeline"
    ],
    "apps": [
      "slack",
      "linear"
    ],
    "events": [],
    "times": [
      {
        "when": "毎週金曜の午後 4 時",
        "what": "引き継ぎ",
        "original": "Fridays at 4 PM Handoff"
      }
    ]
  },
  {
    "id": "followup",
    "name": "未返信の確認",
    "category": "パーソナルアシスタント",
    "face": "E1",
    "line": "まだ返信していない内容を知らせます。",
    "watches": "Slack のスレッドと Linear のコメント",
    "does": "あなた宛ての未回答の質問と、対応すると伝えた事項を探します。",
    "reports": "ここで、毎日午後 4 時",
    "english": {
      "name": "Replies you owe",
      "line": "Reminds you of replies you still owe.",
      "watches": "Slack threads and Linear comments",
      "does": "Finds questions to you with no reply, and things you said you’d do.",
      "reports": "Here, daily at 4 PM"
    },
    "firstChat": "Slack のスレッドや Issue のコメントから、あなた宛ての未回答の質問と、あなたが対応すると伝えた事項を探します。",
    "example1": "2 日前に #design でチームメンバーに「明日確認します」と伝えています。",
    "example2": "昨日から ORC-881 にあなた宛ての質問があります。",
    "skills": [],
    "apps": [
      "slack",
      "linear"
    ],
    "events": [],
    "times": [
      {
        "when": "毎日午後 4 時",
        "what": "未対応の項目",
        "original": "Daily at 4 PM What you still owe"
      }
    ]
  },
  {
    "id": "standup",
    "name": "スタンドアップのメモ",
    "category": "パーソナルアシスタント",
    "face": "O1",
    "line": "あなたと Agent が昨日行った作業と、今後の予定をまとめます。",
    "watches": "あなたのワークスペース、PR、Issue",
    "does": "昨日の作業と今日の予定をまとめます。",
    "reports": "ここで、月曜から金曜の午前 9 時",
    "english": {
      "name": "Daily standup notes",
      "line": "What you and your agents did yesterday, and what’s next.",
      "watches": "Your workspaces, pull requests and issues",
      "does": "Writes yesterday’s notes and today’s plan.",
      "reports": "Here, weekdays at 9 AM"
    },
    "firstChat": "ワークスペース、マージ済みの PR、ステータスが変わった Issue から昨日のメモを作成します。チームが普段確認する場所にコピーできます。",
    "example1": "昨日：リレーの再試行に関する #4121 をマージ。Agent が 2 件のワークスペースで作業を完了。",
    "example2": "今日：ORC-702 に対応し、#4130 をレビュー。",
    "skills": [
      "status-brief"
    ],
    "apps": [
      "github",
      "linear"
    ],
    "events": [],
    "times": [
      {
        "when": "月曜から金曜の午前 9 時",
        "what": "スタンドアップのメモ",
        "original": "Weekdays at 9 AM Standup notes"
      }
    ]
  },
  {
    "id": "email-digest",
    "name": "メールのまとめ",
    "category": "パーソナルアシスタント",
    "face": "I1",
    "line": "返信が必要なメールを 1 日 2 回まとめます。",
    "watches": "あなたの受信トレイ",
    "does": "あなたの返信が必要なメールを受信日時の降順で一覧にします。メールは一切送信しません。",
    "reports": "ここで、月曜から金曜の午前 9 時と午後 2 時",
    "english": {
      "name": "Email digest",
      "line": "Twice a day, the emails that need a reply from you.",
      "watches": "Your inbox",
      "does": "Lists emails that need a reply from you, newest first. Never sends email.",
      "reports": "Here, weekdays at 9 AM and 2 PM"
    },
    "firstChat": "今日受信したメールのうち、あなたの返信が必要なものを受信日時の降順で一覧にします。メールは一切送信しません。",
    "example1": "返信が必要なメールは 2 通。セキュリティレビューの日程と請求書に関する質問です。",
    "example2": "ニュースレター 14 通を除外しました。",
    "skills": [],
    "apps": [
      "google"
    ],
    "events": [],
    "times": [
      {
        "when": "月曜から金曜の午前 9 時",
        "what": "あなたの返信が必要なメール",
        "original": "Weekdays at 9 AM Emails that need you"
      },
      {
        "when": "月曜から金曜の午後 2 時",
        "what": "あなたの返信が必要なメール",
        "original": "Weekdays at 2 PM Emails that need you"
      }
    ]
  },
  {
    "id": "meeting-prep",
    "name": "会議の準備",
    "category": "パーソナルアシスタント",
    "face": "S2",
    "line": "会議の前に、関連する Issue、PR、ドキュメントをまとめます。",
    "watches": "あなたのカレンダー",
    "does": "会議の前に、関連する Issue、PR、ドキュメントを一覧にします。",
    "reports": "ここで、各会議の前に",
    "english": {
      "name": "Meeting prep",
      "line": "Before each meeting, the issues, pull requests and docs it’s about.",
      "watches": "Your calendar",
      "does": "Before each meeting, lists the issues, pull requests and docs it is about.",
      "reports": "Here, before each meeting"
    },
    "firstChat": "今日のカレンダーを確認し、会議ごとに短い準備メモを書きます。",
    "example1": "11 時の Mobile の定例：ORC-902 は判断が必要で、#4130 はあなたの対応待ちです。",
    "example2": "ドキュメント：「プッシュ通知の許可を求める文言」。",
    "skills": [],
    "apps": [
      "google",
      "github",
      "linear"
    ],
    "events": [
      {
        "trigger": "会議の 15 分前",
        "action": "準備メモ"
      }
    ],
    "times": []
  }
];
