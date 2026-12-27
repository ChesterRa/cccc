# Contributor Quality Gates

CCCC uses Python for packaging, repository checks, and test fixtures. The product
implementation is native. Pull requests cover source correctness. Slower native
checks run on pushes to main and on a schedule. Release artifacts get their own installation checks.

## Local Commands

Run the impacted gate while developing:

```bash
scripts/quality_gate.sh fast
```

It selects checks from changed files:

- Rust changes run formatting plus focused Clippy/tests for the affected crates.
- Rust integration-test changes run their owning test binary; modules under
  `tests/suite/` map to the crate's `integration` target.
- Web changes run format, lint, and TypeScript checks.
- Release scripts, repository tests, workflows, and contract documentation run
  the small Python tooling suite. This suite does not import or launch a CCCC
  Python product implementation.

Local Cargo checks default to two build jobs to reduce memory pressure. Override
the bound on machines with more memory:

```bash
CCCC_CARGO_JOBS=4 scripts/quality_gate.sh fast
```

Inspect selection without running it:

```bash
scripts/pre_commit_checks.sh --dry-run
```

The impacted gate reports elapsed time against a 120-second feedback target.
Override the reporting threshold with `CCCC_PRECOMMIT_BUDGET_SECONDS`. A warning
does not hide a successful check.

Before handing off a broad change, run:

```bash
scripts/quality_gate.sh full
```

Full mode adds all Web tests, a production Web build, every release-tool and
repository-contract test, and the full Rust pre-commit scope.

Individual commands remain available:

```bash
npm -C web run check
npm -C web test
npm -C web run build
uvx ruff check scripts tests
uv run --no-project --with pytest --with pyyaml python -m pytest -q
```

## Web Toolchain

Install the locked Web dependencies and invoke tools through npm so they resolve
the project-local Vite+ binaries:

```bash
npm ci --prefix web
npm -C web run check
```

The native product embeds `web/dist`. `npm -C web run build` is sufficient before
rebuilding the Rust executable; `scripts/build_web.sh` and
`scripts/build_web.ps1` are convenience wrappers. `./scripts/build_package.sh`
builds both the frontend and the native archive. Restart the running CCCC process
with the resulting executable to load the new embedded UI.

The Web build script tracks inputs and exports its asset directory relative to
the current Rust package. This also applies when checkouts share a Cargo target
directory. `tests/test_web_build_paths.py` runs real Cargo builds across two
checkouts, including frontend-only updates and packaged assets. For release
verification, compare the new executable's HTTP-served `/ui/index.html` and
`/ui/assets/` files with the intended `web/dist`; a successful frontend build
alone does not prove which assets the executable contains.

CI pins Node 24.19.0. `npm run check` runs Vite+ Oxfmt/Oxlint followed by the
independent TypeScript 5.9 `tsc --noEmit` check. Type-aware Vite+ checks remain
disabled until their diagnostics and supported scope match this project.

## Browser Acceptance

The repository no longer carries the Playwright fixture harness, and no
pull-request job goes through the Web UI in a browser. For UI changes, verify the affected flow in a real browser (prefer
ego-browser), including desktop, narrow layouts, and keyboard interaction as
appropriate. Record the observed behavior and any integration boundaries in the
handoff. Do not describe unit tests or a successful bundle build as browser
acceptance. Native Rust browser/session tests remain part of their crate tests.

## Pull-Request Jobs

| Job | Responsibility |
| --- | --- |
| `quality` | Ruff plus release-tool, workflow, documentation, and packaging contract tests |
| `web` | Vite+ checks, TypeScript, all Web tests, and the production bundle |
| `package` | Deterministic native wheel/archive tooling and exact Rust-only wheel layout checks |
| `rust-linux` | Rust formatting, workspace Clippy/tests, Unix installer contracts, and serial combined-process lifecycle coverage |
| `windows-smoke` | Focused native Windows process-lifecycle checks |
| `ci-required` | Stable branch-protection aggregate; fails when any required job fails or is skipped |

The Rust job reuses one checkout and Cargo target directory. Combined daemon/Web
process tests run with one test thread to avoid lifecycle races.

After the native session checks, Linux CI runs `scripts/tests/managed_cli_turns.py`
with the same pinned Claude Code and Codex executables. Each runs in a disposable
project with private settings. A loopback server simulates a model error, then
requests an MCP reply on the next message and again after a daemon restart with
`--keep-agents`. The test checks delivery and reply linkage in the ledger and
requires both the member and its turn to settle after each message.

To reproduce, use a disposable Linux environment with the pinned CLIs on
`PATH`. Run as a non-root user in a private network namespace with only the
loopback interface up, as in the `rust-linux` job:

```bash
python3 -IBu scripts/tests/managed_cli_turns.py --binary target/debug/cccc
```

Use `--runtime claude` or `--runtime codex` to isolate a failure. The fixture
uses direct tool registration for Claude Code. It does not exercise tool search
or contact a live model provider.

Before a release, run `scripts/tests/web_keep_agents.py` on Linux with the previous
and candidate executables, once for Codex and once for Claude Code. It restarts
CCCC from the Web UI during a reply and checks that the same member process
finishes it once and that the conversation and unsent draft survive a reload.

The **Desktop first reply** workflow runs `managed_cli_turns.py` on hosted Windows and
macOS with published CCCC versions, for Claude Code, Codex and OMP terminal members.
It runs when an installer, either first-reply script or the workflow changes on main, or by hand.
OMP needs CCCC 0.4.89 and `--runtime omp --first-reply`. Older versions are skipped.

