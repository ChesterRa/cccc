<div align="center">

# CCCC

### コーディングエージェントをグループチャットのように指揮する

Claude Code や Codex などのエージェントがひとつのグループで分担し、互いにレビューします。メッセージはすべて記録に残ります。あなたの回答が必要な質問は、エージェントが **あなたの回答待ち** にまとめられます。

[![PyPI](https://img.shields.io/pypi/v/cccc-pair?label=PyPI&color=232425)](https://pypi.org/project/cccc-pair/)
[![Rust 1.91+](https://img.shields.io/badge/Rust-1.91%2B-232425?logo=rust&logoColor=white)](https://github.com/ChesterRa/cccc/blob/main/Cargo.toml)
[![License](https://img.shields.io/badge/license-Apache--2.0-232425)](https://github.com/ChesterRa/cccc/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-online-232425)](https://chesterra.github.io/cccc/)
[![Discord](https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white)](https://discord.gg/yeXCRxBjKj)

[English](https://github.com/ChesterRa/cccc/blob/main/README.md) | [中文](https://github.com/ChesterRa/cccc/blob/main/README.zh-CN.md) | **日本語**

[公式サイト](https://cccc.sh/ja) · [ドキュメント](https://chesterra.github.io/cccc/) · [CCCC を使う理由](https://chesterra.github.io/cccc/guide/faq#how-does-cccc-compare-to-native-agent-teams-and-other-tools) · [Discord](https://discord.gg/yeXCRxBjKj)

</div>

---

<div align="center">

<a href="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/overview.webp" title="CCCC デスクトップ画面の全体画像を開く"><img src="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/overview.webp" alt="デスクトップの CCCC グループに表示されたタスクの依頼、エージェント同士のレビュー、添付のレビュー資料" width="74%" align="top"></a>
&nbsp;
<a href="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/iphone.webp" title="CCCC モバイル画面の全体画像を開く"><img src="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/iphone.webp" alt="モバイル版 CCCC の回答待ちの質問と選択肢" width="20%" align="top"></a>

<sub>英語 UI · サンプルデータ</sub>

</div>

## CCCC でできること

- **ひとつのグループに、ひとつの記録。** メッセージとイベントはグループの追記専用の台帳に記録され、タスクと共有コンテキストも一緒に保存されます。再起動しても作業は残ります。
- **明確な配信。** 送信（Send）は受け手にすぐ知らせようとし、送信 + 返信（Send + Reply）は返信まで追跡し、メール（Mail）は作業を中断させずにエージェントの受信箱で待ちます。配信・既読・返信は、それぞれ別の事実として記録します。
- **自分のセッションも、CCCC のエージェントも。** 自分で動かしている Claude Code、Codex、Pi、OMP、OpenCode のセッションをつなぐことも、CLI や Web の多くのランタイムで CCCC にエージェントを動かしてもらうこともでき、どちらも同じグループで使えます。
- **判断が必要なことは、まとめてあなたへ。** あなたの回答が必要な質問は **あなたの回答待ち** に集まり、パソコンでもスマートフォンでも Web UI からその場で答えられます。
- **外出先のスマートフォンから、自分のパソコンへ。** CCCC アカウントを連携してリモートアクセスをオンにすると、CCCC を動かしているパソコンに専用の HTTPS アドレスが付きます。スマートフォンでグループを確認し、質問に答え、仕事を頼めます。連携しなくても、ローカルではそのまま使えます。[設定手順（英語）](https://chesterra.github.io/cccc/guide/getting-started/web#_6-open-cccc-from-your-phone)。
- **ひとつの daemon、いくつもの入口。** Web UI、ターミナルのステータスパネル、CLI、MCP ツール、IM ブリッジが同じ状態を共有します。IM ブリッジは、グループと Telegram、Slack、Discord などのチャットの間でメッセージをやり取りします。グローバルアシスタントの Chet には文字でも音声でも話しかけられ、CCCC Connect はマシンやチームをまたいでグループをつなぎます。
- **ローカルファースト。** ランタイムの状態は、リポジトリの外の `CCCC_HOME`（既定は `~/.cccc/`）に置かれます。インストールはコマンドひとつで、Rust ツールチェーン、データベースサーバー、メッセージブローカー、Docker は不要です。

## インストール

```bash
# macOS / Linux
curl -fsSL https://chesterra.github.io/cccc/install.sh | sh

# Windows の CMD または PowerShell
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; Invoke-RestMethod 'https://chesterra.github.io/cccc/install.ps1' | Invoke-Expression"

# または pip で：プラットフォーム別 wheel に同じネイティブ実行ファイルが入っています
python -m pip install -U "cccc-pair>=0.4.36"
```

CCCC は Linux x86-64（glibc 2.28+）、Apple Silicon の macOS 11+、Windows x86-64 で動きます。次のコマンドで起動します。

```bash
cccc
```

daemon と Web UI が起動します。**http://127.0.0.1:8848** を開いてください。ローカルで使うだけならパスワードは不要です。ほかのマシンから Web UI を開けるようにする前に、**設定とその他 → すべての設定 → このインスタンス → Web アクセス** で **管理者アクセストークン** を作成し、公開アクセスには HTTPS を使ってください。

アップグレードは、インストールスクリプトで入れた場合は `cccc update` を実行します。pip で入れた場合は、先に `cccc daemon stop` を実行してフォアグラウンドの `cccc` を閉じてから、上の pip コマンドをもう一度実行します。詳しくは[アップグレード手順](https://chesterra.github.io/cccc/guide/operations#upgrade)を参照してください。Docker、ソースからのビルド、0.3.x からの移行は[はじめに](https://chesterra.github.io/cccc/guide/getting-started/)にあります。

## 使い始める

**自分で動かしているセッションをつなぐ**（実験的）。アプリごとに一度だけ有効にします。`cccc` のステータスパネルで `/setup` と入力するか、`cccc sessions enable --runtime codex`（または `claude`、`pi`、`opencode`）を実行します。続いて[ネイティブセッションのガイド](https://chesterra.github.io/cccc/guide/local-sessions)にあるアプリごとの手順で連携を読み込み、Web UI で **エージェントを追加** を選んで **実行方法** を **ネイティブセッション** にします。アカウント、承認、ターミナルはアプリ側に残ります。必要な最低バージョンと、Codex に必要な設定もガイドにあります。

**CCCC にエージェントを動かしてもらう。** 先に、使いたいエージェントの CLI をインストールしてログインしておきます。Web UI でサイドバーの **新規** を選び、プロジェクトディレクトリを指定して **グループの作成** を選びます。次に使いたいエージェントを押すと、追加してすぐに起動します。あとは **メッセージ** に入力するだけです。**その他の設定…** を押すと、すべての項目があるフォームが開きます。CCCC が動いていれば、ターミナルからも操作できます。

```bash
cd /path/to/your/repo
cccc attach .                                # このフォルダーのグループを作成
cccc actor add lead --runtime claude         # 最初のエージェントがフォアマンになる
cccc actor add implementer --runtime codex   # ピア
cccc group start
cccc send "Read only. Pick one small improvement. Ask implementer to challenge it with evidence. Wait for the reply, then tell me what you kept or changed and why." --to "@foreman"
```

多くのランタイムは承認プロンプトを省略して起動します。機密性の高い作業を任せる前に、各エージェントの起動コマンドを確認してください。詳しい手順：[Web UI](https://chesterra.github.io/cccc/guide/getting-started/web) · [CLI（日本語）](https://chesterra.github.io/cccc/guide/getting-started/cli-ja) · [対応ランタイム](https://chesterra.github.io/cccc/guide/runtimes)

## さらに詳しく

ドキュメントサイトは主に英語です。

- [Web UI ガイド](https://chesterra.github.io/cccc/guide/web-ui)：メッセージ、あなたの回答待ち、Chet、通知、リモートアクセス、セキュリティ
- [ユースケース](https://chesterra.github.io/cccc/guide/use-cases)と[ベストプラクティス](https://chesterra.github.io/cccc/guide/best-practices)
- [IM ブリッジ](https://chesterra.github.io/cccc/guide/im-bridge/)と [CCCC Connect](https://chesterra.github.io/cccc/guide/connect)
- [CLI リファレンス](https://chesterra.github.io/cccc/reference/cli)と[アーキテクチャ](https://chesterra.github.io/cccc/reference/architecture)（MCP ツールを含む）
- [SDK](https://github.com/ChesterRa/cccc-sdk)：動いている `cccc` に接続する Python、TypeScript、Rust のクライアント
- [FAQ](https://chesterra.github.io/cccc/guide/faq)と[運用ランブック](https://chesterra.github.io/cccc/guide/operations)
- [最新のリリースノート](https://github.com/ChesterRa/cccc/releases/latest)と[すべてのリリース](https://chesterra.github.io/cccc/release/)

## コミュニティと貢献

[Discord](https://discord.gg/yeXCRxBjKj) や [Telegram](https://t.me/ccccpair) に参加できます。バグの報告や要望は [GitHub Issues](https://github.com/ChesterRa/cccc/issues) へどうぞ。脆弱性は [SECURITY.md](https://github.com/ChesterRa/cccc/blob/main/SECURITY.md) の手順で報告してください。貢献については [CONTRIBUTING.md](https://github.com/ChesterRa/cccc/blob/main/CONTRIBUTING.md) を参照してください。

## ライセンス

[Apache-2.0](https://github.com/ChesterRa/cccc/blob/main/LICENSE)
