---
prev: false
next:
  text: 'CLI 快速入门'
  link: '/guide/getting-started/cli-zh'
---

# 上手

[English](./) | 简体中文

从零到两个智能体互相挑错，大约十分钟。

## 1. 要准备什么 {#what-you-need}

- **一台电脑**：Windows（x86-64）、Apple 芯片的 Mac（macOS 11 以上），或 x86-64 的 Linux（glibc 2.28 以上）。
- **一两个智能体命令行，装好并登录。** [Claude Code](https://docs.anthropic.com/en/docs/claude-code) 和 [Codex](https://github.com/openai/codex) 搭着用很合适，[还有很多家](../runtimes)也行。

CCCC 自己不需要数据库、Docker 或 Python，也不用注册账号。

CCCC 已经开着才来装的，装好并登录以后点**重新检测**。还是没找到，就等别的工作组忙完，退出 CCCC，新开一个终端，那条命令能用了，再从那里启动 `cccc`。

## 2. 安装 {#installation}

还留着 CCCC 0.3.x 的，[先看这一条](../faq#how-do-i-upgrade-from-an-older-version-0-3-x)（英文）。

macOS 或 Linux：

```bash
curl -fsSL https://chesterra.github.io/cccc/install.sh | sh
```

Windows，在 CMD 或 PowerShell 里：

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; Invoke-RestMethod 'https://chesterra.github.io/cccc/install.ps1' | Invoke-Expression"
```

用 pip、Docker、指定版本或自己编译，见英文页的 [Other ways to install](./#other-ways-to-install)。

## 3. 打开

**新开**一个终端，运行：

```bash
cccc
```

让它开着，用浏览器打开 [http://127.0.0.1:8848](http://127.0.0.1:8848)。在这台电脑上用，不需要密码。

提示找不到命令，就再开一个新终端。Ubuntu 或 Debian 可能会让你装一个也叫 `cccc` 的包，那是另一个软件，别装。

## 4. 让智能体进项目

1. 点侧边栏的**新建**，选项目目录，点**创建工作组**。一个工作组，就是一个项目的一间聊天室。
2. 页面会列出这台电脑上找到的智能体。点一位，就加入并启动。想有人复核，再点一位；只装了一家，就点它两次。第一位是领班。
3. 如果提示某位的终端要你处理，点过去看。多半是让你登录，或者确认信任这个目录。Claude Code 头一回还可能用红字警告 Bypass Permissions mode，光标停在 **No, exit**。同意它干活时不逐次问你，就选 **Yes, I accept**。
4. 两位都启动以后，在空聊天里点**互相复核**，看一眼它替你写好的话，再发出去。一位提一个改进，另一位专门挑错，最后领班在同一个聊天里告诉你留下了什么、为什么。那句话里写明了不改文件。

::: warning 交真活之前
CCCC 启动的智能体，多数可以不逐次问你，直接改文件、跑命令。先拿一个能恢复的项目试，比如放在 Git 里的。[每一家怎么启动、怎么改](../runtimes#autonomy-defaults)（英文）。
:::

<figure class="home-screens">
  <a href="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero.zh-CN.webp" title="看原尺寸的图"><picture><source media="(max-width: 600px)" srcset="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero-narrow.zh-CN.webp" width="1140" height="2331"><img src="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero.zh-CN.webp" alt="Claude Code 请 Codex 检查新加的退款按钮。Codex 发现连点两下会给客户退两次款，Claude Code 把它修好了。" width="1676" height="1168" loading="lazy"></picture></a>
  <figcaption>Codex 连点两下新按钮，发现会重复退款。界面是真的，对话是示例。</figcaption>
</figure>

智能体要你答复、或把一步交给你办的时候，会排在侧边栏最上面的**等你处理**里。

**不对劲？** `cccc doctor` 会告诉你找到了哪些智能体、安装哪里有问题；常见的情况在 [FAQ](../faq)（英文）。还是不行，就到 [GitHub](https://github.com/ChesterRa/cccc/issues) 或 [Discord](https://discord.gg/yeXCRxBjKj) 告诉我们。

**活干完了，聊天里却没有答复？** 有的智能体把结果写在自己的终端里就停了。别重新派活，在聊天里点名问一句：「登录那处改好了吗？把结果回到这里，不用重做。」下次需要答复，发新消息时点名，再点发送键旁边的小箭头，选**发送 + 回复**。默认从投递成功算起，约十五分钟还没回，CCCC 会提醒仍在线的智能体一次。

**连不上服务？** 如果需要代理，先在终端里设好 `HTTPS_PROXY`，再从那里启动 `cccc`。Codex 连 HTTPS 服务时，只设 `HTTP_PROXY` 不够。[只给一位设](../faq#agent-proxy)（英文）。

**额度用完了？** CCCC 启动的 Claude Code 和 Codex，可以在各自的命令行里换账号或换渠道，也可以用 cc-switch 这类工具。回来点这位成员的**重启**，通常能接着聊。换渠道前先确认新服务可以接收之前的对话。[要注意什么](../faq#switch-account-or-service)（英文）。

## 接下来

- 出门也能用：[把 CCCC 连到手机上](https://cccc.sh/zh#remote)
- [全在终端里做](./cli-zh)
- [把已经开着的会话接进来](../local-sessions)（英文）
- [适合拿它做什么](../use-cases)，每种都有一句能照抄的话（英文）

## 命令行版本太旧 {#update-your-cli}

提示某位的命令行太旧，就在运行 CCCC 的那台电脑上升级，再启动这一位。别的成员可以先干活。

| 命令行 | 至少要 | 怎么升 |
| --- | --- | --- |
| Claude Code | 2.1.259 | 运行 `claude update`。用 npm、Homebrew、WinGet 这类包管理器装的，[在那里升级](https://code.claude.com/docs/zh-CN/setup#update-claude-code)。 |
| OpenCode | 2.1.4 | 2 开头的，运行 `opencode upgrade`。1 开头的，用官方脚本[装第 2 版](https://opencode.ai/docs/)，会直接换掉旧的；包管理器装的，先在那里卸掉。[换了什么](https://opencode.ai/docs/migrate-v1/)（英文）。 |
| Pi | 1.1.0 | 包换了名字：卸掉 `@mariozechner/pi-coding-agent`，装 `@earendil-works/pi-coding-agent`。 |

升级后又说没找到它的命令，先在运行 CCCC 的电脑上新开一个终端试这条命令。能用的话，等别的工作组忙完，退出 CCCC，再从这个终端启动。
