# Docker Deployment

Run CCCC in a Docker container — ideal for servers, teams, and reproducible environments.

The default `docker/Dockerfile` and `docker/docker-compose.yml` build the same
Rust-only product exposed by the website installer and native pip wheel. There
is no parallel Python image or engine selector.

## AI-Assisted Deployment

Copy the prompt below and paste it to any AI assistant — it will guide you through the entire deployment interactively.

::: details Click to copy AI deployment prompt

```text
You are a deployment assistant for CCCC (Multi-Agent Collaboration Kernel).
Guide the user step-by-step through Docker deployment. Ask questions interactively, don't dump all steps at once.

## What you're deploying
CCCC is a multi-agent collaboration hub. The Docker image includes the native
CCCC executable, Node.js 24, and pre-installed AI agent CLIs (Claude Code,
Codex CLI, Factory CLI).

## Step 1: Get the source code
Ask: "Do you already have the CCCC repo cloned? If yes, what's the path?"
If no:
  git clone https://github.com/ChesterRa/cccc && cd cccc

## Step 2: Build the image
  docker build -f docker/Dockerfile -t cccc .
Note: multi-stage build — first compiles Web UI (Node.js), then the native Rust product.
If build fails, check: Docker version >= 20.10, sufficient disk space, network access to npm/crates.io.

## Step 3: Collect user config
Ask each one individually:
1. "What port do you want the Web UI on? (default: 8848)"
2. "Where are your project files? (absolute path, will be mounted to /workspace)"
3. "Which AI providers will you use, and which environment variable names will you configure?"
4. "Will this stay localhost-only until you create an Admin Access Token in Web Access?"
Do not ask the user to paste credentials into this conversation. Have them set
and export the needed variables privately in their own shell.

## Step 4: Run the container
Build the docker run command from the user's answers:
  docker run -d \
    -p 127.0.0.1:{port}:8848 \
    -v cccc-data:/data \
    -v cccc-home:/home/cccc \
    -v {project_path}:/workspace \
    -e {CREDENTIAL_ENV} \
    --name cccc \
    cccc
Replace {CREDENTIAL_ENV} with a variable name and repeat -e for each one needed.
Do not include credential values in the command. For Claude Code, use one of:
- CLAUDE_CODE_OAUTH_TOKEN: a Claude subscription. The user creates it with `claude setup-token`.
- ANTHROPIC_AUTH_TOKEN and ANTHROPIC_BASE_URL: an LLM gateway.
- ANTHROPIC_API_KEY: a Claude Console key. The user also runs `docker exec -it cccc claude` once to approve it.
For Claude Code without any of these, omit its -e options and have the user sign in once with `docker exec -it cccc claude`.

## Step 5: Verify
Run these and report results:
  docker logs cccc
  docker exec cccc cccc doctor
For Codex with an API key, have the user export OPENAI_API_KEY privately, then run once:
  printenv OPENAI_API_KEY | docker exec -i cccc codex login --with-api-key
Finally, have the user add an agent in the Web UI, send it a message and check that it replies.

## Troubleshooting knowledge (use when relevant, don't preemptively dump):
- "cannot be used with root/sudo privileges": The Dockerfile uses a non-root `cccc` user. Ensure using the latest Dockerfile.
- Volume permission errors after upgrading: `docker run --rm -v cccc-data:/data python:3.14-slim chown -R 1000:1000 /data`
- Claude CLI onboarding already pre-configured via: `{"hasCompletedOnboarding":true}` in /home/cccc/.claude.json
- The cccc-home volume retains files saved under /home/cccc, including sign-ins, local CLI state and project trust. Reuse it only for the same trusted deployment. It does not import an old container's files.
- Check runtime CLIs: `docker exec cccc claude --version` / `codex --version`

## Optional: Docker Compose
If user prefers Compose, point them to the bundled docker/docker-compose.yml:
  cp docker/.env.example docker/.env
  # In docker/.env, set WORKSPACE_PATH to a project directory that excludes docker/.env. Set the port and proxy as needed.
  # Check which provider variables Compose passes, including any from the launching shell.
  # Complete the provider setup above and create an Admin Access Token before exposing the Web UI.
  docker volume create cccc-data
  # From project root:
  docker compose --env-file docker/.env -f docker/docker-compose.yml up -d --build
  # Or from docker directory:
  cd docker && docker compose up -d --build

## Key environment variables reference:
| Variable | Default | Description |
|----------|---------|-------------|
| CCCC_HOME | /data | Data directory |
| CCCC_WEB_HOST | 0.0.0.0 | Web bind address inside the container |
| CCCC_WEB_PORT | 8848 | Web port |
| CCCC_DAEMON_TRANSPORT | tcp | IPC transport |
| CCCC_DAEMON_HOST | 127.0.0.1 | Daemon bind address |
| CCCC_DAEMON_PORT | 9765 | Daemon IPC port |
| CLAUDE_CODE_OAUTH_TOKEN | (none) | Claude subscription token for Claude Code |
| ANTHROPIC_AUTH_TOKEN | (none) | LLM gateway token for Claude Code |
| ANTHROPIC_BASE_URL | (none) | LLM gateway address for Claude Code |
| ANTHROPIC_API_KEY | (none) | Claude Console key for Claude Code |

## Tone: concise, practical, one step at a time. Confirm each step succeeds before moving on.
```

