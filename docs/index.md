---
layout: home

hero:
  name: CCCC
  text: Coordinate your coding agents like a group chat
  tagline: "Claude Code, Codex and other agents share one Group: they split the work, review each other, and every message stays on the record. Questions that need your answer and steps handed to you collect under Waiting for you. With Unattended on, Chet can answer new questions for you."
  image:
    src: /logo.svg
    alt: CCCC
  actions:
    - theme: brand
      text: Get started
      link: /guide/getting-started/
    - theme: alt
      text: Supported runtimes
      link: /guide/runtimes
    - theme: alt
      text: Website
      link: https://cccc.sh/en

features:
  - title: Install and start
    details: Install with one command, run <code>cccc</code>, and open the Web UI at http://127.0.0.1:8848.
    link: /guide/getting-started/
    linkText: Getting Started
  - title: Connect the sessions you already run
    details: Bring running Claude Code, Codex, Pi, OMP and OpenCode sessions into a Group. Each app keeps its account, approvals and terminal. Experimental.
    link: /guide/local-sessions
    linkText: Native sessions
  - title: Let CCCC run agents
    details: Create a Group for a project, add agents on the runtimes you have installed, and start them together.
    link: /guide/getting-started/web
    linkText: Web UI quick start
  - title: From your phone or IM
    details: Give this computer a fixed address and open CCCC on your phone, or bring a Group's messages to Telegram, Slack, Discord and other chats.
    link: /guide/faq#how-do-i-access-cccc-from-my-phone
    linkText: Access from a phone
  - title: Link several instances
    details: CCCC Connect carries messages, replies and small files between selected Groups on different instances.
    link: /guide/connect
    linkText: CCCC Connect
  - title: Reference and SDK
    details: CLI commands, the MCP tools agents use, and Python, TypeScript and Rust clients for a running CCCC.
    link: /reference/cli
    linkText: CLI reference
---

<figure class="home-screens">
  <a href="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero.webp" title="Open the picture at full size"><picture><source media="(max-width: 600px)" srcset="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero-narrow.webp" width="1140" height="2331"><img src="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero.webp" alt="Claude Code asks Codex to check a new refund button. Codex finds that two quick clicks refund the customer twice, and Claude Code fixes it. On a phone, one question waits for an answer." width="1676" height="1168" loading="lazy"></picture></a>
  <figcaption>Codex clicks the new button twice and finds a double refund. Real interface, example conversation.</figcaption>
</figure>
