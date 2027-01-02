# Herdr Pod 0.1.16

[English](README.md) ・ **日本語**

**0.1.16 の変更** · 許可や質問に答えるまで AI が待つようになり、作業の途中で書いた説明も会話に残ります。使用上限で止まった会話は、解除後に自動で続きます。 [更新方法](#0116-への更新)

**Windows版 [Herdr Desktop](https://github.com/herdrdev/herdr-app) で、役割の違うAIボットを同じ会話に招き、仕事を分担できる非公式modです。**

それぞれのボットが専用のホームと記憶を持ち、必要なときにチームを組む。Herdr Podは、[Orca Bots](https://github.com/stablyai/orca) の**発想や仕組みをHerdr上でできる限り忠実に再現すること**を目指しています。画面や操作感から、記憶の残し方、ボット同士の連絡、Workerへの仕事の引き継ぎまで、Orca Botsをお手本にしています。

シャチの群れを表す「Pod」という名前にも、Orca Botsへの敬意を込めました。設計やコード、ボットたちの表情まで公開してくださったOrcaの開発チームに感謝します。

[紹介ページ](https://microtaro.github.io/herdr-pod/ja.html) ・ [更新履歴](https://microtaro.github.io/herdr-pod/ja.html#changes) ・ [メモリ使用量と応答時間](https://microtaro.github.io/herdr-pod/ja.html#performance) ・ [ボット設定](site/images/faces.png) ・ [担当別の依頼](site/images/assign.png) ・ [仕事の詳細](site/images/task.png)

![タイマーの設計について4人のボットが相談し、右欄に仕事の一覧が表示された画面](site/images/group.png)

Windows版Herdrで Herdr Pod 0.1.0 を撮影しました。会話と仕事は架空の例です。

## できること

- **一人ずつに相談する**　ボットごとに役割、AI、記憶、スキルを設定し、いつものホームと個別の会話を使い分けます。
- **チームで話す**　グループで全員に聞いたり、名前で指名したりできます。ボット同士も質問を送り、返答を待って作業を引き継げます。
- **仕事を分ける**　ボットにGitリポジトリを関連付けると、仕事ごとにWorkerを起動できます。Workerは専用のブランチと作業フォルダーを使います。実行順、承認待ち、定期実行も設定できます。

画面は Windows の Herdr に表示し、Rust と `hc` で会話や Worker を動かします。複数のホストを同じ左欄に並べ、GitHub の Issue や PR をボットに渡せます。

## Orca Bots との違いと更新履歴

**外部連携は一部のみ対応しています。** GitHub は実行先の `gh` を使います。Orca Cloud のアカウント共有、招待、GitHub App の即時配信、Slack・Linear・Discord・Google などの専用連携は未対応です。登録した実行先をまたいでグループを作り、Worker に依頼できます。

| Herdr Pod | 参照した Orca と公開日（日本時間） | 取り込んだところ |
| --- | --- | --- |
| [0.1.16](https://github.com/microtaro/herdr-pod/compare/v0.1.15...v0.1.16) · 2027-01-02 | [1.4.329](https://github.com/stablyai/orca/tree/v1.4.329) · 2026-12-31 | 許可・質問・計画の承認を、答えるまで待つ動作。作業中の説明、失敗の通知、使用上限の解除後の自動再開。Codex の計画の本文、目標の続き、返事を待たない質問、MCP の許可と入力欄、Antigravity の質問。端末だけが終了した会話の復旧。 |
| [0.1.15](https://github.com/microtaro/herdr-pod/compare/v0.1.14...v0.1.15) · 2027-01-02 | [1.4.329](https://github.com/stablyai/orca/tree/v1.4.329) · 2026-12-31 | 裏の仕事を終えた Claude の続きの返答、その途中での中断、巻き戻し、計画モードの切替、グループと Worker での受け取りを修正。グループの裏の仕事が求めた許可は、確認画面を出さずに拒否します。 |
| [0.1.14](https://github.com/microtaro/herdr-pod/compare/v0.1.13...v0.1.14) · 2027-01-02 | [1.4.329](https://github.com/stablyai/orca/tree/v1.4.329) · 2026-12-31 | 会話履歴の検索、作業場所の切替と整理、Worker の委任と復旧のガイド。本文検索はホストごとに有効化し、整理は1件ずつ確認します。 |
| [0.1.13](https://github.com/microtaro/herdr-pod/compare/v0.1.12...v0.1.13) · 2027-01-01 | [1.4.329](https://github.com/stablyai/orca/tree/v1.4.329) · 2026-12-31 | スキルの選択と再検出、Bot と Worker の操作ガイド、個別会話の成果物、別ホストへの委任と状況確認、作業場所と計画の CLI。成果物は静的な HTML の一部を表示します。 |
| [0.1.12](https://github.com/microtaro/herdr-pod/compare/v0.1.11...v0.1.12) · 2027-01-01 | [1.4.329](https://github.com/stablyai/orca/tree/v1.4.329) · 2026-12-31 | 画像とファイルの貼り付け、別ホストの個別会話への転送、@ 指名、応答の中断、Git 作業ファイルの復元、Windows のフォルダー複数選択、グループの追加回答、Worker の作業先指定と追答、応答中の権限変更。 |
| [0.1.11](https://github.com/microtaro/herdr-pod/compare/v0.1.10...v0.1.11) · 2027-01-01 | [1.4.329](https://github.com/stablyai/orca/tree/v1.4.329) · 2026-12-31 | [分岐時のAgent確認](https://github.com/stablyai/orca/blob/v1.4.329/src/renderer/src/components/native-chat/composer/pickers/use-native-chat-side-chat-command.ts)を反映。別のAgentへ切り替える途中では質問付きの分岐を保留します。Bot作成時は、提案された設定、手動で選んだ設定、接続先の既定を区別します。 ホームのモデルと推論量をグループにも反映。ボットの一時停止で実行中の応答を停止。記憶整理の文字数を会話間で再配分し、折りたたみ時は要確認の次に固定順を優先。 コードや URL 内の記述をグループの宛先から除外し、Worker の報告を元の依頼に紐づけます。 |
| [0.1.11](https://github.com/microtaro/herdr-pod/compare/v0.1.10...v0.1.11) · 2027-01-01 | [1.4.326](https://github.com/stablyai/orca/tree/v1.4.326) · 2026-12-29 | 登録済みホスト間で、[個別の依頼と返信](https://github.com/stablyai/orca/blob/v1.4.326/src/main/runtime/rpc/methods/orchestration/federation/peer-mail-methods.ts)を受領記録で照合します。[プロジェクトの共有](https://github.com/stablyai/orca/blob/v1.4.326/src/main/runtime/repositories/runtime-project-host-setup-controller.ts)は環境変数の宣言に限ります。値と権限は各ホストで設定します。 |
| [0.1.10](https://github.com/microtaro/herdr-pod/compare/v0.1.9...v0.1.10) · 2026-12-31 | Windows 実機 1.4.327、ソース [1.4.326](https://github.com/stablyai/orca/tree/v1.4.326)（12月29日公開） | 発言にマウスを重ねてコピーや返信ができます。個別の会話では、ボットの返答から分岐したり、自分の発言まで巻き戻したりできます。 ホームで選んだモデルと推論レベルをボットの設定に反映します。プロジェクトの会話での変更はその会話だけに適用します。 会話開始時に SOUL.md と MEMORY.md を渡し、以降は変更を伝えます。 WSL の通信改善は Pod 独自です。 |
| [0.1.9](https://github.com/microtaro/herdr-pod/compare/v0.1.8...v0.1.9)　2026-12-30 | [1.4.326](https://github.com/stablyai/orca/releases/tag/v1.4.326)　2026-12-29 | [プロジェクト](https://github.com/stablyai/orca/blob/v1.4.326/src/main/bots/workspaces/bot-project-session-context.ts)の作業先と Worker の権限を確認し、複数のリポジトリをまとめて扱えます。[会話の開始時に渡す情報](https://github.com/stablyai/orca/blob/v1.4.326/src/main/bots/turns/bot-preamble.ts)、[ターンごとの差分](https://github.com/stablyai/orca/blob/v1.4.326/src/main/bots/turns/bot-turn-context.ts)、[記憶の整理](https://github.com/stablyai/orca/blob/v1.4.326/src/main/bots/soul-memory/bot-memory-tidy-up.ts)を見直しました。Pod 独自の LAN では、相手ごとのボット共有、指名通知と依頼ごとの承認を追加しました。 |
| [0.1.8](https://github.com/microtaro/herdr-pod/compare/v0.1.7...v0.1.8)　2026-12-30 | Pod 独自の修正（Orca 1.4.326 を継続参照） | Windows 単独版で、Pod の初期化時に同梱の実行ファイルの場所を取得するようにしました。0.1.7 のショートカットとデータ形式は変わりません。 |
| [0.1.7](https://github.com/microtaro/herdr-pod/compare/v0.1.6...v0.1.7)　2026-12-29 | [1.4.326](https://github.com/stablyai/orca/releases/tag/v1.4.326)　2026-12-29 | [Agent 設定](https://github.com/stablyai/orca/blob/v1.4.326/src/renderer/src/components/bots/settings-view/use-bot-agent-setup.ts)、[チャットの文字と幅](https://github.com/stablyai/orca/blob/v1.4.326/src/shared/native-chat/settings/native-chat-appearance-settings.ts)、[スヌーズ](https://github.com/stablyai/orca/blob/v1.4.326/src/shared/bots/items/bot-item-snooze.ts)、Worker の質問と承認待ちの表示を調整。下書きでは添付と今回だけの宛先を復元。Pod 独自の機能として、本人が送信内容を確認する LAN の依頼を追加しました。 |
| [0.1.6](https://github.com/microtaro/herdr-pod/compare/v0.1.5...v0.1.6)　2026-12-29 | [1.4.326](https://github.com/stablyai/orca/releases/tag/v1.4.326)　2026-12-29 | [サーバーの追加](https://github.com/stablyai/orca/blob/v1.4.326/src/renderer/src/components/settings/runtime-environments/runtime-add-server-menu.tsx)、[別ホストのメンバー](https://github.com/stablyai/orca/blob/v1.4.326/src/main/bots/groups/bot-group-remote.ts)、[Worker の状態](https://github.com/stablyai/orca/blob/v1.4.326/src/main/runtime/orchestration/federation/remote-owned/remote-owned-reads.ts)。[1.4.324 以降](https://github.com/stablyai/orca/compare/v1.4.324...v1.4.326)の質問とコード作業の既定、未回答の質問、履歴の送信範囲、連携先の有効化、オートメーション再実行の重複防止にも追従。日本語の直後に空白なしで指名できます。仕事への回答に元の質問が付き、同じホストの親から Worker へ最初の回答を残して訂正を送れます。接続には hc を使います。 |
| [0.1.5](https://github.com/microtaro/herdr-pod/compare/v0.1.4...v0.1.5)　2026-12-29 | [1.4.324](https://github.com/stablyai/orca/releases/tag/v1.4.324)　2026-12-27 | [新規ボット](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/bots/create/NewBotDialog.tsx)で Agent、モデル、[推論レベル](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/agent/AgentLaunchEffortColumn.tsx)、[権限](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/agent/AgentLaunchSetupFooter.tsx)をまとめて選べます。グループでは[宛先がない投稿](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/bots/groups/BotGroupUnaskedLine.tsx)に案内を表示し、1体を指名するとそのメンバーの設定を変更できます。ボットや[フォルダー](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/bots/folders/BotFolderIconPopover.tsx)の画像を選んでも入力中の名前が残ります。別ホストで依頼を拒否された場合は、その理由を表示します。 |
| [0.1.4](https://github.com/microtaro/herdr-pod/compare/v0.1.3...v0.1.4)　2026-12-28 | [1.4.324](https://github.com/stablyai/orca/releases/tag/v1.4.324)　2026-12-27 | Orca の[設定の分類](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/settings/navigation/settings-pages.ts)、[アカウントと実行先](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/settings/bots/BotSettingsGroups.tsx)、[ボット別の連携一覧](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/settings/bots/BotConnectorsSection.tsx)、[検索と追加](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/bots/connectors/AddConnectorDialog.tsx)を参考にしました。Pod では [Mods 設定](#mods-設定) で表示と実行を別々に切り替えられます。標準の GitHub に加えて[別の Herdr mod から連携を登録](#ボットごとの連携)できます。 |
| [0.1.3](https://github.com/microtaro/herdr-pod/compare/v0.1.2...v0.1.3)　2026-12-28 | [1.4.324](https://github.com/stablyai/orca/releases/tag/v1.4.324)　2026-12-27 | [オートメーションの表示切替](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/settings/appearance/AppearanceSidebarAdvancedSettings.tsx#L84-L98)を反映。GitHub も個別に表示を変更できます。任意の [Bots Compact](#左欄の行間を詰める任意) では、Spaces・Agents・Bots の行の高さをまとめて調整できます。プロジェクト名の隣に Git のコミット数の差を表示します。 |
| [0.1.2](https://github.com/microtaro/herdr-pod/compare/v0.1.1...v0.1.2)　2026-12-28 | [1.4.324](https://github.com/stablyai/orca/releases/tag/v1.4.324)　2026-12-27 | 作成・編集時に[ボットの絵を選ぶ](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/bots/avatars/BotPicturePicker.tsx)操作を改善。初回の会話前から[実行先のモデル一覧を取得](https://github.com/stablyai/orca/blob/v1.4.324/src/main/runtime/agent-session/model-catalog/structured-agent-model-catalog-discovery.ts)して選択可能に |
| [0.1.1](https://github.com/microtaro/herdr-pod/compare/v0.1.0...v0.1.1)　2026-12-28 | [1.4.324](https://github.com/stablyai/orca/releases/tag/v1.4.324)　2026-12-27 | [GitHub の仕事を新しい会話に渡す](https://github.com/stablyai/orca/blob/v1.4.324/src/shared/bots/bot-task-handoff.ts)、[最後に開いた仕事を復元する](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/bots/items/bot-item-cold-restore.ts)、[日付付きの記憶を編集する前に元の行を照合する](https://github.com/stablyai/orca/blob/v1.4.324/src/main/runtime/rpc/methods/bots/soul-memory/bots-memory.ts#L104-L115) |
| 0.1.1　2026-12-28 | [1.4.323](https://github.com/stablyai/orca/releases/tag/v1.4.323)　2026-12-26 から 1.4.324 | [複数ホストのボット一覧](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/lib/bot-host-listing.ts)、[GitHub の接続先と既定ボット](https://github.com/stablyai/orca/blob/v1.4.324/src/main/runtime/rpc/methods/bots/connectors/bots-github.ts)、コメントの受付と返信、イベントの一部 |
| [0.1.0](https://github.com/microtaro/herdr-pod/tree/v0.1.0)　2026-12-28 | [2026-12-25 のソース](https://github.com/stablyai/orca/tree/60ac12c0b0e40c0b127aac61536b5382fc04daa7) と [1.4.323](https://github.com/stablyai/orca/tree/v1.4.323)　2026-12-26 | 専用ホーム、記憶、グループ、ボット同士の連絡、仕事と Worker、オートメーション。ホーム変更時の引き継ぎ、Worker を人が閉じたときの扱い、承認直後の再起動なども反映 |

今後も Orca Bots の更新を定期的に確認し、取り込んだ範囲と違いをこの履歴に追記する予定です。参照版は全機能の互換性を保証するものではありません。

## 導入

WindowsにHerdr Desktopを用意し、**Settings → Machines → This computer** で実行先を選び、Herdrを再起動します。初回は標準の画面が開くことを確認してからHerdrを閉じます。

| 準備するもの | Windowsで実行 | WSLで実行 |
| --- | --- | --- |
| This computer | Windows | UbuntuなどのWSL環境 |
| ビルド | Windows版RustとCargo、Visual StudioのC++ビルドツール | WSL側のRustとCargo、Cコンパイラー |
| コマンド | Windows版の `hc` とGit | WSL側の `hc` とGit |
| AI（ボットを使う場合のみ） | Windows側でCLIにログイン | WSL側でCLIにログイン |

RustはEdition 2024対応の安定版を使ってください。AIはCodex、Claude Code、Antigravity CLI（`agy`）などから使いたいものを選べます。AIの利用条件や料金は各サービスの契約に従います。

### Windowsで実行する場合

WindowsのPowerShellで以下を実行します。`herdr-app.exe`、`hc.exe`、`git.exe`、`cargo.exe` がコマンドとして使えることを確認してください。

```powershell
git clone https://github.com/microtaro/herdr-pod.git
cd herdr-pod
.\scripts\bots-mod.ps1
```

ビルドと `herdr-app check` が成功し、表示された配置先でよければ、次を実行します。

```powershell
.\scripts\bots-mod.ps1 -Install
```

### WSLで実行する場合

WSLのホームディレクトリで実行します。配置後もこのフォルダーの実行ファイルとテンプレートを使うので、移動や削除は避けてください。

```bash
git clone https://github.com/microtaro/herdr-pod.git
cd herdr-pod
bash scripts/bots-mod.sh --check
```

ビルドと画面のチェックが成功したら、次を実行します。

```bash
bash scripts/bots-mod.sh --install
```

どちらも既定の配置先は `%USERPROFILE%\.config\herdr-app\mods\bots` です。既に同名のmodがある場合は上書きせずに止まります。

### 0.1.16 への更新

裏で続いている仕事も含めて作業を終え、各ホストの[記録](#記録と権限)、実行ファイル、mod を退避します。config.js と hosts.js は残し、画面の mod と各ホストの Pod を更新します。0.1.15 からの更新では DB は v78 のままです。

[使用上限の解除後に会話を自動で続ける](#使用上限で止まった会話)設定は、最初から有効です。

### 0.1.15 への更新

裏で続いている仕事も含めて作業を終え、各ホストの[記録](#記録と権限)、実行ファイル、mod を退避します。更新や再起動をすると、裏で実行中の仕事は引き継がれません。config.js と hosts.js は残し、画面の mod と各ホストの Pod を更新します。0.1.14 からの更新では DB は v78 のままです。

### 0.1.14 への更新

作業を終え、各ホストの[記録](#記録と権限)、実行ファイル、mod を退避します。config.js と hosts.js は残し、画面の mod と各ホストの Pod を更新します。0.1.13 からの更新では DB は v78 のままです。[本文検索](#過去の作業を探す)は初期状態で無効です。有効にすると Pod 以外の対応する会話も索引に保存します。

### 0.1.13 への更新

各ホストの[データ](#記録と権限)、実行ファイル、mod をバックアップしてください。仕事を終えてから画面の mod と各実行先の Pod を一緒に更新し、既存の config.js と hosts.js を引き継ぎます。0.1.12 からの更新ではデータベースは v78 のままです。会話内の操作ガイドを使うためにスキルを別途導入する必要はありません。

### 0.1.12 への更新

更新前に各ホストの[データ](#記録と権限)、実行ファイル、mod の控えを取ってください。初回起動で 0.1.11 のデータベースを v76 から v78 に更新します。ホスト間で添付や追答を使うには両方を更新します。元に戻す場合は常駐処理を停止してから、更新前の控えを一式復元します。

### 0.1.11 への更新

0.1.11 の初回起動で、0.1.10 のデータベースを v64 から v76 に更新します。更新前に各実行先のデータと mod をバックアップしてください。Windows と WSL を組み合わせるグループを使う場合は両方を更新します。0.1.10 に戻すときは常駐処理を停止し、更新前のデータ、実行ファイル、mod をまとめて復元します。

### 0.1.8 以前からの更新

仕事を終え、タイマーを停止して Herdr と Bots の端末を閉じ、常駐処理の終了を待ちます。[記録の保存先](#記録と権限)と以前の mod をバックアップします。画面の mod と各実行先の Rust 版プログラムを両方更新してください。初回起動でデータベースを v76 まで更新します。元に戻す場合は更新前のバックアップを使います。

0.1.8 以前の Worker 起動提案が承認待ちの場合は、作業先と権限を確認できるように、ボットにもう一度提案を依頼してください。

1. 新しいソースを別のフォルダーに取得し、上記のビルドとチェックまで進めます。
2. Windows の `%USERPROFILE%\.config\herdr-app` から `mods\bots` と `layouts\bots.json` を退避します。Bots Compact を使っていたら `mods\pod-side` と `layouts\bots-compact.json` も退避します。古いレイアウトを残すと Look に以前の項目が残ります。WSL の以前のソースも残してください。
3. 新しい版を配置します。追加の実行先がある場合は、退避した `hosts.js` の設定を新しいファイルに反映します。Windows 単独版では新しい `config.js` をそのまま使ってください。Herdr を開き、ボットと会話を確認します。必要なら [Bots Compact](#左欄の行間を詰める任意) も再度追加します。
4. 以前の版に戻す場合は、Herdr と常駐処理を終了し、以前の mod、レイアウト、更新前の記録を一緒に戻します。

## 最初のグループチャット

1. Windows のスタートメニューから **Herdr** を起動し、コマンドパレットで **Bots を開く** を選びます。左の Bots 見出しの **… → その他 → 実行環境を確認** で、実行先と CLI を確認します。
2. **＋ → 新規ボット** から「設計」と「レビュー」を作ります。画像を押すと顔、背景色、衣装を選べます。名前と役割を入力し、ホストを選びます。
3. **Agent → チャット既定** を開きます。Agent とモデルを選んだら、対応モデルでは右列の **推論レベル** と一番下の **権限** を選べます。幅が狭いときの推論レベルは下のスライダーです。**完了 → 作成** で確定します。
4. **＋ → 新規グループチャット** で2体を選び、グループ名を付けます。入力欄の **返信 → すべてのボット** を選ぶか、本文で `@everyone` と指定します。

> タイマーアプリを作ります。設計さんは最小限の機能を三つ、レビューさんは見落としやすい操作を一つ挙げてください。

グループ上部の **＋ → 新規スレッド** で別の会話を始めます。閉じたスレッドは右上のグループ名から開き直せます。入力中の宛先が1体なら、入力欄にそのボットのモデルと権限が表示されます。複数宛てのときは両方が隠れます。

### モデル、推論レベルと権限を変更する

- ボットの右上の歯車から **Agent とモデル** を開き、モデルと下段のスライダーで推論量を選びます。**権限** は設定一覧の次の行です。モデル、権限、プロジェクト、スイッチの変更はその場で保存します。名前や役割などの文章は **保存** で確定します。
- ホームの入力欄でモデルや推論レベルを変更すると、ボットの既定にも反映されます。サイドチャットでの指定はその会話に、グループではそのスレッドの選択中の1体に適用されます。会話ごとの権限はボットに許可した範囲で変更できます。
- 応答中や送信待ちでも入力欄の権限アイコンから、その会話または選択したグループの1席の権限を変更できます。Claude は対応する変更をその場で受け取ります。Codex や読み取り専用への切り替えは次のターンから適用します。既に始まった操作は取り消されません。
- 歯車から起動設定を変更すると、同じ Agent で開いている通常の会話にも反映されます。ホームでモデルや推論量を変更すると、同じ Agent を使う既存グループのそのボットにも反映されます。ほかの個別会話は元の設定を維持します。
- ボットを一時停止すると、実行中の会話とグループ内のそのボットの応答が止まります。他のメンバーと独立した Worker は続行します。送信待ちと Worker の報告は再開まで保留され、未読の個別質問と引き継ぎ依頼は打ち切られます。
- 候補は実行ホストの CLI とアカウントによって異なります。**↻** で再取得するか、モデル ID を直接入力します。新しい会話と Worker でもモデルを選べます。

左欄にも表示したい場合はレイアウト `bots` を選びます。通常のSpaces・AgentsとBotsの上下を矢印で入れ替えられます。標準レイアウトから `bots` を作れなかった場合も、タブで使えます。

本人の Claude または Codex との個別会話で `/plan` だけを入力して送ると、発言を追加せずに計画モードに切り替えます。`/plan 変更箇所を調べて` と送れば、その依頼から計画モードを使います。以降も同じ会話で有効です。入力欄の **Plan** を押すと解除できます。すでに送信待ちの依頼には受付時の設定を使います。

Codex はモデルを指定してください。読み取り専用の会話やグループなどでは選択できません。計画モードへの切り替えでボットの権限は変わりません。

個別会話で `/side 質問` または `/btw 質問` を送ると、直近の返答から別の会話を開きます。候補を選んだ時点では入力を補完します。別のAgentを指定した場合は、先に通常の発言で切り替えるか、指定を戻してください。更新済みのホストでは、送信前に別の窓で分岐元が変わると下書きを残します。

**1.4.329との違い**　カスタムACP Agentの登録には対応していません。

## 複数のリポジトリに一度で依頼する

1. ボットの歯車で **プロジェクト** に最初のリポジトリを選びます。
2. 右側の **ホーム → プロジェクト名 → プロジェクト設定を開く → ＋ 追加** で、ディスク上の場所か登録済みリポジトリを選びます。同じ実行先にある場所を追加できます。
3. プロジェクト名の横の **＋** でブランチ名を入力し、今回使うリポジトリを選んで **作成** を押します。最初のリポジトリは必ず含まれます。
4. 開いたチャットで一度だけ依頼します。

> 選んだ3つのリポジトリで日付の表示を統一して、変更点とテスト結果をまとめて報告してください。

各 Git リポジトリには同名のブランチと作業コピーができます。**通常フォルダーは元のファイルを直接編集します**。後からメンバーを外しても、作成済みの作業コピーは残ります。指示ファイルを指定する場合は、先頭のリポジトリからの相対パスです。

委任を許可した Worker は、同じホストの登録済みの作業先や新しい Git 作業ツリーに補助 Worker を派遣できます。対象を選んだタスクでは、再委任でもその範囲を維持します。リポジトリを追加した場合は、新しい作業場所を作って選択してください。

分担させるときは、ホームチャットで各 Worker の担当を指定し、提案のパスと権限を確認して起動します。メンバーや権限が変わったら提案を作り直してください。Codex の **承認を求める** は読み取り専用で開始し、書き込みの許可を本人に求めます。フルアクセスは明示的に選ぶ設定です。

### プロジェクト設定を共有する

プロジェクトを保存して **ホストと作業場所** を開き、登録済みの Windows または WSL のプロジェクトを選びます。確認画面で送信先を確認してください。共有するのは、変数の名前、必須かどうか、利用する段階です。値・認証情報・権限・作業パスは各ホストで設定します。接続先が切断中だった場合は、再接続後に **宣言を再送…** を選びます。

## 使用上限で止まった会話

ボットとの個別の会話で本人の依頼が使用上限に達すると、解除の時刻に自動で続きを頼みます。同じ依頼を送り直すことはありません。途中で届いた連絡は、その後に渡します。

自動で続けるのは、Bots タブを開いているか、オートメーションの **タブを閉じても実行する** が有効な間です。解除から24時間を過ぎた依頼は、自動では続けません。

止まった依頼の下の **自動で続けるのをやめる** で、その会話だけ取り消せます。全体で無効にするには、**Mods 設定** の **使用上限の解除後に会話を自動で続ける** を切ります。

## 見回りと再送

新規の Codex と Claude のボットは、最初の依頼後に平日4時間ごとの見回りが有効になります。ボット設定の **見回り** で変更できます。プロジェクトだけを対象にしたオートメーションの返答は **実行履歴** で読めます。

候補の **開始** を押すと、ホームの入力欄に依頼文が入ります。内容や作業先を確かめて送信してください。未着手の候補は最長3日間表示されます。見回りに成功すると、引き続き必要な候補が残ります。開始した候補は14日間、見送った候補は30日間、再提案を抑えます。

オートメーションが開始前に失敗した場合は、**同じ依頼を再送** で元の会話に一度だけ送れます。押した後に送信が失敗しても、同じ実行の再送はできません。**新しく実行** は現在の予定の設定を使います。

## 会話で作業方針を変える

本人の個別チャットで「今後はコードを自分で変更して」「質問はこのチャットで聞いて」と頼めます。ボットが設定を保存すると、次の発言から反映します。既存の仕事や稼働中の Worker はそのままです。担当と質問方法はそれぞれ既定に戻せます。実行権限は変わりません。

ボットは、同じ会話で回答待ちの仕事に変更があったとき、仕事の番号と質問の要点を受け取ります。本人が会話で回答したときは、最新の版を読み直して回答を記録するよう案内します。記録されたかは仕事の履歴で確認できます。

## スキルを選ぶ・仕事を任せる

Bot との個別チャットで `/` を入力し、候補からスキルを選びます。Codex では `$` も使えます。選ぶと下書きにファイルの参照が付き、本文から名前を消すと選択が外れます。Codex には利用できるスキルの参照を構造化して渡します。ほかの担当には本文のコマンドで渡します。Bot のホームで働くローカル Worker にも、明示的に連携したプロジェクトのスキルを案内します。

操作ガイドは Bot を動かしている `herdr-bots` 本体に入っています。Herdr の端末操作は `hc --skill` で確認できます。

```sh
herdr-bots skills list
herdr-bots skills get pod-cli --reference bots
herdr-bots skills get orchestration --reference placement-and-remote
herdr-bots bot work list --bot "受付" --json
```

登録した別ホストに委任するときは `herdr-bots bot list --json` の同じ行で `server.on` と Bot ID を確認します。Bot からの委任には、委任設定の有効化と送信前の所有者の承認が必要です。再送前に委任番号で状態を確認してください。別ホストでの `new-child` は独立した作業場所になります。

### スキルを調べる・更新する

`herdr-bots skills installed --json` で現在のディレクトリとユーザーのホームから検出したスキルを確認できます。Bot 固有のスキルは連携先のスキルと分けて管理します。起動時に管理対象のリンクを修復し、停止中の WSL にあるプロジェクトは後続のターンで再確認します。

Pod の会話の外でも担当が同梱ガイドを見つけられるようにするには、所有者の端末で変更内容を確認し、`--dry-run` を外して適用します。現在のディレクトリだけが対象なら `--local` を付けます。更新時は未導入のものと編集済みのものを残します。明示的に `--force` で置き換える場合はフォルダーを退避します。ホームへ導入した後は、ローカルでの起動時に配布済みの旧版と確認できたものを自動更新できます。

```sh
herdr-bots skills install --skill pod-cli --agent codex,claude --dry-run
herdr-bots skills update --all --dry-run
herdr-bots repo list --json
herdr-bots worktree ps --since 7d --limit 20 --json
herdr-bots orchestration worker-list --include-remote --json
```

作業場所の選択は `skills get pod-cli --reference worktrees`、計画、仕事、判断待ちの操作は `skills get orchestration --reference coordinator-loop` を参照してください。所有者は `worker-list --on ホスト名` で登録先自身の Worker 一覧を開けます。`--include-remote` は現在のページにある委任先へ状況を問い合わせ、接続に失敗したときも保存済みの行とエラーを返します。

### 個別チャットで報告書を開く

Bot に表や報告書をチャットに表示するよう依頼します。返答の下にある表題を選ぶと開閉できます。実行ホストの会話別フォルダーにある 512 KiB までの HTML から、本文や表を静的に表示します。スクリプト、スタイル、画像、外部参照は表示対象外です。

### 過去の作業を探す

**Mods 設定 → 過去の作業** でホストを選びます。初期状態では Pod の会話名だけを検索します。本文検索を有効にすると、そのホストで同じユーザーが使う Codex、Claude、Antigravity の対応形式の履歴から、ユーザーと Agent の発言を索引に保存します。Pod 以外での会話も含みます。ツールの出力は対象外です。

ホスト、プロジェクト、作業場所、Agent を選び、関連度順か新着順で探せます。「有効な全ホスト」では各ホストの検索結果をまとめます。所有者が個別チャットで直接依頼した Bot も、そのホストの索引を検索できます。無効にすると検索を止めます。保存した本文も消すには無効化後に「索引を消去」を選びます。元の会話は残ります。

```sh
herdr-bots search --index-status --json
herdr-bots search --query "前回の調査" --agent codex --sort newest --limit 10 --json
herdr-bots skills get orchestration --references
```

### 作業場所を確認する

**Mods 設定 → 作業場所** からホストごとの一覧を開き、対象の会話を選べます。切替には、その実行先に接続した Bots 画面が必要です。整理候補には保持する理由も表示します。削除は所有者が対象の1件を確認したときだけ実行し、Git ブランチと会話記録を残します。

最近の作業を `herdr-bots worktree ps --since 7d --json` で探した後は、対象のホストで期間を外した一覧から操作用の ID を確認します。作成と切替の詳細は `herdr-bots skills get pod-cli --reference worktrees` を参照してください。

## Worker の報告

Worker はターンごとの `act` コマンドで `worker_done` を1回送って完了を報告します。最後の応答は会話に残ります。報告がなく、質問の回答待ちなどでもない場合は、次の指示を1.5秒待ってから親に通知し、委任を残します。受領が不明なときは、同じ Worker の状態を確認してから再送を判断してください。

ローカルのスクリプトから計画の進行役を起動・停止する場合は `orchestration.coordinatorStart` と `orchestration.coordinatorStop` を使います。Orca で廃止された `orchestration.run` と `orchestration.runStop` はエラーを返します。計画の画面は新しい操作名を使います。

連絡を含む一覧をスクリプトで取得するときは、`orchestration.runList` の `nextCursor` を次の `cursor` に渡します。旧データの閲覧用の `run_legacy_local` と計画外の連絡を保管する `run_unbound` は実行する計画から除いてください。Worker の起動結果が不明なときは `orchestration.requestShow` で受付番号を確認し、同じ内容と `retryRequest` で照会できます。受付記録が見つからない場合、実行済みかどうかは分かりません。

## Mods 設定

左欄の **Mods 設定** を押します。プロジェクトを開く前や左欄を隠した状態でも、**Ctrl+Shift+P → Mods 設定** で同じ画面を開けます。

| ページ | できること |
|---|---|
| 表示 | コンパクトモードと行の高さを変更します。Bots Compact では Git の色分けも選べます。 |
| [サーバー](#サーバーを追加する) | 登録済みの hc を選ぶか、新しい接続を追加します。接続先への Pod の導入、接続の無効化、登録の解除もできます。 |
| [LAN の依頼](#lan-の依頼) | 人または共有されたボット宛ての依頼を送ります。初期状態はオフです。 |
| Bots | ボットの一覧を表示・非表示にします。実行先ごとに新しい依頼を止めたり、ボットを作成・編集したりできます。実行中の仕事は続きます。 |
| オートメーション | ボタンを表示・非表示にします。予定を管理し、定期実行、イベント実行、GitHub の自動実行・自動返信をまとめて停止できます。 |
| 連携 | GitHub ボタンの表示、接続の確認、既定の担当を設定します。GitHub 連携をオフにしても登録済みの接続と `gh` のログインは残ります。 |

**表示だけを変える場合**は「サイドバーに表示」を切り替えます。この設定は同じ画面の実行先に共通です。`bots` と **Bots Compact** では Herdr の **Settings → Look → Show Mods** で追加欄全体を隠せます。ボタンを隠しても予定や接続は変わりません。

**実行を止める場合**は、対象の実行先で「有効にする」をオフにします。同じ実行先を使うほかの画面にも反映されます。Bots がオフでも、GitHub が有効なら **連携 → Issue・PR を開く** から一覧を読めます。ボットへの依頼とコメントの自動受信には Bots が必要です。

## LAN の依頼

双方が自分の主な実行先で Pod 0.1.7 以降を開きます。**手入力での依頼・受信・返信は、どちらにもボットや AI へのログインが不要です。** 相手を hc に登録する必要もありません。この機能で相手がこちらの PC を操作したり、こちらのボットを直接起動したりすることはできません。初期状態はオフです。

1. **Mods 設定 → LAN の依頼 → 接続を設定** を開きます。片方が **LAN で待受** を選び、実行先のプライベート IPv4 とポートを入力します。例は `192.168.1.10:45971` です。IPv4 を入力して **空きポートを選ぶ** こともできます。同じ PC の試験は **この PC 内で待受** を使います。
2. もう片方は **相手に接続** を選びます。双方が **保存して有効化** を押します。待受側で「待受中」を確認し、**自分のコードをコピー** で取得した公開コードを交換します。**＋ 相手を追加 → 接続先を確認** で名前、公開鍵、接続先を相手と照合してから双方で登録します。本人と確認できる連絡手段を使ってください。
3. 左欄の **LAN の依頼 → 相手の名前 → ＋ 新しい依頼** で **本人** または相手が共有したボットを選び、宛先と本文を確認して **この内容で送信** を押します。本文は UTF-8 で 8192 バイトまでです。
4. 受信すると Pod を開いている Herdr の画面に送信者と宛先が表示されます。通知を押すとその相手の履歴が開きます。通知が消えたら左欄の **LAN の依頼** から未読を確認できます。
5. 本人宛てなら **返信を書く** で手入力できます。自分のボットを使うときは **ボットに相談** で自分の指示を書きます。受信した原文は自動で指示に入りません。
6. ボット宛てなら **依頼を確認** で本文を読み、**今回だけ許可** か **見送る** を選びます。許可したときだけ、指定のボットに原文を渡し、読み取り専用の新しい会話で実行します。相手には許可または見送りが伝わります。
7. 回答は自分だけに表示されます。**回答を下書きに使う** で編集し、相手に送る内容を確認します。

**指名を受けるには**　双方が Pod 0.1.9 以降を使い、受信する側が **相手の名前 → ボットの共有** で共有するボットを選びます。初期状態は全員非公開です。次の接続で、選んだ相手にだけ名前と相手専用の宛先番号が伝わります。**共有を解除** で確認待ちの指名も取り消されます。許可済みの作業は続きます。LAN の連絡先をグループに加えることはできません。

実行先同士で指定の TCP ポートに到達できる必要があります。Pod は [Noise](https://noiseprotocol.org/noise.html) の KK 方式で登録した鍵を使って通信します。相手の登録と送受信の記録は各実行先に残ります。データフォルダーの秘密鍵 `.lan-key` は共有しないでください。ネットワークを変更したら、相手側の **編集** で新しい公開コードを登録します。

接続できない間の本文は送信待ちになり、接続が戻ると再送します。**この相手との接続を解除** または **LAN をオフにする** で共有を解除し、未送信分を取り消せます。届いた本文は回収できません。自分の複数ホストを含むグループは **サーバー** から設定します。

同じ PC 上で Windows の試験環境を2つに分け、両方のボット数が0件の状態で依頼・受信・返信を確認しました。Windows と WSL の間では、Claude と Codex への個別の相談を含めて双方向で試しました。ボット指名の通知、許可、見送り、返信、共有解除は、同じ Windows PC の2環境と模擬 AI で確認しました。社内 LAN 上の別々の PC での通信は未確認です。

## 左欄の行間を詰める（任意）

**Bots Compact** で Bots の行の高さを変えるには、Herdr Pod 0.1.3 以降が必要です。元の `bots` を残して追加できるレイアウトです。PJ名の直後の緑の **↑** は手元だけにあるコミット数、赤の **↓** は追跡先だけにあるコミット数です。Gitが最後に取得した情報と比べます。未コミットのファイルは数えません。

`bots` レイアウトの導入後、Herdrを開いたまま、リポジトリ直下で次のコマンドを実行して検査します。同じコマンドの末尾に `-Install` を付けると導入して切り替えます。

| 実行環境 | 検査コマンド |
|---|---|
| Windows PowerShell | `./scripts/pod-side.ps1` |
| WSL | `powershell.exe -NoProfile -File "$(wslpath -w "$PWD/scripts/pod-side.ps1")"` |

**Mods 設定 → 表示 → コンパクトモード** で Spaces・Agents・Bots の行の高さを 21、23、26、30 px から選べます。初期値はズーム前の 23 px です。GitHub とオートメーションのボタンも同じ高さになります。各欄の広さは境界をドラッグして調整できます。**Git の差分を色分け** で色を切り替えられます。元のレイアウトに戻すには `bots` を選びます。

Herdr Desktop 0.1.21で検証しました。導入時にそのPCの `sheet-side` を複製して使います。複製にはHerdr本体の更新が自動反映されません。既存の `pod-side` と `bots-compact` は上書きしません。

## 複数のホストを一緒に表示する

たとえば Windows を主にして、Ubuntu のボットも同じ左欄に並べられます。各実行先に `hc` を用意し、使う AI の CLI にログインします。画面の mod はデスクトップ側に配置します。追加先に同じ版の Pod を hc 経由で導入できます。

### サーバーを追加する

[Orca 1.4.326](https://github.com/stablyai/orca/blob/v1.4.326/src/renderer/src/components/bots/groups/bot-group-members-dialog-roster.ts#L16-L51) の混成グループは、ペアリング済みの実行先が対象です。SSH だけでつないだホストや、別の PC を経由する WSL は含められません。Pod では **Mods 設定** から、hc の SSH または `--via` で直接つないだ相手の Pod を確認・登録すると混成グループに参加できます。グループの記録は主な実行先が持ち、ボットのホーム、ファイル、ログインはそれぞれの実行先に残ります。

1. **Mods 設定 → サーバー → ＋ サーバーを追加** を開きます。登録済みの `hc`、SSH、同じ PC の WSL または Windows を選びます。主な実行先がどちらかによって項目が変わります。
2. 新しい接続には、固有の登録名と相手の情報を入力します。SSH は鍵と接続先を確認済みの `user@host` などを指定します。Windows から WSL にはディストリビューション名、WSL から Windows には `/mnt/c/…/hc.exe` を指定します。後者の2経路では hc の `--via` を利用します。相手で特定の hc セッションを使うときだけセッション名を入れます。
3. 未導入なら **接続先に Pod を導入…** を選びます。新しい接続では **hc に登録して Pod の導入方法を確認…** を選びます。相手、OS、容量、ビルドの有無を確認して **導入して接続** を押します。戻っても hc の登録は残ります。同じ版を導入済みなら相手から見た Pod のパス（例 `/home/me/herdr-pod/target/release/herdr-bots` または `C:\dev\herdr-pod\target\release\herdr-bots.exe`）を入力して **接続** を選びます。信頼できる相手に限ってください。接続先に Pod が見つからない場合は **登録済みの hc** でパスを直せます。
4. 主な実行先の **＋ → 新規グループチャット** で参加者を選びます。複数ホストを含めるときは主な実行先のボットが1体以上必要です。全員が同じ別ホストにいれば、そちらにグループができます。名前が重なる場合は先に変更してください。
5. `@名前` または `@everyone` で送ります。別ホストには、選んだボットのホーム宛てに本文と必要な引用履歴を送ります。画像ファイルは転送しません。本文に書いた秘密情報やパスは相手に届くことがあります。送信結果が不明な間は到着を確認します。グループの **停止** は別ホストで開始済みの処理を止められません。後から届いた回答は受信時の位置に表示します。別の投稿が間に入ったときは、回答の上の引用を押すと元の質問に戻れます。

仕事の詳細で **＋ Worker を起動 → 別のサーバーで実行** から相手を選べます。相手の作業場所で実行され、質問、進捗、報告が依頼元に戻ります。端末出力と権限の確認は実行先で行います。**Worker を停止** は相手に停止を依頼します。切断中の依頼は再接続後に確認します。

導入先は Linux の `~/.herdr-pod` または Windows の `%USERPROFILE%\.herdr-pod` 内の版別フォルダーです。転送結果を検査し、再利用時は実行ファイルと素材を照合します。OS や CPU が違う場合は、主な実行先の Pod のデータ保存先に `targets/windows-x86_64/herdr-bots.exe` など相手用の信頼できる実行ファイルを置けます。用意がないときは、指定した製品ソースを送り、接続先でビルドします。その場合は相手側に Cargo、ビルド用ツールと依存ライブラリを取得できる環境が必要です。導入時にボットの記録や認証情報は送りません。

hc で名前を変えても、独自の表示名は残ります。hc で削除した接続先は一覧の更新時に Pod の登録から外れます。会話は残ります。一時登録は表示しません。オフラインになった接続先の登録は保持します。

**無効にする** で Pod からの利用を休止できます。**外す** は Pod の一覧から登録を外します。hc のマシン、接続先のボット、記録は残ります。参加中のボットを外すときはグループの編集画面を使います。

### 既存の hosts.js を使う

`machine` の設定をグループで使うには、サーバー画面の **グループで使う** で登録します。直接起動する `wsl` 設定は一覧表示と切り替え用です。同じ保存先が重複しないように、移行時に元の行を外してください。

Herdr を閉じ、Windows の `%USERPROFILE%\.config\herdr-app\mods\bots\hosts.js` に**追加する実行先だけ**を書きます。次の例では Ubuntu を直接起動し、もう一台は `hc machine ls` にある `build` を使います。使わない行は削除し、名前とパスは自分の環境に合わせてください。

```js
export const hosts = [
  { name: "Ubuntu", wsl: "Ubuntu", cli: "/home/me/herdr-pod/target/release/herdr-bots" },
  { name: "Build", machine: "build", cli: "/home/me/herdr-pod/target/release/herdr-bots" },
];
```

- `name` は表示名、`wsl` はディストリビューション名、`machine` は主な実行先の hc に登録したマシン名です。`cli` はその実行先で起動するプログラムの絶対パスです。信頼するマシンと実行ファイルだけを指定してください。同じ保存先を二重に登録しないでください。
- Herdr を開き、左欄のボットかグループを選びます。作成時には先に実行先を選びます。切断したホストの名前は前回の一覧から表示します。会話と下書きはホストごとに分かれます。
- 別ホストのボットのモデルや権限を変えるときは、その実行先を開いてください。

## ボットごとの連携

1. **Mods 設定 → Bots** で実行先を探し、**ボット名 → コネクター（連携）** を選びます。ボットがなければ **＋ 新規ボット** で作成します。既存のボットは会話右上の **コネクター** タブからも開けます。
2. **＋ コネクターを追加**（接続済みなら **＋**）でサービスを探し、接続先を確認して追加します。標準で選べるのは GitHub です。信頼できる別の Herdr mod からも候補を登録できます。
3. 接続ごとに **設定** と **外す** を選べます。GitHub の接続を残してボットごとに無効化、再有効化もできます。解除は選んだホストのそのボットだけに適用されます。GitHub を外すと対応する受信一覧が消えます。会話、投稿、アカウントのログイン状態は残ります。左下のボタンを隠しても接続は続きます。

[連携 mod の例](tests/desktop/pod-example/main.js)で外部と通信せずに登録と設定を試せます。通常の導入には含まれません。連携 mod は `herdr-pod.connectors.v1` に表示情報を登録し、自分の画面で接続先を選びます。共有値はほかの mod にも見えるので、認証情報は連携元で管理します。実行先にはボットごとに接続 ID、接続先の識別子と表示名を保存します。連携元が `bots.connectors.emit` でイベントを届けると、たとえば `pod-example.ready` を条件にオートメーションを動かせます。

## GitHub 連携

ボットを動かすホストで [GitHub CLI](https://cli.github.com/) の `gh auth status --hostname github.com` を確認してください。連携は任意です。Orca Cloud や Orca の GitHub App は使いません。

**Issue や PR をボットに渡す**　左欄の「GitHub」→「仕事」で `owner/repo` または `owner/projects/番号` を入力し、「一覧を取得」から行を選びます。GitHub Projects では閲覧権限（`read:project`）が必要です。Issue や PR の URL を直接貼ることもできます。ボットを選び、必要ならメモを記入して「ボットに送る」を押します。新しい会話の最初の発言は URL とメモだけです。この操作で GitHub に投稿することはありません。

**初回の接続**　担当するボットの **連携 → ＋ 追加 → GitHub** でリポジトリと呼び名を設定します。**Mods 設定 → 連携** では、接続したボットから実行先ごとに既定の担当を選べます。ここでアカウントの「接続を解除」を選ぶと、その実行先のそのアカウントに属する全リポジトリの接続と受信一覧を削除します。ほかの実行先と `gh` のログイン状態は変わりません。

**コメントから依頼する**　接続後の Issue、PR、行単位のレビューコメントを受信します。たとえば行頭に `@herdr-pod mina テストの観点を整理して` と書きます。既定のボットには `@herdr-pod: テストの観点を整理して` と書けます。呼び名は Herdr Pod が読み取る合図です。ほかのアカウントへの通知を伴う場合があります。

- 最初は自分からの依頼だけを受け取ります。依頼者を追加する場合はユーザーを検索し、GitHub の数値 ID を確認して登録します。別人の依頼を自動実行する機能はありません。
- 初期設定では「受信箱」で内容を確認してからボットに依頼します。回答を編集し、返信先と本文を確認して投稿できます。投稿者は実行先の `gh` のアカウントです。自分からの依頼だけ「自動実行」または「自動実行と自動投稿」を選べます。後者は回答がそのまま外部に出るため、対象のリポジトリと権限を確認してください。
- Bots タブを開いている間は約1分ごとに確認します。「今すぐ受信」でも取得できます。オートメーションの「タブを閉じても実行する」を有効にすると hc のタイマーが確認を続けます。解除しても既存の会話や投稿は残ります。
- オートメーションの「イベント」には `github.comment`、`github.review_comment`、`github.mentioned`、`github.issue_opened`、`github.issue_closed`、`github.pr_opened`、`github.pr_closed`、`github.pr_merged`、`github.workflow_finished`、`github.ci_passed`、`github.ci_failed`、`github.ci_finished` を指定できます。対象はそのボットの接続先です。コメントと Issue・PR は接続者自身が書いたもの、Actions は同じリポジトリの直近100件の完了分を見ます。CI は PR の各ワークフロー単位です。短時間に変わった状態をすべて取得できる保証はありません。

### 複数ホストと GitHub の確認範囲

| 機能 | 確認した範囲 |
| --- | --- |
| 複数ホスト | Windows 版 Herdr に Windows と WSL のボットを同時表示し、切り替えた後も下書きが分かれることを確認しました。`hc machine` 経由の読み書きと再接続は同じ PC の別セッションで確認しました。同じ PC の Windows と WSL で相互に Pod を導入し、Codex・Claude・agy を含むグループの指名と返信を確認しました。両方向で、hc の SSH と `--via` を使うグループを確認しました。SSH の受信側は試験用です。別の PC との通信は未確認です。 |
| GitHub | 実際の GitHub でサインイン、ユーザー検索、PR 一覧の取得、接続設定と解除を確認しました。0.1.5 の試験では非公開 Issue に承認付きで1件返信し、GitHub で本文と件数を確認しました。0.1.6 では模擬メンションに実際の Codex が応答し、試験用の GitHub で本人への自動返信が1件、再同期後の重複が0件、別メンバーの依頼が承認待ちになることを確認しました。Projects とイベントも試験データで確認しました。 |

## 記録と権限

会話、記憶、添付、仕事、LAN の連絡先と送受信の記録は実行先に平文で保存します。既定の保存先はWindowsでは `%USERPROFILE%\.herdr-bots`、WSLでは `~/.herdr-bots` です。`HERDR_BOTS_HOME` で変更できます。プロフィール画像はWindowsのmodフォルダーにも保存されます。チャットと仕事のコメントの下書きは画面側に保存します。添付はパスだけを記録するため、送信まで元のファイルを移動しないでください。複数ホストでは切断時の表示用にボットとグループの名前を画面側に保存します。GitHub の接続設定、依頼者、受信した依頼、返信の記録は実行先のDBに残ります。認証は gh に任せます。

ボット同士の個別の進捗報告（`status`）は、送り手の未完了の仕事に記録されます。複数の仕事があれば番号を指定してください。相手に対応を求めるときは質問か引き継ぎを使います。グループのメッセージや Worker への指示は相手に届きます。

個別の進捗報告、実行の作成・選択、タスクの作成・更新、承認の依頼・回答では受付 ID が返ります。同じ入力で `retryRequest` にその ID を指定すると、記録済みの結果を取得できます。受付記録がなければ再実行せずに拒否します。自動発行の記録は次の発行時に30日を過ぎた完了分を削除し、1万件に達すると古い完了分から整理します。処理中の依頼や呼び出し側が指定した ID は残ります。

AIには役割、記憶、関連する発言、添付、仕事の情報が渡ります。ボットとWorkerは実行先のユーザー権限を共有します。信頼できるリポジトリを選び、利用するCLIの権限設定を確認してください。

## 謝辞とライセンス

<p>
  <img src="mods/bots/faces/A1.webp" width="60" alt="Orcaのボット A1">
  <img src="mods/bots/faces/B1.webp" width="60" alt="Orcaのボット B1">
  <img src="mods/bots/faces/H1.webp" width="60" alt="Orcaのボット H1">
</p>

[Orca](https://github.com/stablyai/orca) の [マスコットと衣装](https://github.com/stablyai/orca/tree/60ac12c0b0e40c0b127aac61536b5382fc04daa7/src/shared/bot-mascots) を使っています。[衣装の位置](mods/bots/outfits.js)、[ボットのテンプレート](mods/bots/catalog.js)、[付属スキル](bots/templates) にもOrcaの成果を取り入れ、Herdr向けに調整しました。上の三つは実際に選べる顔です。

- Orca由来の部分　Copyright (c) 2026 Lovecast Inc. — [OrcaのMITライセンス](mods/bots/ORCA-LICENSE) ・ [テンプレートの同梱表記](bots/templates/LICENSE)
- Herdr Podの独自部分　Copyright (c) 2026 microtaro — [MITライセンス](LICENSE)

modとして拡張できるデスクトップと、端末を管理する仕組みを提供してくださった[Herdr](https://github.com/herdrdev/herdr-app) の開発チームにも感謝します。Herdr PodはOrcaおよびHerdrの公式製品ではありません。
