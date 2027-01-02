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

<a href="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero.zh-CN.webp" title="打开完整大小的图片"><picture><source media="(max-width: 600px)" srcset="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero-narrow.zh-CN.webp"><img src="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero.zh-CN.webp" alt="Claude Code 请 Codex 检查新做的退款按钮，Codex 发现快速点两下会给客户退两次款，Claude Code 随即修好；手机上只剩一个问题等你回答" width="100%"></picture></a>

<sub>Codex 把新按钮连点两下，查出多退了一次款。真实界面，示例对话。</sub>

</div>

## 你会得到什么

- **多一双眼睛。** 不同厂家的智能体在同一个聊天里干活、互相检查。谁查了什么、查出了什么，你都看得见。
- **等你的事，归在一处。** 需要你答复的请求和交给你办的步骤，都集中在**等你处理**，电脑、手机上都能办。
- **你不在，有人替你答。** 打开**无人值守**，各个工作组新发给你的消息也会交给 Chet，它是所有工作组共用的助手，能定的就替你定。[它答了就算定了，也可能判断错（英文说明）](https://chesterra.github.io/cccc/guide/web-ui#unattended-mode)。
- **就用你手上的智能体。** Claude Code、Codex、GitHub Copilot、OpenCode、Kimi Code、Grok Build、Antigravity、Qoder、Cline、Amp，还有[另外十种命令行智能体](https://chesterra.github.io/cccc/guide/runtimes)，都用你自己的账号登录。已经开着的 Claude Code、Codex、Pi、OMP 或 OpenCode 会话，也能接进来。
- **有据可查。** 消息、任务和附件跟着工作组留下来，重启也在；哪件事答了、哪件还没答，看得见。
- **跑在自己电脑上，在外面也连得回来。** CCCC 在你自己的机器上运行，数据放在 `~/.cccc/`，不进你的代码仓库，不用注册账户。想在外面用手机打开时，再关联一个：[设置步骤（英文）](https://chesterra.github.io/cccc/guide/getting-started/web#_6-open-cccc-from-your-phone)。
- **不止一个入口。** 终端状态面板、命令行、MCP 工具，还能接 Telegram、Slack、Discord 等聊天软件。也可以直接找 Chet，打字、说话都行。CCCC Connect 把不同电脑、不同团队的工作组连起来。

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

先装好至少一个智能体命令行，比如 Claude Code 或 Codex，并登录。然后在 Web 界面里：

1. 点**新建**，选项目目录，点**创建工作组**。
2. 点两位智能体。点谁，谁就加入并启动，头一位当领班。只装了一家，就点它两次。
3. 两位都启动以后，点**互相复核**，看一眼替你写好的话，再发出去。也可以直接写你自己的话。

多数智能体启动时不会逐次问你批不批准，所以先拿一个能恢复的项目试，再看看[每一家是怎么启动的](https://chesterra.github.io/cccc/guide/runtimes#autonomy-defaults)。[一步一步来](https://chesterra.github.io/cccc/guide/getting-started/index-zh) · [适合拿它做什么](https://chesterra.github.io/cccc/guide/use-cases)

**用终端也行**，CCCC 要开着（[命令行指南](https://chesterra.github.io/cccc/guide/getting-started/cli-zh)）：

```bash
cd /path/to/your/repo
cccc attach .                                # 为当前文件夹创建工作组
cccc actor add lead --runtime claude         # 第一个智能体成为领班
cccc actor add implementer --runtime codex   # 协作者
cccc group start
cccc send "Read only. Pick one small improvement. Ask implementer to challenge it with evidence. Wait for the reply, then tell me what you kept or changed and why." --to "@foreman"
```

**已经开着一个会话？** Claude Code、Codex、Pi、OMP 和 OpenCode 的会话也能加入工作组（实验功能）。账号、批准和终端都还归原来的应用，见[原生会话指南](https://chesterra.github.io/cccc/guide/local-sessions)。

## 了解更多

文档站目前以英文为主。

- [Web UI 指南](https://chesterra.github.io/cccc/guide/web-ui)：消息、等你处理、Chet、通知、远程访问和安全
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