:::

## Prerequisites

- [Docker](https://docs.docker.com/get-docker/) installed (20.10+)
- A sign-in for at least one agent CLI: a subscription, an API key or an LLM gateway

## Quick Start

### 1. Build the Image

```bash
git clone https://github.com/ChesterRa/cccc
cd cccc
docker build -f docker/Dockerfile -t cccc .
```

::: tip Build Context
The build uses a multi-stage approach: first it compiles the Web UI with Node.js,
then it embeds that bundle in the native Rust executable. The final image does
not contain the CCCC Python product.
:::

### 2. Run the Container

For a Claude subscription, create a token with `claude setup-token` and export it
as `CLAUDE_CODE_OAUTH_TOKEN` in your shell before running this example. Docker
passes its value by name; the command need not contain the credential. For other
sign-ins, see [Sign in to the agent CLIs](#sign-in-to-the-agent-clis).

```bash
docker run -d \
  --init \
  -p 127.0.0.1:8848:8848 \
  -v cccc-data:/data \
  -v cccc-home:/home/cccc \
  -v /path/to/your/projects:/workspace \
  -e CLAUDE_CODE_OAUTH_TOKEN \
  --name cccc \
  cccc
```

Open `http://localhost:8848` in your browser. If the page asks for a one-time code, run
`docker exec cccc cat /data/web_bootstrap_token` on the Docker host. Enter a user label
and that code, create the **Admin Access Token**, and save it for future sign-ins.
If the workbench opens directly, create the token in **Settings > This instance > Web Access**.

The image includes Chromium, the required shared libraries, and `Xvfb` for
projected browser surfaces such as NotebookLM sign-in and Presentation browser
sessions. `x11vnc` enables the VNC-backed Browser view. The container permits
the non-loopback internal listener needed for port publishing, but protected
APIs still require first-admin bootstrap; keep the host port bound to
`127.0.0.1` until an Admin Access Token exists.

### 3. Verify

```bash
# Check container is running
docker logs cccc

# Health check
docker exec cccc cccc doctor
```

Then add an agent in the Web UI, send it a message and check that it replies.

## Configuration

### Environment Variables

| Variable | Default | Description |
|----------|---------|-------------|
| `CCCC_HOME` | `/data` | Data directory (groups, ledger, config) |
| `CCCC_WEB_HOST` | `0.0.0.0` | Web server bind address inside the container |
| `CCCC_WEB_PORT` | `8848` | Web server port |
| `CCCC_DAEMON_TRANSPORT` | `tcp` | Daemon IPC transport (`tcp` or `unix`) |
| `CCCC_DAEMON_HOST` | `127.0.0.1` | Daemon bind address |
| `CCCC_DAEMON_PORT` | `9765` | Daemon IPC port |
| `CLAUDE_CODE_OAUTH_TOKEN` | _(none)_ | Claude subscription token for Claude Code |
| `ANTHROPIC_AUTH_TOKEN` | _(none)_ | LLM gateway token for Claude Code |
| `ANTHROPIC_BASE_URL` | _(none)_ | LLM gateway address for Claude Code; used only together with a token |
| `ANTHROPIC_API_KEY` | _(none)_ | Claude Console key for Claude Code, once approved |

### Sign in to the Agent CLIs

**Claude Code** agents use the variables above when nothing more specific is set.
An agent's own environment variables, its Profile and the Claude settings files
come first; if one of them sets a credential or an address, none of the
container's provider variables are used. Model variables such as
`ANTHROPIC_MODEL` are passed along with the credential.

- Subscription: `CLAUDE_CODE_OAUTH_TOKEN`, created with `claude setup-token`.
- LLM gateway: `ANTHROPIC_AUTH_TOKEN` and `ANTHROPIC_BASE_URL`.
- Console API key: `ANTHROPIC_API_KEY`. Claude Code asks for approval the first
  time, so also run `docker exec -it cccc claude` once.
- No variable: run `docker exec -it cccc claude` once and sign in there.

**Codex** signs in with its own command. To use an API key, export
`OPENAI_API_KEY` in your shell and run this once:

```bash
printenv OPENAI_API_KEY | docker exec -i cccc codex login --with-api-key
```

For a custom endpoint, set `openai_base_url` in `/home/cccc/.codex/config.toml`. Compose still
passes `OPENAI_BASE_URL` to the container, but Codex does not read it, and since 0.4.36 CCCC no longer
turns it into a Codex setting.

### Volume Mounts

| Container Path | Purpose |
|---------------|---------|
| `/data` | Persistent CCCC state (groups, ledger, daemon config) |
| `/home/cccc` | Agent CLI sign-ins, settings, conversations and project trust |
| `/workspace` | Project files for agents to work on |

::: warning Protect Your Data
Mount `/data` and `/home/cccc` to named volumes. Replacing the container, as an
update does, discards everything that is not in a volume. Use one `cccc-home`
volume per trusted deployment.
:::

A container that ran without the `cccc-home` volume keeps its sign-ins and
conversations only inside itself, and signing in again does not bring the
conversations back. Copy them once, after `docker stop cccc` and before you
remove that container:

```bash
docker volume create cccc-home
docker cp -a cccc:/home/cccc/. - | docker run --rm -i \
  -v cccc-home:/home/cccc --entrypoint tar cccc -xf - -C /home/cccc
```

## Advanced Usage

### Daemon IPC Stays Local

Do not publish the daemon IPC port. It has no authentication, and the daemon
rejects `CCCC_DAEMON_HOST=0.0.0.0` and every other non-loopback address.
Remote integrations must use the authenticated Web API; container-local
diagnostics can use `docker exec`.

Projected browser sessions now default to a headed browser for better site compatibility. In server/container environments without a native display, CCCC uses its own `Xvfb` display automatically. The image also includes `x11vnc` so embedded browser panels can use the VNC-backed viewer when the browser is running on that CCCC-owned display, while delivery and automation still use the daemon-owned CDP session. CCCC does not attach VNC to an inherited host desktop display; those sessions use the CDP screencast fallback instead. The VNC endpoint is localhost-only inside the container and is intended for trusted single-user deployments; browser access from CCCC Web is proxied through the authenticated WebSocket route. If you use projected browser features heavily and see Chromium renderer crashes inside the container, add `--ipc=host` to the `docker run` command. Playwright's Docker guidance recommends a larger shared-memory budget for Chromium workloads.

### Run with Docker Compose

The repo ships a ready-to-use `docker/docker-compose.yml`. First copy and edit the env file:

```bash
cp docker/.env.example docker/.env
# In docker/.env, set WORKSPACE_PATH (required) and the sign-in variables you need.
# Create an Admin Access Token in Web Access before non-local exposure.
```

Create the data volume (required on first run, as the compose file uses `external: true`):

```bash
docker volume create cccc-data
```

Then choose either way to start:

```bash
# Option A: Run from project root (recommended)
docker compose --env-file docker/.env -f docker/docker-compose.yml up -d --build

# Option B: Run from docker directory
cd docker
docker compose up -d --build
```

::: info First Run vs Update
`--build` builds the image from source. On subsequent runs, you can omit it if the image hasn't changed — `docker compose up -d` will reuse the existing image.
:::

The `.env` file controls ports, the workspace path, sign-in variables and the build-time proxy. See `docker/.env.example` for all options. A variable set in the shell that runs Compose takes precedence over `.env`. Do not use the `docker` directory as the workspace: agents could read `docker/.env`.

The bundled Compose file already enables `init: true`, which helps reap short-lived browser helper processes cleanly.

::: tip Build Behind a Proxy
Set `HTTP_PROXY` and `HTTPS_PROXY` in `.env` to pass proxy settings during
`docker compose build`. Build-time downloads include npm packages, Rust crates,
OS packages, and the bundled agent CLIs.
:::

#### Daily Operations

```bash
# Update deployment (build + restart)
docker compose --env-file docker/.env -f docker/docker-compose.yml up -d --build

# Force full rebuild (no cache)
docker compose --env-file docker/.env -f docker/docker-compose.yml up -d --build --no-cache

# View logs
docker compose --env-file docker/.env -f docker/docker-compose.yml logs -f

# Stop. Do not add -v: it deletes the cccc-home volume with sign-ins and conversations
docker compose --env-file docker/.env -f docker/docker-compose.yml down
```

### K8s Sidecar Pattern

For Kubernetes deployments, the daemon defaults to `127.0.0.1:9765` — suitable for sidecar containers sharing the same Pod network namespace. No extra configuration needed for intra-Pod communication.

Security note: the Docker examples now bind host ports to `127.0.0.1` by default. Keep that local-only posture until you have created an Admin Access Token in Web Access and intentionally chosen a remote boundary.

## Troubleshooting

### Container exits with `has unconfirmed old work` {#recover-startup}

After a forced shutdown, the container may exit on startup or keep
restarting. Save the `list` command from the error, then stop the container.
These examples use the container and data volume names from this guide.

```bash
docker logs --tail 100 cccc
docker stop cccc
docker ps -a --filter volume=cccc-data
```

Continue only if `docker ps` lists `cccc` as `Exited` and no container using
that volume is running or restarting. Keep the stopped container and both
volumes. Check that any earlier container using the same data has stopped
and that no external jobs are still running.

Open a temporary shell using the stopped container's image and data volume.

```bash
docker run --rm -it --init --network none -v cccc-data:/data \
  "$(docker inspect -f '{{.Image}}' cccc)" sh
```

In that shell, follow [steps 1–3 of the recovery procedure](/guide/operations#unconfirmed-old-work).
Once the owner is retired, type `exit` and run `docker start cccc` on the
host. Check the agents as well as the Web UI. A Claude agent may still be
unable to resume its original conversation.

### "cannot be used with root/sudo privileges"

Claude CLI refuses to run with `--dangerously-skip-permissions` as root. The Dockerfile already creates a non-root `cccc` user to handle this. If you see this error, make sure you're using the latest Dockerfile.

### Volume Permission Issues

If you previously ran the container as root and then switched to the non-root user, existing volume data may have root ownership:

```bash
# Fix permissions on the data volume
docker run --rm -v cccc-data:/data debian:bookworm-slim \
  chown -R 1000:1000 /data
```

### Agent CLI Not Found

The image ships with Claude Code and Codex CLI pre-installed. If a runtime isn't detected:

```bash
# Check available runtimes
docker exec cccc cccc doctor

# Verify CLI availability
docker exec cccc claude --version
docker exec cccc codex --version
```

### Container Logs

```bash
# Real-time logs
docker logs -f cccc

# Last 100 lines
docker logs --tail 100 cccc
```

## Pre-installed Tools

The Docker image includes:

| Tool | Purpose |
|------|---------|
| Native CCCC | Daemon, Web, CLI, MCP, and runtime management |
| Node.js 24 | Agent CLI runtime (npm-based tools) |
| [Claude Code](https://docs.anthropic.com/en/docs/claude-code) | Anthropic's AI coding agent |
| [Codex CLI](https://github.com/openai/codex) | OpenAI's AI coding agent |
| [Factory CLI](https://www.factory.ai/) | Factory's AI coding agent |
| Git | Version control |

## Next Steps

- [Web UI Quick Start](./web) - Configure agents through the visual interface
- [CLI Quick Start](./cli) - Manage CCCC from the command line
- [Operations Runbook](/guide/operations) - Production operations guide
- [Secure Remote Access](/guide/operations#_5-secure-remote-access) - Set up Cloudflare Access or Tailscale
