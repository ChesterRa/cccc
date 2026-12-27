# CLI クイックスタート

コマンドラインから CCCC を使い始めます。

[English](./cli) | [简体中文](./cli-zh) | 日本語

## 始める前に

[インストールガイド](./#installation)に従って CCCC をインストールしてください。
この手順では Claude Code を使います。Claude Code の CLI をインストールし、
ログインを済ませておいてください。プロジェクトの信頼確認を求められた場合は、
事前にプロジェクトで済ませるか、起動後にエージェントのターミナルで応答できます（ステップ 4）。
設定済みの[別の対応ランタイム](../runtimes)を使うこともできます。

ターミナルで CCCC を実行できることを確認します。

```bash
cccc --version
cccc doctor
```

`doctor` はインストール状況、検出したランタイム、daemon の状態を表示します。
ランタイムの検出は、プロバイダーへのログイン確認ではありません。
この時点では daemon が停止していても問題ありません。次の手順で起動します。

## ステップ 1: daemon を起動

```bash
cccc daemon start
cccc daemon status
```

互換性のある daemon が起動済みなら、`daemon start` はそれを利用します。
`attach`、`actor`、`send` などのコマンドには、起動中の daemon が必要です。

## ステップ 2: 作業グループを作成

```bash
cd /path/to/your/project
cccc attach .
```

新しいグループを作成し、現在のディレクトリをプロジェクトの作業場所
（「スコープ」）として関連付け、そのグループをアクティブにします。
出力には `group_id` が含まれます。既存のグループに戻るには、`cccc groups` と
`cccc use <group_id>` を使ってください。`cccc attach .` を再実行すると、別のグループが作成されます。

画面では、エージェントランタイムで動く、またはエージェントランタイムに接続したメンバーをエージェントと呼びます。CLI では引き続き `cccc actor`
コマンドと `actor_id` などのフィールドを使います。グループに対応する
コマンドやフィールドの名前も、`cccc group` や `group_id` のままです。

## ステップ 3: 最初のエージェントを追加

```bash
cccc actor add assistant --runtime claude
```

グループのメンバー一覧で最初の内部用ではないエージェントが「foreman」（調整役）です。
そのエージェントを無効にしても、別のメンバーが自動的に foreman になることはありません。

CCCC はエージェントを起動するたびに CCCC MCP 連携を設定するため、この例でも
[対応ランタイム](../runtimes)に載っている他の CLI ランタイムでも、別途 `cccc setup`
を実行する必要はありません。例外は DeepSeek Harness で、初回起動の前に
`cccc setup --runtime deepseek` を一度実行してインストールします。

## ステップ 4: エージェントを起動

```bash
cccc group start
```

`group start` はグループ内の有効なエージェントを起動します。特定のエージェントだけを起動する場合は、次を使います。

```bash
cccc actor start assistant
```

`cccc actor list` で状態を確認できます。起動時に対話操作が必要な場合は、
[Web UI](#web-ui-を起動-任意)でそのエージェントのターミナルを開いてください。

## ステップ 5: メッセージを送信

```bash
cccc send "このプロジェクトを見て、何をするものかを説明し、最初に取り組む価値のある小さな改善を 1 つ提案してください。まだファイルは変更しないでください。" --to assistant
```

## ステップ 6: 応答を確認

グループに記録されたメッセージやその他のイベントを JSON で追跡します。

```bash
cccc tail -f
```

エージェントからの `chat.message` イベントを確認してください。
ネイティブターミナルの出力は Web UI で確認できます。
**Ctrl+C** で追跡を終了しても、エージェントは動き続けます。

`cccc inbox` は、エージェントの未読 Mail を読み取り、**既読として消費する**コマンドです。
応答の確認には `tail` または Web のチャットを使ってください。

## エージェントを追加

Codex のインストールとログインが済んでいれば、2 番目のエージェントを追加できます。

```bash
cccc actor add reviewer --runtime codex
cccc actor start reviewer
```

ステップ 5 の回答が届き、両方のエージェントが動いていることを確認します。
調整役の `assistant` にだけ次のメッセージを送り、`reviewer` への確認を任せます。

```bash
cccc send "ファイルは変更しないでください。関係するファイルのパスを reviewer に伝え、あなたの提案に対する反例を独自に探すよう頼んでください。返信を待って、提案のどこを残し、どこを変えたかを根拠とともに教えてください。" --to "@foreman"
```

もう一度 `cccc tail -f` を実行し、`assistant` の依頼、`reviewer` が示した根拠、
`assistant` の最終判断を確認します。検証の結果、元の提案がそのまま通ることもあります。

会話の切り替え後も担当者・成果・検証結果を追跡したい作業には、`tracked-send` を使います。

```bash
cccc tracked-send "機能を実装し、検証結果を添えて返信してください。" \
  --to assistant \
  --title "機能の実装" \
  --outcome "実装が完了し、検証結果が報告されている"
```

この複数行の例は Bash の行継続を使っています。PowerShell では 1 行で入力してください。

## メッセージに返信

`<event_id>` を、`tail` に表示された返信先メッセージの `id` に置き換えます。

```bash
cccc reply <event_id> "ありがとうございます。その内容でお願いします。"
cccc reply <event_id> "急ぎではない補足です" --to assistant --mode mail
```

Mail はエージェント宛てに使い、受信したエージェントを即座に起動・実行させません。

## グループと送信者の選択 {#group-と送信者の選択}

`cccc send` などのコマンドは、明示した `--group`、環境変数 `CCCC_GROUP_ID` の順に対象を決めます。
どちらも指定しなければ、CCCC 0.4.89 以降、グループのターミナル（Web UI の「ターミナル」）ではそこで選んだグループが対象です。開いた直後はそのターミナルが属するグループです。
通常のターミナルでは、同じ `CCCC_HOME` で共有する既定のグループを使います。

グループのターミナルで `cccc use`、`cccc attach`、`cccc group create` のいずれかを実行すると、そのターミナルの選択と共有の既定値が両方変わります。
`CCCC_GROUP_ID` でグループを指定している場合は、共有の既定値だけが変わります。
別のターミナルでグループを選んだり Web でグループを作成したりしても、開いているグループのターミナルの選択は変わりません。
対象は `cccc active` で確認できます。ディレクトリを移動するだけではグループは切り替わりません。

送信者は `--by` → `CCCC_ACTOR_ID` → `user` の順に決定します。
別のセッションがアクティブなグループを切り替えても、エージェントは自分のグループを保持します。

## よく使うコマンド

別のインスタンスに送信する場合は、`cccc connect` でアクセス可能なグループを調べ、
`cccc send --dst-instance ... --dst-group ...` を使います。
返信には、受信したメッセージのローカルイベント ID を使ってください。
Direct 接続を含む手順は[エージェント間の連携](../connect.md#agent-collaboration)を参照してください。

### グループの管理 {#group-の管理}

```bash
cccc groups                # 全グループを表示
cccc use <group_id>        # 対象のグループを選択
cccc active                # アクティブなグループを表示
cccc group show <group_id> # グループの情報を表示
cccc group start           # このグループの有効なエージェントを起動
cccc group stop            # このグループのエージェントを停止し、履歴は保持
```

### エージェントの管理 {#actor-の管理}

```bash
cccc actor list                  # エージェントを一覧表示
cccc actor add <id> --runtime <r> # エージェントを追加
cccc actor start <id>            # エージェントを起動
cccc actor stop <id>             # エージェントを停止
cccc actor restart <id>          # エージェントを再起動
cccc actor new-session <id>      # 新しいセッションで再起動
cccc actor remove <id>           # エージェントを削除
```

### メッセージ

```bash
cccc send "メッセージ"             # --to なし: 既定の宛先ポリシーを使用（初期値は foreman）
cccc send "メッセージ" --to assistant # 特定のエージェントに送信
cccc send "メッセージ" --to "@foreman"  # 調整役に送信
cccc send "メッセージ" --to "@all"      # 明示的な全員送信。通常のタスク割り当てとは別
cccc tracked-send "作業内容" --to assistant --title "タスク名" --outcome "完了条件"
cccc reply <event_id> "応答"       # メッセージに返信
cccc inbox --actor-id assistant   # エージェントの未読 Mail を読み取り、既読として消費
cccc tail -n 50                   # 最近のイベントを表示
cccc tail -f                      # 新しいイベントを追跡
cccc ledger search --by assistant # 送信者でイベントを検索
```

### daemon の操作

```bash
cccc daemon status              # 状態を確認
cccc daemon start               # 起動
cccc daemon stop                # daemon と、各グループの管理対象プロセスを停止
cccc daemon stop --keep-agents  # daemon だけを停止し、エージェントを維持
```

## Web UI を起動（任意） {#web-ui-を起動-任意}

別のターミナルで Web UI を起動します。

```bash
cccc web
```

サブコマンドなしの `cccc` も同じサービスを起動し、対話的なターミナルではこの起動用の
ステータスパネルも開きます。`cccc --headless` は `cccc web` と同じです。どちらも起動済みの
daemon を利用し、必要なら起動します。既定の設定では http://127.0.0.1:8848/ を開いてください。
アドレスやポートを変更している場合は、起動時に表示される URL を使います。
別のポートを指定するには `cccc web --port 9000` を使います。

## 環境変数

| 変数 | 既定値 | 説明 |
|------|--------|------|
| `CCCC_HOME` | `~/.cccc` | ランタイムデータの保存先 |
| `CCCC_WEB_PORT` | `8848` | 保存済みの設定や `--port` が優先されない場合の Web UI ポート |

同じグループやランタイム状態を使うコマンドでは、同じ `CCCC_HOME` を指定してください。
Web のアドレス・ポート設定と優先順位は[CLI リファレンス](/reference/cli#environment-variables)を参照してください。

## 作業を終える

**Ctrl+C** で `tail -f` を終了した後、現在のグループのエージェントを停止します。

```bash
cccc group stop
```

グループと記録済みの履歴は残ります。`cccc group start` でエージェントを再び起動できます。
他のグループの管理対象プロセスも含めてインスタンス全体を停止する場合は、`cccc daemon stop` を使います。

## トラブルシューティング

### daemon が起動しない

```bash
cccc daemon status
cccc doctor
```

停止している場合は `cccc daemon start` を実行してください。
応答しない場合は、表示されたエラーを確認してから停止・再起動を判断してください。
daemon の再起動は、各グループの管理対象プロセスを中断します。

### エージェントが応答しない

```bash
# エージェントの状態を確認
cccc actor list

# 記録されたエラーやメッセージを確認
cccc tail -n 50
```

Web UI のエージェントのターミナルで、ログイン・信頼確認・承認待ちを確認してください。
[ランタイム連携](../runtimes)も確認します。原因を解消した後、
`cccc actor start <actor_id>` で起動するか、必要なら
`cccc actor restart <actor_id>` で再起動してください。

### グループが見つからない {#group-が見つからない}

```bash
# 全グループを表示
cccc groups

# 既存のグループを選択
cccc use <group_id>
cccc active
```

ターミナルが想定どおりの `CCCC_HOME` を使っているか確認してください。
`attach` は、新しいグループを作る場合、または対象を明示して既存のグループにスコープを追加する場合に使います。

## 次のステップ

以下の関連ガイドは英語です。

- [CCCC の使いどころ](/guide/use-cases) — 5 つの使い方と、そのまま使えるメッセージ
- [CLI リファレンス](/reference/cli) — コマンドの詳細
- [IM ブリッジ](/guide/im-bridge/) — モバイルからのアクセス
