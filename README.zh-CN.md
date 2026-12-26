<div align="center">

# CCCC

### 像群聊一样指挥你的编码智能体

一个写，一个专门挑毛病，你来拿主意。CCCC 把 Claude Code、Codex 和你手上的其他编码智能体放进同一个聊天，就跑在你自己的电脑上。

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

<a href="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero.webp" title="打开完整大小的图片"><picture><source media="(max-width: 600px)" srcset="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero-narrow.webp"><img src="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero.webp" alt="Claude Code 请 Codex 检查新做的退款按钮，Codex 发现快速点两下会给客户退两次款，Claude Code 随即修好；手机上只剩一个问题等你回答" width="100%"></picture></a>

<sub>Codex 把新按钮连点两下，查出多退了一次款。真实界面（英文），示例对话。</sub>

</div>

## 你会得到什么

- **多一双眼睛。** 不同厂家的智能体在同一个聊天里干活、互相检查。谁查了什么、查出了什么，你都看得见。
- **等你的事，归在一处。** 需要你答复的请求集中在**待你答复**，电脑、手机上都能答。
- **就用你手上的智能体。** Claude Code、Codex、GitHub Copilot、OpenCode、Kimi Code、Grok Build、Antigravity、Qoder、Cline、Amp，还有[另外十种命令行智能体](https://chesterra.github.io/cccc/guide/runtimes)，都用你自己的账号登录。已经开着的 Claude Code、Codex、Pi、OMP 或 OpenCode 会话，也能接进来。
- **有据可查。** 消息、任务和附件跟着工作组留下来，重启也在；哪件事答了、哪件还没答，看得见。
- **跑在自己电脑上，在外面也连得回来。** CCCC 在你自己的机器上运行，数据放在 `~/.cccc/`，不进你的代码仓库，不用注册账户。想在外面用手机打开时，再关联一个：[设置步骤（英文）](https://chesterra.github.io/cccc/guide/getting-started/web#_6-open-cccc-from-your-phone)。
- **不止一个入口。** 终端状态面板、命令行、MCP 工具，还能接 Telegram、Slack、Discord 等聊天软件。照看所有工作组的助手 Chet，打字、说话都行。CCCC Connect 把不同电脑、不同团队的工作组连起来。

## 安装

一条命令，不需要数据库、Docker 或 Rust 工具链。

```bash
# macOS / Linux
curl -fsSL https://chesterra.github.io/cccc/install.sh | sh

# Windows CMD 或 PowerShell
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; Invoke-RestMethod 'https://chesterra.github.io/cccc/install.ps1' | Invoke-Expression"

# 或者用 pip：平台 wheel 中是同一个原生可执行文件
python -m pip install -U "cccc-pair>=0.4.36"
```

CCCC 支持 Linux x86-64（glibc 2.28+）、Apple Silicon macOS 11+ 和 Windows x86-64。新开一个终端，用下面的命令启动：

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