The separate `own-session` job uses CCCC 0.4.90 even on manual runs. Nightly runs both
programs against the Windows build of the current source. The check opens Claude Code
or Codex in a Group terminal without a managed member identity.
After `cccc sessions enable` and a typed prompt, it checks that the same
conversation reads the full message, returns one linked reply and gets the
reply tool's result. It checks for 12 seconds that disabling the integration
prevents another delivery. The model runs on loopback in a trusted test project.

Claude Code preapproves only the history and reply tools. This does not test
the automatic permission decision or approval prompt a user may see on first
receipt. Codex preapproves only the reply tool. When the Windows shell runs
as administrator, Codex explicitly reports disabling its shared server and
the source cannot receive, the check posts a warning and marks native delivery
**not tested** in the summary. A successful workflow alone cannot prove that
case passed.

The **First hour** workflow follows the public installation instructions on
Windows with Edge and macOS with WebKit. Each run installs one agent CLI, opens a
new shell and checks that it finds both installed commands. The browser then
uses a project whose name includes a space and Chinese characters. The model
runs on loopback. Screenshots are kept for seven days. It runs when the workflow
or either walk script changes on `main`, once after 0.4.94 is published, or by
hand, and installs the release that is public at that time. It is a look, not a
check: a walk that stops early does not turn the run red, so read its log and its
pictures.

Python in `quality` and `package` is a build/test interpreter only. There is no
Python daemon job, engine matrix, or cross-engine interoperability job.

## Nightly Native Verification

| Job | Responsibility |
| --- | --- |
| `web-bundle` | Build the exact frontend embedded by native artifacts |
| `rust-dist` | Release-build the Rust workspace and run Unix installation/replacement smoke; once a day, check Chet on the newest Claude Code |
| `windows-installer` | Check installer ownership, PATH, terminal keys and updates on Windows Server 2022 and 2025 |
| `browser-surface` | Exercise the browser and Web Model routes in Chrome |
| `update-command` | Exercise `cccc update` on Linux, macOS and Windows |

`rust-dist` runs `scripts/tests/smoke_rust_replacement.sh` against the built
executable in a fresh `CCCC_HOME`. It verifies daemon lifecycle, a scoped Web
Model actor, MCP initialization, a real `cccc_code_exec` cell, and clean stop.

The scheduled run then installs the newest Claude Code and runs
`scripts/tests/chet_claude.py` without a network, against a loopback model. Chet must
receive its instructions, answer a private message sent while it works, and still
hear the Group message after it. Other checks pin Claude Code, so if only this step
fails, look first at what changed in Claude Code.

## Publishing a tag

You can push the release commit and its tag together:

```bash
git push --atomic origin <commit>:refs/heads/main <commit>:refs/tags/v<version>
```

You can also push main first and tag the same commit once CI passes. If a check
has already failed, investigate it before you tag. A pushed tag is public
immediately. The **Release CCCC** workflow builds and verifies the candidate,
then waits up to 75 minutes for CI and Nightly before uploading anything to
PyPI, TestPyPI or GitHub Releases. It checks the latest push or manual run of
each workflow on main for the exact tagged commit, including every required
matrix job. Scheduled runs and pull requests do not qualify.

Open **Actions → Release CCCC → main-checks** to find the runs. If a run is missing
(for example, Nightly skips documentation-only pushes), run that workflow manually
on main while it still points at the tagged commit. For a transient failure,
re-run the affected workflow on the same commit. Once both checks pass, choose
**Re-run failed jobs** on the blocked **Release CCCC** run. Retrying the publish
job checks current results again without waiting. If a fix needs a different
commit, use a new version and tag.

Release verification repeats installation and same-version replacement against
the exact Linux, Apple Silicon macOS, and Windows artifacts. Linux artifacts
must satisfy the manylinux 2.28 dependency boundary; the macOS artifact declares
macOS 11.0; Windows builds target Server 2022. Publication requires three native
wheels, three standalone archives, matching executable hashes, checksums,
version-bound installers, release notes, installed CLI/MCP/daemon/Web smoke, and
platform installer verification. Each wheel must also carry `pip-v1` in the
shared ownership marker path, replace any stale standalone marker on install,
refuse standalone self-update, and remove both its executable and marker on pip
uninstall.

The release workflow packages the same native executable bytes into standalone
archives and dependency-free platform wheels. It does not build an sdist,
universal wheel, importable CCCC Python package, fallback engine, or second Rust
registry distribution.

The Pages build uses its workflow token to resolve complete stable/RC releases,
then publishes `releases.json` alongside installers that resolve GitHub's latest
stable release at execution time. Website installers must not pin the build-time
version; release-asset installers remain version-bound for reproducibility. It must
fail before deployment if resolution fails or VitePress does not preserve that
index. For the first rollout, deploy Pages and verify
`https://chesterra.github.io/cccc/releases.json` before distributing the CLI that
uses it. Subsequent successful release workflows refresh Pages automatically;
`Deploy Docs` can also be rerun manually. Older clients blocked by API rate
limits can upgrade through the original installation command after the fixed
release is published. Installation and checksum verification remain unchanged.

## Design Boundary

- Formatting, linting, type checks, tests, and builds validate the current tree.
- Historical migration verifiers do not become permanent product dependencies.
- File length is a review signal, not a proxy for architecture quality. Refactor
  when cohesion, ownership, testing, or change risk provides concrete evidence.
