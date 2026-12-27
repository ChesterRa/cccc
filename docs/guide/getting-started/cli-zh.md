# CLI 快速入门

通过命令行开始使用 CCCC。

[English](./cli) | 简体中文 | [日本語](./cli-ja)

## 开始之前

先按[安装指南](./index-zh#installation)安装 CCCC。本教程以 Claude Code 为例：
请先安装它的 CLI 并完成登录。如果 Claude 要求信任项目目录，可以提前在项目里确认，
也可以启动后在智能体的终端里确认（见第 4 步）。
如果已经配置好[其他受支持的 Runtime](../runtimes)，也可以改用它。

在终端中确认 CCCC 可用：

```bash
cccc --version
cccc doctor
```

`doctor` 会报告安装情况、检测到的 Runtime 和 daemon 状态。检测到 Runtime 不代表
已经完成供应商登录。此时 daemon 尚未运行也没有关系，下一步会启动它。

## 第 1 步：启动 daemon

```bash
cccc daemon start
cccc daemon status
```

如果已有兼容的 daemon 正在运行，`daemon start` 会复用它。
`attach`、`actor`、`send` 等命令都需要 daemon 已启动。

## 第 2 步：创建工作组

```bash
cd /path/to/your/project
cccc attach .
```

这会创建一个新工作组，将当前目录关联为它的项目工作区（称为“scope”），
并将它设为当前工作组。输出中包含 `group_id`。要回到已有工作组，请使用
`cccc groups` 和 `cccc use <group_id>`；再次执行 `cccc attach .` 会另建一个工作组。

界面中运行或接入智能体运行时的成员称为智能体；CLI 仍使用 `cccc actor` 命令和 `actor_id` 等字段。
工作组对应的命令和字段也保留原名，例如 `cccc group` 和 `group_id`。

## 第 3 步：添加第一个智能体 {#第-3-步-添加第一个-agent}

```bash
cccc actor add assistant --runtime claude
```

工作组成员列表中第一个非内部智能体是“foreman”（领班，负责协调工作）。
停用它不会自动把其他成员提升为领班。

CCCC 每次启动智能体时都会自动配置 CCCC MCP，所以本例和
[受支持的 Runtime](../runtimes) 里列出的其他 CLI Runtime 都不需要单独执行
`cccc setup`。例外是 DeepSeek Harness：首次启动前要执行一次
`cccc setup --runtime deepseek` 来安装。

## 第 4 步：启动智能体 {#第-4-步-启动-agent}

```bash
cccc group start
```

`group start` 会启动当前工作组中已启用的智能体。也可以只启动一个智能体：

```bash
cccc actor start assistant
```

用 `cccc actor list` 查看智能体状态。如果启动过程中需要交互确认，
请在 [Web UI](#启动-web-ui-可选) 中打开该智能体的终端。

## 第 5 步：发送消息

```bash
cccc send "看看这个项目，说说它是做什么的，再提一个最值得先做的小改进。先别改文件。" --to assistant
```

## 第 6 步：查看回复

以 JSON 形式持续查看工作组中记录的消息及其他事件：

```bash
cccc tail -f
```

关注智能体发出的 `chat.message` 事件。原生终端输出可在 Web UI 中查看。
按 **Ctrl+C** 结束查看，智能体会继续运行。

`cccc inbox` 用于读取并**消费**智能体的未读 Mail，将这批消息标为已读。
查看智能体的回复请使用 `tail` 或 Web 聊天界面。

## 添加更多智能体 {#添加更多-agent}

如果已安装 Codex 并完成登录，可以添加第二个智能体：

```bash
cccc actor add reviewer --runtime codex
cccc actor start reviewer
```

等 `assistant` 回答了第 5 步的问题，两位智能体都在运行时，只给领班 `assistant` 发一条消息，让它去请 `reviewer` 复核。

```bash
cccc send "只读，不改文件。请把相关文件的路径告诉 reviewer，让它独立查找反例，检验你的建议。等它回复后，用证据说明保留或修改了什么。" --to "@foreman"
```

再运行 `cccc tail -f`，看看 `assistant` 请对方核了什么、`reviewer` 找到了什么证据，以及 `assistant` 最后怎么判断。证据也可能支持原来的建议。

如果一项工作需要跨会话持续跟踪负责人、预期成果和完成证据，可以使用 `tracked-send`：

```bash
cccc tracked-send "请实现这个功能，并回复验证结果。" \
  --to assistant \
  --title "实现功能" \
  --outcome "功能已实现，并已报告验证结果"
```

这个多行示例使用 Bash 的续行语法。在 PowerShell 中，请将命令写在同一行。

## 回复消息

将 `<event_id>` 替换为 `tail` 中要回复的那条消息的 `id`：

```bash
cccc reply <event_id> "谢谢，这样可以。"
cccc reply <event_id> "不紧急的补充说明" --to assistant --mode mail
```

Mail 仅支持智能体收件人，不会立即触发对方执行。

## 选择工作组和发送者 {#选择-group-和发送者}

运行 `cccc send` 等命令时，优先使用显式指定的 `--group`，其次是环境变量
`CCCC_GROUP_ID`。两者都没指定时，从 CCCC 0.4.89 起，工作组的终端（网页里的「终端」）使用自己选中的工作组，刚打开时是本组。
普通终端使用同一 `CCCC_HOME` 下共用的默认工作组。

在工作组的终端里运行 `cccc use`、`cccc attach` 或 `cccc group create`，会同时更新本终端的选择和共用的默认工作组。
如果用 `CCCC_GROUP_ID` 指定了工作组，这些命令只更新共用的默认工作组。
在别处换组或在网页上新建工作组会改变共用的默认工作组，但不会影响已打开的工作组的终端。
可用 `cccc active` 查看命令的目标。仅切换目录不会切换工作组。

消息发送者按 `--by` → `CCCC_ACTOR_ID` → `user` 的顺序确定。
因此，即使其他会话切换了当前工作组，智能体仍使用自己的工作组。

## 常用命令

给其他实例发送消息时，先用 `cccc connect` 查找可访问的工作组，
再使用 `cccc send --dst-instance ... --dst-group ...`。
回复时使用收到的消息在本地的事件 ID。包括 Direct 连接在内的完整流程见
[智能体协作](../connect.md#agent-collaboration)。

### 工作组管理 {#group-管理}

```bash
cccc groups                # 列出所有工作组
cccc use <group_id>        # 选择工作组
cccc active                # 显示当前工作组
cccc group show <group_id> # 显示工作组信息
cccc group start           # 启动本组已启用的智能体
cccc group stop            # 停止本组智能体，保留历史
```

### 智能体管理 {#actor-管理}

```bash
cccc actor list                  # 列出智能体
cccc actor add <id> --runtime <r> # 添加智能体
cccc actor start <id>            # 启动智能体
cccc actor stop <id>             # 停止智能体
cccc actor restart <id>          # 重启智能体
cccc actor new-session <id>      # 以新会话重启智能体
cccc actor remove <id>           # 移除智能体
```

### 消息

```bash
cccc send "消息"                   # 未指定 --to：使用默认收件策略（初始为 foreman）
cccc send "消息" --to assistant    # 发给指定智能体
cccc send "消息" --to "@foreman"     # 发给领班
cccc send "消息" --to "@all"         # 显式广播，不是默认的任务分派方式
cccc tracked-send "工作内容" --to assistant --title "任务标题" --outcome "完成标准"
cccc reply <event_id> "回复内容"    # 回复消息
cccc inbox --actor-id assistant   # 读取并消费智能体的未读 Mail
cccc tail -n 50                   # 最近的事件
cccc tail -f                      # 持续查看新事件
cccc ledger search --by assistant # 按发送者搜索事件
```

### daemon 控制

```bash
cccc daemon status              # 检查状态
cccc daemon start               # 启动 daemon
cccc daemon stop                # 停止 daemon 及其管理的各组进程
cccc daemon stop --keep-agents  # 只停 daemon，智能体继续运行
```

## 启动 Web UI（可选） {#启动-web-ui-可选}

在另一个终端中启动 Web UI：

```bash
cccc web
```

不带子命令的 `cccc` 启动同样的服务；在交互式终端里，它还会为本次启动打开一个状态面板。
`cccc --headless` 与 `cccc web` 完全相同。两者都会复用已运行的 daemon，需要时则自动启动它。
默认配置下访问 http://127.0.0.1:8848/；如果已修改监听地址或端口，
请使用启动时显示的地址。可以用 `cccc web --port 9000` 指定其他端口。

## 环境变量

| 变量 | 默认值 | 说明 |
|------|--------|------|
| `CCCC_HOME` | `~/.cccc` | 运行数据目录 |
| `CCCC_WEB_PORT` | `8848` | 没有优先级更高的已保存设置或 `--port` 时使用的 Web UI 端口 |

需要共享工作组和运行状态的命令应使用同一个 `CCCC_HOME`。
完整的 Web 监听选项及优先级见 [CLI 参考](/reference/cli#environment-variables)。

## 结束工作

按 **Ctrl+C** 退出 `tail -f` 后，停止当前工作组的智能体：

```bash
cccc group stop
```

工作组和已记录的历史会保留。用 `cccc group start` 可以重新启动这些智能体。
若要停止整个实例，包括其他工作组的托管进程，请使用 `cccc daemon stop`。

## 排查问题

### daemon 无法启动

```bash
cccc daemon status
cccc doctor
```

如果 daemon 已停止，执行 `cccc daemon start`。
如果它没有响应，先查看报错，再决定是否停止并重启；重启 daemon 会中断各工作组的托管进程。

### 智能体没有回复 {#agent-没有回复}

```bash
# 检查智能体状态
cccc actor list

# 查看记录的错误和消息
cccc tail -n 50
```

在 Web UI 的智能体终端中检查是否有登录、信任或工具审批提示，
并确认[对应 Runtime 的配置](../runtimes)。修正原因后，可以用
`cccc actor start <actor_id>` 再次启动，必要时用 `cccc actor restart <actor_id>` 重启。

### 找不到工作组 {#找不到-group}

```bash
# 列出所有工作组
cccc groups

# 选择已有工作组
cccc use <group_id>
cccc active
```

确认当前终端使用了预期的 `CCCC_HOME`。
需要创建新工作组，或明确指定已有工作组以附加 scope 时，才使用 `attach`。

## 后续阅读

以下相关指南为英文。

- [适合拿 CCCC 做什么](/guide/use-cases) — 五种用法，每种都有一句能照抄的话
- [CLI 参考](/reference/cli) — 完整命令说明
- [IM 桥接](/guide/im-bridge/) — 配置移动端访问
