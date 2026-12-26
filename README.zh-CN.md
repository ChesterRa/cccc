<div align="center">

# CCCC

### 像群聊一样指挥你的编码智能体

Claude Code、Codex 等智能体在同一个工作组里分工、互相审查，每条消息都有记录。需要你回答的问题，智能体可以集中放进**待你答复**。

[![PyPI](https://img.shields.io/pypi/v/cccc-pair?label=PyPI&color=232425)](https://pypi.org/project/cccc-pair/)
[![Rust 1.91+](https://img.shields.io/badge/Rust-1.91%2B-232425?logo=rust&logoColor=white)](https://github.com/ChesterRa/cccc/blob/main/Cargo.toml)
[![License](https://img.shields.io/badge/license-Apache--2.0-232425)](https://github.com/ChesterRa/cccc/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-online-232425)](https://chesterra.github.io/cccc/)
[![Discord](https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white)](https://discord.gg/yeXCRxBjKj)

[English](https://github.com/ChesterRa/cccc/blob/main/README.md) | **中文** | [日本語](https://github.com/ChesterRa/cccc/blob/main/README.ja.md)

[官网](https://cccc.sh/zh) · [文档](https://chesterra.github.io/cccc/) · [为什么用 CCCC？](https://chesterra.github.io/cccc/guide/faq#how-does-cccc-compare-to-native-agent-teams-and-other-tools) · [Discord](https://discord.gg/yeXCRxBjKj)

</div>

---

<div align="center">

<a href="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/overview.webp" title="打开完整的 CCCC 桌面界面截图"><img src="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/overview.webp" alt="CCCC 桌面工作组里的任务委派、成员复核和评审附件" width="74%" align="top"></a>
&nbsp;
<a href="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/iphone.webp" title="打开完整的 CCCC 移动端界面截图"><img src="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/iphone.webp" alt="CCCC 手机界面的待答问题和可选答案" width="20%" align="top"></a>

<sub>英文界面 · 示例数据</sub>

</div>

## CCCC 能做什么

- **一个工作组，一份记录。** 消息和事件写进工作组的只追加账本，任务和共享上下文也一起保存，重启后工作还在。
- **投递方式明确。** 发送（Send）会尽快提醒收件人，发送 + 回复（Send + Reply）还会跟踪回复，邮件（Mail）留在智能体的收件箱里，不打断它；投递、已读和回复分别作为独立的事实记录。
- **用自己的会话，或交给 CCCC。** 把你已经在运行的 Claude Code、Codex、Pi、OMP 和 OpenCode 会话接进来，或者让 CCCC 在多种 CLI 和 Web 运行时上运行智能体，两种都能在同一个工作组里协作。
- **要你决定的事，集中等你。** 需要你回答的问题集中在**待你答复**里，在电脑或手机上的 Web UI 中直接作答。
- **人在外面，手机连回自己的电脑。** 关联 CCCC 账户并开启远程访问，运行 CCCC 的这台电脑就有自己的 HTTPS 网址。用手机就能看工作组、答问题、派活。不关联也不影响本机使用。[设置步骤（英文）](https://chesterra.github.io/cccc/guide/getting-started/web#_6-open-cccc-from-your-phone)。
- **一个 daemon，多个入口。** Web UI、终端状态面板、CLI、MCP 工具和 IM 桥接共享同一份状态；IM 桥接在工作组和 Telegram、Slack、Discord 等聊天之间收发消息。全局助手 Chet 可以打字，也可以语音对话；CCCC Connect 跨机器、跨团队连接工作组。
- **本地优先。** 运行时状态保存在 `CCCC_HOME`（默认 `~/.cccc/`），不在你的代码仓库里。一条安装命令，无需 Rust 工具链、数据库服务器、消息队列或 Docker。

## 安装

```bash
# macOS / Linux
curl -fsSL https://chesterra.github.io/cccc/install.sh | sh

# Windows CMD 或 PowerShell
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; Invoke-RestMethod 'https://chesterra.github.io/cccc/install.ps1' | Invoke-Expression"

# 或者用 pip：平台 wheel 中是同一个原生可执行文件
python -m pip install -U "cccc-pair>=0.4.36"
```

CCCC 支持 Linux x86-64（glibc 2.28+）、Apple Silicon macOS 11+ 和 Windows x86-64。用下面的命令启动：

```bash
cccc
```

它会启动 daemon 和 Web UI。打开 **http://127.0.0.1:8848**，本机使用无需密码。让其他机器访问 Web UI 之前，先在**设置与更多 → 全部设置 → 整个实例 → Web 访问**中创建**管理员访问令牌**；公网访问请使用 HTTPS。

升级：用安装脚本装的，运行 `cccc update`；用 pip 装的，先运行 `cccc daemon stop` 并关掉前台运行的 `cccc`，再运行一次上面的 pip 命令，详见[升级步骤](https://chesterra.github.io/cccc/guide/operations#upgrade)。Docker、从源码构建和从 0.3.x 迁移见[入门指南](https://chesterra.github.io/cccc/guide/getting-started/)。

## 上手

**接入你已经在运行的会话**（实验功能）。每个应用启用一次：在 `cccc` 状态面板中输入 `/setup`，或运行 `cccc sessions enable --runtime codex`（或 `claude`、`pi`、`opencode`）。然后按[原生会话指南](https://chesterra.github.io/cccc/guide/local-sessions)里各应用的步骤在应用中加载接入，再在 Web UI 中点**添加智能体**，把**运行方式**选为**原生会话**。应用保留自己的账号、审批和终端。指南里也写了最低版本要求和 Codex 需要的设置。

**让 CCCC 运行智能体。** 先安装并登录要用的智能体 CLI。在 Web UI 中点侧边栏的**新建**，选择项目目录后点**创建工作组**；再点要用的智能体，点一下就加入并启动，然后在**消息**里输入内容。**更多选项…** 打开完整表单。也可以在终端里操作，前提是 CCCC 正在运行：

```bash
cd /path/to/your/repo
cccc attach .                                # 为当前文件夹创建工作组
cccc actor add lead --runtime claude         # 第一个智能体成为领班
cccc actor add implementer --runtime codex   # 协作者
cccc group start
cccc send "Read only. Pick one small improvement. Ask implementer to challenge it with evidence. Wait for the reply, then tell me what you kept or changed and why." --to "@foreman"
```

许多运行时启动时会跳过审批提示，把敏感工作交给智能体之前，请先检查它的启动命令。详细步骤：[Web UI](https://chesterra.github.io/cccc/guide/getting-started/web) · [命令行（中文）](https://chesterra.github.io/cccc/guide/getting-started/cli-zh) · [支持的运行时](https://chesterra.github.io/cccc/guide/runtimes)

## 了解更多

文档站目前以英文为主。

- [Web UI 指南](https://chesterra.github.io/cccc/guide/web-ui)：消息、待你答复、Chet、通知、远程访问和安全
- [使用场景](https://chesterra.github.io/cccc/guide/use-cases)和[最佳实践](https://chesterra.github.io/cccc/guide/best-practices)
- [IM 桥接](https://chesterra.github.io/cccc/guide/im-bridge/)和 [CCCC Connect](https://chesterra.github.io/cccc/guide/connect)
- [CLI 参考](https://chesterra.github.io/cccc/reference/cli)和[架构](https://chesterra.github.io/cccc/reference/architecture)（含 MCP 工具）
- [SDK](https://github.com/ChesterRa/cccc-sdk)：连接运行中 `cccc` 的 Python、TypeScript 和 Rust 客户端
- [常见问题](https://chesterra.github.io/cccc/guide/faq)和[运维手册](https://chesterra.github.io/cccc/guide/operations)
- [最新发布说明](https://github.com/ChesterRa/cccc/releases/latest)和[全部版本](https://chesterra.github.io/cccc/release/)

## 社区与贡献

欢迎加入 [Discord](https://discord.gg/yeXCRxBjKj) 或 [Telegram](https://t.me/ccccpair)；问题和建议请提交到 [GitHub Issues](https://github.com/ChesterRa/cccc/issues)。安全漏洞请按 [SECURITY.md](https://github.com/ChesterRa/cccc/blob/main/SECURITY.md) 的说明报告。参与贡献请看 [CONTRIBUTING.md](https://github.com/ChesterRa/cccc/blob/main/CONTRIBUTING.md)。

## 许可证

[Apache-2.0](https://github.com/ChesterRa/cccc/blob/main/LICENSE)
