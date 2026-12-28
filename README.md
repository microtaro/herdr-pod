# Herdr Pod

**Windows版 [Herdr Desktop](https://github.com/herdrdev/herdr-app) で、役割の違うAIボットを同じ会話に招き、仕事を分担できる非公式modです。**

[Orca Bots](https://github.com/stablyai/orca) に敬意を込めて、シャチの群れを表す「Pod」と名付けました。一体ずつのボットに自分のホームと記憶があり、必要なときにチームを組める。その発想をHerdrでも使いたくて作りました。設計やコード、ボットたちの表情まで公開してくださったOrcaの開発チームに感謝します。

Herdr Pod is an independent project inspired by Orca Bots. It brings group chat and task delegation to [Herdr Desktop](https://github.com/herdrdev/herdr-app) using Rust and [herdr-core (`hc`)](https://github.com/herdrdev/herdr-core). You can run it on Windows or WSL without installing Orca.

**[画面と導入手順を見る](https://microtaro.github.io/herdr-pod/)** ・ [ボット設定](site/images/faces.png) ・ [担当別の依頼](site/images/assign.png) ・ [仕事の詳細](site/images/task.png)

![タイマーの設計について4人のボットが相談し、右欄に仕事の一覧が表示された画面](site/images/group.png)

Windows版Herdrで撮影しました。会話と仕事は架空の例です。

## できること

- **一人ずつに相談する**　ボットごとに役割、AI、記憶、スキルを設定し、いつものホームと個別の会話を使い分けます。
- **チームで話す**　グループで全員に聞いたり、名前で指名したりできます。ボット同士も質問を送り、返答を待って作業を引き継げます。
- **仕事を分ける**　ボットにGitリポジトリを関連付けると、仕事ごとにWorkerを起動できます。Workerは専用のブランチと作業フォルダーを使います。実行順、承認待ち、定期実行も設定できます。

画面はWindowsのHerdrに表示します。ボットの管理はRustで実装し、会話やWorkerの端末には `hc` を使います。実行先はWindowsかWSLのどちらか一つです。複数ホストの統合表示とGitHubへの直接連携は未対応です。

## 導入

WindowsにHerdr Desktopを用意し、**Settings → Machines → This computer** で実行先を選び、Herdrを再起動します。初回は標準の画面が開くことを確認してからHerdrを閉じます。

| 準備するもの | Windowsで実行 | WSLで実行 |
| --- | --- | --- |
| This computer | Windows | UbuntuなどのWSL環境 |
| ビルド | Windows版RustとCargo、Visual StudioのC++ビルドツール | WSL側のRustとCargo、Cコンパイラー |
| コマンド | Windows版の `hc` とGit | WSL側の `hc` とGit |
| AI | Windows側でCLIにログイン | WSL側でCLIにログイン |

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

## 最初のグループチャット

1. Herdrを起動し、コマンドパレットから **「Bots を開く」** を選びます。左の「＋」から「実行環境を確認」を開き、実行先とAIのCLIを確認します。
2. 「＋ 新規ボット」で「設計」と「レビュー」を作り、それぞれに使うAIを選びます。
3. 「＋ グループチャット」で二人を選んで、宛先を「全員」にします。最初はファイル操作のない短い相談から試せます。

> タイマーアプリを作ります。設計さんは最小限の機能を三つ、レビューさんは見落としやすい操作を一つ挙げてください。

左欄にも表示したい場合はレイアウト `bots` を選びます。通常のSpaces・AgentsとBotsの上下を矢印で入れ替えられます。標準レイアウトから `bots` を作れなかった場合も、タブで使えます。

## 記録と権限

会話、記憶、添付、仕事の記録は実行先に平文で保存します。既定の保存先はWindowsでは `%USERPROFILE%\.herdr-bots`、WSLでは `~/.herdr-bots` です。`HERDR_BOTS_HOME` で変更できます。プロフィール画像はWindowsのmodフォルダーにも保存されます。

AIには役割、記憶、関連する発言、添付、仕事の情報が渡ります。ボットとWorkerは実行先のユーザー権限を共有します。信頼できるリポジトリを選び、利用するCLIの権限設定を確認してください。

既存の記録を使う場合は、初回起動前に仕事を終え、Botsの端末とHerdrを閉じて常駐処理の終了を待ち、保存先全体をバックアップしてください。この版は起動時に保存形式をv58へ更新します。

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
