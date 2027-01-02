<div align="center">

# CCCC

### コーディングエージェントをグループチャットのように指揮する

ひとつのエージェントが書き、別のエージェントが弱点を突き、決めるのはあなたです。CCCC は、Claude Code や Codex など、いまお使いのコーディングエージェントをひとつのチャットに集め、あなたのパソコンで動きます。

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

<a href="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero.webp" title="画像を原寸で開く"><picture><source media="(max-width: 600px)" srcset="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero-narrow.webp"><img src="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero.webp" alt="Claude Code が新しい返金ボタンの確認を Codex に頼み、Codex は 2 回続けて押すと二重に返金されることを見つけ、Claude Code が直します。スマートフォンでは、残った質問がひとつ回答を待っています" width="100%"></picture></a>

<sub>Codex が新しいボタンを 2 回続けて押し、二重返金を見つけます。実際の画面（英語）、会話は例です。</sub>

</div>

## CCCC で得られるもの

- **もうひとつの目。** メーカーの違うエージェントがひとつのチャットで作業し、互いに確かめます。だれが何を確かめ、何を見つけたかが見えます。
- **あなたの対応が要るものは、ひとところに。** 回答を求める依頼と、あなたに任された作業の手順は **あなたの対応待ち** に集まり、パソコンでもスマートフォンでも対応できます。
- **留守の間は、Chet が答えます。** **無人対応** をオンにすると、どのグループからでも、あなた宛ての新しいメッセージが Chet にも届きます。Chet はすべてのグループで共用するアシスタントで、決められることは代わりに決めます。[Chet の回答はそのまま確定し、判断を誤ることもあります（英語の説明）](https://chesterra.github.io/cccc/guide/web-ui#unattended-mode)。
- **いまお使いのエージェントのまま。** Claude Code、Codex、GitHub Copilot、OpenCode、Kimi Code、Grok Build、Antigravity、Qoder、Cline、Amp と、[ほか 10 種のコマンドラインエージェント](https://chesterra.github.io/cccc/guide/runtimes)を、ご自身のアカウントで使えます。すでに開いている Claude Code、Codex、Pi、OMP、OpenCode のセッションも参加できます。
- **あとから確かめられる記録。** メッセージ、タスク、添付ファイルはグループに残り、再起動しても消えません。どの依頼に返事が来たかも見えます。
- **自分のパソコンで動き、外からも開ける。** CCCC はあなたのパソコンで動き、データはリポジトリの外の `~/.cccc/` に置かれ、アカウントは要りません。外出先のスマートフォンから開きたいときに連携します。[設定手順（英語）](https://chesterra.github.io/cccc/guide/getting-started/web#_6-open-cccc-from-your-phone)。
- **ほかの入口も。** ターミナルのステータスパネル、CLI、MCP ツール、Telegram・Slack・Discord などのチャットとのブリッジ。Chet には、文字でも声でも直接頼めます。CCCC Connect は、パソコンやチームをまたいでグループをつなぎます。

## インストール

コマンドひとつで入ります。データベース、Docker、Rust ツールチェーンは不要です。

```bash
# macOS / Linux
curl -fsSL https://chesterra.github.io/cccc/install.sh | sh

# Windows の CMD または PowerShell
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; Invoke-RestMethod 'https://chesterra.github.io/cccc/install.ps1' | Invoke-Expression"

# または pip で：プラットフォーム別 wheel に同じネイティブ実行ファイルが入っています
python -m pip install -U "cccc-pair>=0.4.36"
```

CCCC は Linux x86-64（glibc 2.28+）、Apple Silicon の macOS 11+、Windows x86-64 で動きます。新しいターミナルを開き、次のコマンドで起動します。

```bash
cccc
```

daemon と Web UI が起動します。**http://127.0.0.1:8848** を開いてください。ローカルで使うだけならパスワードは不要です。ほかのマシンから Web UI を開けるようにする前に、**設定とその他 → すべての設定 → このインスタンス → Web アクセス** で **管理者アクセストークン** を作成し、公開アクセスには HTTPS を使ってください。

アップグレードは、インストールスクリプトで入れた場合は `cccc update` を実行します。pip で入れた場合は、先に `cccc daemon stop` を実行してフォアグラウンドの `cccc` を閉じてから、上の pip コマンドをもう一度実行します。詳しくは[アップグレード手順](https://chesterra.github.io/cccc/guide/operations#upgrade)を参照してください。Docker、ソースからのビルド、0.3.x からの移行は[はじめに](https://chesterra.github.io/cccc/guide/getting-started/)にあります。

## 使い始める

Claude Code や Codex など、エージェントの CLI を少なくとも 1 つインストールしてログインしておきます。あとは Web UI で：

1. **新規** を選び、プロジェクトのフォルダーを指定して **グループの作成** を選びます。
2. エージェントを 2 体押します。押すとすぐに参加して起動し、最初の 1 体がフォアマン（まとめ役）になります。1 種類しか入れていなければ、同じものを 2 回押します。
3. 2 体とも起動したら **互いに確認** を選び、用意された文を読んでから送ります。自分のメッセージを書いてもかまいません。

多くのエージェントは、操作のたびに承認を求めない設定で起動します。まずは元に戻せるプロジェクトで試し、[それぞれの起動方法](https://chesterra.github.io/cccc/guide/runtimes#autonomy-defaults)を確認してください。[手順を詳しく](https://chesterra.github.io/cccc/guide/getting-started/) · [どんなときに使うか](https://chesterra.github.io/cccc/guide/use-cases)

**ターミナルから使う場合**は、CCCC を起動した状態で実行します（[CLI ガイド](https://chesterra.github.io/cccc/guide/getting-started/cli-ja)）：

```bash
cd /path/to/your/repo
cccc attach .                                # このフォルダーのグループを作成
cccc actor add lead --runtime claude         # 最初のエージェントがフォアマンになる
cccc actor add implementer --runtime codex   # ピア
cccc group start
cccc send "Read only. Pick one small improvement. Ask implementer to challenge it with evidence. Wait for the reply, then tell me what you kept or changed and why." --to "@foreman"
```

**すでに開いているセッションがありますか？** Claude Code、Codex、Pi、OMP、OpenCode のセッションもグループに参加できます（実験的）。アカウント、承認、ターミナルはアプリ側に残ります。[ネイティブセッションのガイド](https://chesterra.github.io/cccc/guide/local-sessions)をご覧ください。

## さらに詳しく

ドキュメントサイトは主に英語です。

- [Web UI ガイド](https://chesterra.github.io/cccc/guide/web-ui)：メッセージ、あなたの対応待ち、Chet、通知、リモートアクセス、セキュリティ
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
