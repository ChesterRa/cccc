//! Startup input policy for ordinary Actor terminals. A ready screen releases
//! only this Session; it is not a provider admission receipt or native consent.
use cccc_contracts::ActorRuntime;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_ONBOARDING_BYTES: u64 = 64 * 1024;

/// Hermes is a viewer that gets CCCC messages over ACP. Qoder holds terminal
/// input for user confirmation until there is an authenticated screen sample.
pub fn required(runtime: ActorRuntime) -> bool {
    matches!(
        runtime,
        ActorRuntime::Kiro
            | ActorRuntime::Antigravity
            | ActorRuntime::Amp
            | ActorRuntime::Auggie
            | ActorRuntime::Devin
            | ActorRuntime::Droid
            | ActorRuntime::Copilot
            | ActorRuntime::Cline
            | ActorRuntime::Grok
            | ActorRuntime::Kimi
            | ActorRuntime::Omp
            | ActorRuntime::Qoder
            | ActorRuntime::Vibe
    )
}

/// Runtimes whose primary PTY can hold automatic first input behind the
/// startup-input gate.
pub(crate) fn supports_gate(runtime: ActorRuntime) -> bool {
    required(runtime)
}

/// Resolve Antigravity's effective user home directory for the child process's
/// environment. Shared by MCP setup and the first-run onboarding gate so both
/// inspect the exact same HOME on Unix and Windows (including mixed-case
/// Windows overrides such as `userprofile` over inherited `USERPROFILE`).
pub fn resolve_antigravity_home(
    cwd: &Path,
    env: &BTreeMap<String, String>,
    clear_environment: bool,
) -> Option<PathBuf> {
    let inherited = if clear_environment {
        Vec::new()
    } else {
        crate::unicode_environment().collect()
    };
    resolve_antigravity_home_from(cwd, env, inherited, cfg!(windows))
}

pub fn resolve_antigravity_home_from(
    cwd: &Path,
    env: &BTreeMap<String, String>,
    inherited: impl IntoIterator<Item = (String, String)>,
    windows: bool,
) -> Option<PathBuf> {
    let home = if windows {
        let mut effective = BTreeMap::new();
        for (key, value) in inherited {
            effective.insert(key.to_ascii_uppercase(), value);
        }
        for (key, value) in env {
            effective.insert(key.to_ascii_uppercase(), value.clone());
        }
        ["USERPROFILE", "HOME"].into_iter().find_map(|key| {
            effective
                .get(key)
                .filter(|value| !value.is_empty())
                .cloned()
        })
    } else {
        let mut effective: BTreeMap<String, String> = inherited.into_iter().collect();
        for (key, value) in env {
            effective.insert(key.clone(), value.clone());
        }
        ["HOME", "USERPROFILE"].into_iter().find_map(|key| {
            effective
                .get(key)
                .filter(|value| !value.is_empty())
                .cloned()
        })
    }?;
    let home = Path::new(&home);
    Some(if home.is_absolute() {
        home.to_owned()
    } else {
        cwd.join(home)
    })
}

/// Resolve Antigravity's first-run onboarding state file for the child
/// process's effective environment. Read-only: CCCC never creates or modifies
/// this file so Terms of Service consent stays strictly user-driven.
pub(crate) fn antigravity_onboarding_path(
    cwd: &Path,
    env: &BTreeMap<String, String>,
    clear_environment: bool,
) -> Option<PathBuf> {
    resolve_antigravity_home(cwd, env, clear_environment).map(|home| {
        home.join(".gemini")
            .join("antigravity-cli")
            .join("cache")
            .join("onboarding.json")
    })
}

fn open_regular_onboarding_file(path: &Path) -> Option<std::fs::File> {
    #[cfg(unix)]
    let file = {
        use std::os::unix::fs::OpenOptionsExt;
        // O_NONBLOCK prevents blocking indefinitely if path is a FIFO/named pipe.
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(nix::libc::O_NONBLOCK)
            .open(path)
            .ok()?
    };
    #[cfg(not(unix))]
    let file = {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() || meta.len() > MAX_ONBOARDING_BYTES {
            return None;
        }
        std::fs::File::open(path).ok()?
    };
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_ONBOARDING_BYTES {
        return None;
    }
    Some(file)
}

/// True only when Antigravity's onboarding state file is a regular file,
/// parses as JSON, and explicitly reports `"onboardingComplete": true`.
pub(crate) fn antigravity_onboarding_complete(path: &Path) -> bool {
    let Some(file) = open_regular_onboarding_file(path) else {
        return false;
    };
    let mut bytes = Vec::new();
    let Ok(read) = file.take(MAX_ONBOARDING_BYTES + 1).read_to_end(&mut bytes) else {
        return false;
    };
    if read as u64 > MAX_ONBOARDING_BYTES {
        return false;
    }
    serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|value| {
            value
                .get("onboardingComplete")
                .and_then(serde_json::Value::as_bool)
        })
        == Some(true)
}

/// True when the visible terminal still displays Antigravity's interactive
/// first-run onboarding wizard (e.g. before repaint after `[Done]`, or when
/// onboarding was completed in another shell while this PTY stays on the wizard).
pub(crate) fn antigravity_onboarding_wizard_visible(rows: &[String]) -> bool {
    let compact = compact_rows(rows);
    [
        "Welcome to Antigravity CLI",
        "Choose your color scheme",
        "Terms of Service & Data Use",
    ]
    .into_iter()
    .any(|marker| compact.contains(&strip_whitespace(marker)))
}

/// After `onboardingComplete` becomes true for a gated Antigravity session,
/// require positive evidence of Antigravity's bordered chat input
/// region with no active wizard or trust prompt before releasing automatic
/// input. Unknown/redesigned screens stay held until explicit user release.
pub(crate) fn antigravity_screen_ready(rows: &[String]) -> bool {
    let lines = rows.iter().map(|line| line.trim()).collect::<Vec<_>>();
    let compact = compact_rows(rows);
    let has = |text: &str| compact.contains(&strip_whitespace(text));
    let input = lines.windows(3).any(|frame| {
        horizontal_rule(frame[0]) && frame[1] == ">" && antigravity_bottom_rule(frame[2])
    });
    input
        && !antigravity_onboarding_wizard_visible(rows)
        && !has("Trust this workspace")
        && !has("Trust this folder")
        && !has("Yes, I trust this folder")
        && !has("I trust this folder")
        && !has("Do you trust")
}

// Antigravity can put a context meter on the lower divider. Require the
// complete suffix so a partial redraw or unrelated status line stays held.
fn antigravity_bottom_rule(line: &str) -> bool {
    if horizontal_rule(line) {
        return true;
    }
    let Some((rule, meter)) = line
        .strip_suffix(" ──")
        .and_then(|line| line.split_once(" ctx "))
    else {
        return false;
    };
    if !horizontal_rule(rule) {
        return false;
    }
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some(percent) = meter.strip_suffix('%') {
        return digits(percent) && percent.parse::<u8>().is_ok_and(|value| value <= 100);
    }
    let count = |s: &str| digits(s.strip_suffix(['k', 'M']).unwrap_or(s));
    meter
        .split_once('/')
        .is_some_and(|(used, total)| count(used) && count(total))
}

fn compact_rows(rows: &[String]) -> String {
    rows.iter()
        .flat_map(|line| line.chars())
        .filter(|ch| !ch.is_whitespace())
        .collect()
}

fn strip_whitespace(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_whitespace()).collect()
}

/// Recognize the input region, rather than interpreting a banner, native cursor,
/// MCP handshake or quiet output as readiness. Unknown screens stay pending and
/// can be released explicitly by the user for this Session.
pub(crate) fn ready(runtime: ActorRuntime, rows: &[String]) -> bool {
    let lines = rows.iter().map(|line| line.trim()).collect::<Vec<_>>();
    // Native prompts can wrap after a terminal resize. Whitespace must not
    // make an active known modal disappear behind an intact input region.
    let compact = lines
        .iter()
        .flat_map(|line| line.chars())
        .filter(|ch| !ch.is_whitespace())
        .collect::<String>();
    let has = |text: &str| {
        compact.contains(
            &text
                .chars()
                .filter(|ch| !ch.is_whitespace())
                .collect::<String>(),
        )
    };
    match runtime {
        ActorRuntime::Kiro => {
            has("ask a question or describe a task")
                && lines.iter().any(|line| line.starts_with('›'))
                && !has("Trust this workspace?")
                && !has("Kiro is running in trust all tools mode")
        }
        ActorRuntime::Amp => {
            has("ctrl+o for commands")
                && !has("Space to continue")
                && !has("Enter to get started")
                && empty_rounded_box(&lines)
        }
        ActorRuntime::Auggie => {
            bordered_input(&lines, "›") && !has("Workspace Indexing Permission")
        }
        ActorRuntime::Devin => {
            has("Ask Devin")
                && lines.iter().any(|line| line.starts_with('❭'))
                && !has("Do you trust the authors of this directory?")
        }
        ActorRuntime::Droid => {
            // Droid picks its empty-input hint at random ("Try …" or "Type …").
            // The left part of its footer changes with help, update state and
            // language; the MCP status after the separator does not.
            lines
                .iter()
                .any(|line| line.starts_with("> Try \"") || line.starts_with("> Type \""))
                && has("| MCP")
                && !has("Trust this folder?")
        }
        ActorRuntime::Copilot => {
            // Copilot 1.0.120 has been observed with either an empty `❯` between rules
            // or an empty shaded block with a lone `┃`.
            (bordered_input(&lines, "❯") || block_input(&lines))
                && !has("Confirm folder trust")
                && !has("Please use /login to sign in")
        }
        ActorRuntime::Cline => {
            // The empty input's hint follows Cline's act or plan mode.
            (bordered_input(&lines, "❯ What can I do for you?")
                || bordered_input(&lines, "❯ Plan something..."))
                && !has("Press Enter to open, any other key to close")
        }
        ActorRuntime::Grok => grok_input_ready(&lines),
        ActorRuntime::Kimi => {
            lines.windows(3).any(|frame| {
                frame[0].starts_with('╭')
                    && frame[1].starts_with("│ >")
                    && frame[1]
                        .trim_start_matches("│ >")
                        .trim_end_matches('│')
                        .trim()
                        .is_empty()
                    && frame[2].starts_with('╰')
            }) && !has("Trust this folder?")
        }
        ActorRuntime::Omp => {
            // The setup wizard can already report an MCP connection. Require
            // a selected model and the adjacent empty editor in the live UI.
            lines.windows(2).any(|frame| {
                frame[0].split_once(" > ").is_some_and(|(brand, rest)| {
                    (brand == "π" || brand.starts_with("π-"))
                        && rest.split_once(" > ").is_some_and(|(model, _)| {
                            !model.is_empty() && !model.ends_with("no-model")
                        })
                }) && frame[1].strip_prefix("╰─").is_some_and(|input| {
                    matches!(input.trim(), "" | "⇧⇥ to change thinking effort")
                })
            }) && !has("press ⏎ to skip")
        }
        ActorRuntime::Vibe => {
            // The entry box is already drawn during initialization. The
            // surrounding prompt, status footer and completed render are
            // required before automatic input can be sent.
            vibe_input(&lines)
                && !has("Initializing")
                && !has("Trust this folder")
                && !has("Trust this project")
                && !has("Trust this workspace")
        }
        _ => false,
    }
}

/// A rounded box with only empty rows between its borders. Amp draws its input
/// box with one or more such rows, depending on the terminal.
fn grok_input_ready(lines: &[&str]) -> bool {
    // An empty composer and its adjacent controls distinguish the Grok 2.0.15
    // input area from startup screens and the modal over a failed resume.
    lines.windows(3).enumerate().rev().any(|(row, frame)| {
        let [top, input, bottom] = frame else {
            return false;
        };
        // On Windows, Grok draws the second form in a terminal it does not recognize.
        let frame_complete = [("╭", "╮", "│ ❯", "╰", "╯"), ("┌", "┐", "│ >", "└", "┘")]
            .into_iter()
            .any(|(top_left, top_right, prompt, bottom_left, bottom_right)| {
                top.strip_prefix(top_left)
                    .and_then(|line| line.strip_suffix(top_right))
                    .is_some_and(horizontal_rule)
                    && input
                        .strip_prefix(prompt)
                        .and_then(|content| content.strip_suffix('│'))
                        .is_some_and(|content| content.trim().is_empty())
                    && bottom.starts_with(bottom_left)
                    && bottom.ends_with(bottom_right)
            });
        if !frame_complete {
            return false;
        }
        let Some(footer) = lines[row + 3..]
            .iter()
            .take(2)
            .find(|line| !line.is_empty())
        else {
            return false;
        };
        let shortcuts = footer.starts_with("Shift+Tab:mode") && footer.contains("Ctrl+x:shortcuts");
        let welcome = footer.starts_with("Signed in ")
            && lines[..row].iter().any(|line| line.contains("Grok Build"))
            && lines[..row]
                .iter()
                .any(|line| line.contains("Resume session") && line.contains("ctrl+r"));
        if !shortcuts && !welcome {
            return false;
        }
        // Grok draws a status just above the composer while it loads, after a Braille
        // or ASCII spinner. Older transcript lines can contain the same words as
        // normal conversation.
        !lines[row.saturating_sub(3)..row].iter().any(|line| {
            let status = line.trim_start_matches(|c: char| {
                c.is_whitespace()
                    || ('\u{2800}'..='\u{28ff}').contains(&c)
                    || matches!(c, '|' | '/' | '-' | '\\')
            });
            status.starts_with("Starting session…")
                || status.starts_with("Resuming session…")
                || status.starts_with("This session is open in another Grok window (pid ")
                || status.starts_with("No session found with ID:")
                || status == "Do you trust the contents of this directory?"
        })
    })
}

fn empty_rounded_box(lines: &[&str]) -> bool {
    lines.iter().enumerate().any(|(top, line)| {
        if !(line.starts_with('╭') && line.ends_with('╮')) {
            return false;
        }
        let inner = lines[top + 1..]
            .iter()
            .take_while(|row| {
                row.starts_with('│')
                    && row.ends_with('│')
                    && row.trim_matches('│').trim().is_empty()
            })
            .count();
        inner > 0
            && lines
                .get(top + 1 + inner)
                .is_some_and(|bottom| bottom.starts_with('╰') && bottom.ends_with('╯'))
    })
}

fn bordered_input(lines: &[&str], input: &str) -> bool {
    lines.windows(3).any(|region| {
        horizontal_rule(region[0]) && region[1] == input && horizontal_rule(region[2])
    })
}

fn horizontal_rule(line: &str) -> bool {
    line.chars().take(8).count() == 8 && line.chars().all(|ch| matches!(ch, '─' | '━'))
}

/// Vibe's empty input: a rule carrying the model and approval policy, a lone `>`,
/// a closing rule and the footer with the context meter. Vibe 3.1.5 leaves two
/// empty rows under the prompt and 3.2.3 none; the closing rule can carry a key
/// hint such as "Ctrl+X navigate".
fn vibe_input(lines: &[&str]) -> bool {
    (0..lines.len()).any(|top| {
        if !lines[top].starts_with('─') || lines.get(top + 1) != Some(&">") {
            return false;
        }
        let closing = (top + 2..lines.len().min(top + 5)).find(|&row| !lines[row].is_empty());
        closing.is_some_and(|row| {
            lines[row].starts_with('─')
                && lines[row].ends_with('─')
                && lines
                    .get(row + 1)
                    .is_some_and(|footer| footer.contains("ctx "))
        })
    })
}

/// An empty input drawn as a shaded block: a half-block top edge, a lone "┃" bar and
/// a half-block bottom edge of the same width, so a partly redrawn frame is not input.
fn block_input(lines: &[&str]) -> bool {
    lines.windows(3).any(|region| {
        let top = block_edge(region[0], '╻', '▄');
        top.is_some() && region[1] == "┃" && top == block_edge(region[2], '╹', '▀')
    })
}

/// The width of an edge made of `corner` followed by at least eight `fill`s.
fn block_edge(line: &str, corner: char, fill: char) -> Option<usize> {
    let rest = line.strip_prefix(corner)?;
    let width = rest.chars().count();
    (width >= 8 && rest.chars().all(|ch| ch == fill)).then_some(width)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(runtime: ActorRuntime, text: &str) -> bool {
        ready(
            runtime,
            &text.lines().map(str::to_owned).collect::<Vec<_>>(),
        )
    }

    #[test]
    fn omp_holds_input_during_setup_without_a_model_or_with_a_draft() {
        let ready = "π > ⬢ Lab > 🗑 …/home/project > ⑂ master ?2 ▶─10%╎┃128K─\n╰─   ⇧⇥ to change thinking effort";
        assert!(required(ActorRuntime::Omp));
        assert!(screen(ActorRuntime::Omp, ready));
        assert!(screen(
            ActorRuntime::Omp,
            "π-work > ⬢ Lab > ~/work ▶───\n╰─"
        ));
        for blocked in [
            "Connected to MCP server: cccc:cccc.\npress ⏎ to skip".to_owned(),
            ready.replace("Lab", "no-model"),
            ready.replace("╰─", "╰─ draft"),
            format!("{ready}\npress ⏎ to skip"),
            "╰─   ⇧⇥ to change thinking effort".to_owned(),
        ] {
            assert!(!screen(ActorRuntime::Omp, &blocked), "{blocked}");
        }
    }

    #[test]
    fn grok_uses_an_empty_composer_after_bootstrap_and_during_normal_resume() {
        let composer = "╭─────────────╮\n│ ❯           │\n╰── grok-4.7 ─╯";
        let welcome = format!(
            "Grok Build 2.0.15\nResume session   ctrl+r\n{composer}\n\nSigned in with API key"
        );
        let session = format!("{composer}\n\nShift+Tab:mode │ Ctrl+x:shortcuts");
        assert!(screen(ActorRuntime::Grok, &welcome));
        assert!(screen(ActorRuntime::Grok, &session));
        for blocked in [
            "⠧ Starting session… 1.0s",
            "Resuming session…",
            "No session found with ID:",
            "This session is open in another Grok window (pid 2).",
            "Do you trust the contents of this directory?",
        ] {
            assert!(
                !screen(ActorRuntime::Grok, &format!("{blocked}\n{session}")),
                "{blocked}"
            );
        }
        let history =
            "Connecting with a list of filters. Sign in to view them. Authentication required.";
        assert!(screen(ActorRuntime::Grok, &format!("{history}\n{session}")));
        let modal = "╭─────────────╮\n│ ❯   │ Resume session │\n╰── grok-4.7 ─╯\nShift+Tab:mode │ Ctrl+x:shortcuts";
        assert!(!screen(ActorRuntime::Grok, modal));
        assert!(!screen(
            ActorRuntime::Grok,
            &format!("{composer}\nSign in to Grok Build")
        ));
    }

    #[test]
    fn grok_input_drawn_for_an_unrecognized_windows_terminal_is_ready_only_when_empty_and_started()
    {
        let composer = "┌─────────────┐\n│ >           │\n└── grok-4.7 ─┘";
        let session = format!("{composer}\n\nShift+Tab:mode │ Ctrl+x:shortcuts");
        assert!(screen(ActorRuntime::Grok, &session));
        for spinner in ["|", "/", "-", "\\"] {
            assert!(
                !screen(
                    ActorRuntime::Grok,
                    &format!("{spinner} Starting session… 6.6s\n{session}")
                ),
                "{spinner}"
            );
        }
        for blocked in [
            session.replace("│ >           │", "│ > half typed │"),
            session.replace("│ >           │", "│ ❯           │"),
            session.replace("└── grok-4.7 ─┘", "╰── grok-4.7 ─╯"),
            session.replace("Shift+Tab:mode", "Esc:cancel"),
        ] {
            assert!(!screen(ActorRuntime::Grok, &blocked), "{blocked}");
        }
    }

    #[test]
    fn startup_options_and_one_time_promotions_are_not_input() {
        for (runtime, text) in [
            (
                ActorRuntime::Kiro,
                "Trust this workspace?\n❯ Trust, continue\nDon't trust, exit",
            ),
            (
                ActorRuntime::Kiro,
                "Warning: Kiro is running in trust all tools mode\n❯ No, exit\nYes, I accept",
            ),
            (ActorRuntime::Amp, "Welcome to Amp\n1/5 · Space to continue"),
            (
                ActorRuntime::Amp,
                "Threads have no length limit\n5/5 · Enter to get started",
            ),
            (
                ActorRuntime::Auggie,
                "Workspace Indexing Permission\n→ [1] Always index this workspace",
            ),
            (
                ActorRuntime::Devin,
                "Do you trust the authors of this directory?\n❭ 1 Yes, trust",
            ),
            (
                ActorRuntime::Droid,
                "Trust this folder?\n> 1. Trust this folder",
            ),
            (ActorRuntime::Copilot, "Confirm folder trust\n❯ 1. Yes"),
            (
                ActorRuntime::Cline,
                "Try ClinePass\nPress Enter to open, any other key to close",
            ),
            (
                ActorRuntime::Kimi,
                "Trust this folder?\n❯ Trust and continue\nExit",
            ),
            (
                ActorRuntime::Qoder,
                "Qoder CLI v1.1.101\nNot Login Please Auth\nAuthenticating",
            ),
            (
                ActorRuntime::Vibe,
                "Welcome to Mistral Vibe\nEnter continue",
            ),
        ] {
            assert!(!screen(runtime, text), "{runtime:?}");
            assert!(!screen(runtime, ""), "before first paint: {runtime:?}");
        }
    }

    #[test]
    fn vibe_does_not_release_the_composer_while_starting_or_in_a_trust_dialog() {
        // Vibe 3.1.5, then 3.2.3 as CCCC's terminal showed it, then 3.2.3 with a
        // key hint in the closing rule.
        for composer in [
            "───────  · auto approve ─\n>\n\n\n─────────────────────\nproject  ctx  0/16.4k",
            "────────── fixture-initial[off] · auto approve ─\n>\n────────────────────\n← sessions · /trial/project      ctx        0/16.4k",
            "────────── Mistral Large 4[high] · auto approve ─\n>\n─────────── Ctrl+X navigate ─\n← sessions · ~/ws      ctx        0/400k",
        ] {
            assert!(screen(ActorRuntime::Vibe, composer), "{composer}");
            for message in [
                "⠋ Initializing…",
                "Trust this project?",
                "Trust this folder?",
            ] {
                assert!(!screen(
                    ActorRuntime::Vibe,
                    &format!("{message}\n{composer}")
                ));
            }
        }
        // Vibe 3.2.3 draws the entry box before its footer shows the context meter.
        assert!(!screen(
            ActorRuntime::Vibe,
            "────────── accept edits ─\n>\n────────────────────\n← sessions · ~/ws"
        ));
        // A prompt that is not directly under a rule, and one with more empty rows
        // than Vibe draws, are not its entry box.
        for text in [
            ">\n────────────────────\nproject  ctx  0/16.4k",
            "────────── · auto approve ─\n>\n\n\n\n────────────────────\nproject  ctx  0/16.4k",
        ] {
            assert!(!screen(ActorRuntime::Vibe, text), "{text}");
        }
    }

    #[test]
    fn input_regions_release_the_current_baselines_without_model_names() {
        for (runtime, text) in [
            (ActorRuntime::Kiro, "›  ask a question or describe a task ↵"),
            (
                ActorRuntime::Amp,
                "ctrl+o for commands · ? for shortcuts\n╭──── model ────╮\n│              │\n╰──────────────╯",
            ),
            (ActorRuntime::Auggie, "──────────\n›\n──────────"),
            (
                ActorRuntime::Devin,
                "❭ Ask Devin to build features, fix bugs, or work on your code",
            ),
            (
                ActorRuntime::Droid,
                "> Try \"A suggested task\"\n? for help | MCP ✓",
            ),
            (ActorRuntime::Copilot, "──────────\n❯\n──────────"),
            (
                ActorRuntime::Cline,
                "──────────\n❯ What can I do for you?\n──────────",
            ),
            (
                ActorRuntime::Kimi,
                "╭──────────╮\n│ >        │\n╰──────────╯",
            ),
        ] {
            assert!(screen(runtime, text), "{runtime:?}");
        }
    }

    #[test]
    fn a_narrow_devin_input_is_ready() {
        assert!(screen(
            ActorRuntime::Devin,
            "❭ Ask Devin to build\nfeatures, fix bugs, or work on your code"
        ));
        assert!(!screen(
            ActorRuntime::Devin,
            "Do you trust the authors of this directory?\n❭ 1 Yes, trust\nAsk Devin"
        ));
    }

    #[test]
    fn droid_input_hints_and_footer_states_release_only_without_its_trust_prompt() {
        // Droid 1.13: one of its thirteen hints starts with "Type", and the
        // footer's left part shows update progress or a translated help hint.
        for text in [
            "> Type \"Review this code for security issues\"\n? for help | MCP ✓",
            "> Try \"Fix all lint warnings\"\n✓ v1.13.1 ready (restart to apply) | MCP ✓",
            "> Try \"Fix all lint warnings\"\n? 查看帮助 | MCP ✓",
        ] {
            assert!(screen(ActorRuntime::Droid, text), "{text}");
        }
        assert!(!screen(
            ActorRuntime::Droid,
            "Trust this folder?\n> 1. Trust this folder\n> Type \"Review this code for security issues\"\n✓ v1.13.1 ready (restart to apply) | MCP ✓"
        ));
        assert!(!screen(
            ActorRuntime::Droid,
            "Skills (…)  MCPs (1) ✓  Connectors (0) ✗\n? for help | MCP ✓"
        ));
    }

    #[test]
    fn amp_input_box_is_ready_at_any_height_but_not_while_holding_text() {
        // Amp on a 120x40 terminal (seen 11-18): three empty rows between the borders.
        let tall = "ctrl+o for commands · ? for shortcuts\n╭──────── opus 5.5 ─╮\n│                  │\n│                  │\n│                  │\n╰──── project ─╯";
        assert!(screen(ActorRuntime::Amp, tall));
        assert!(!screen(
            ActorRuntime::Amp,
            "ctrl+o for commands · ? for shortcuts\n╭──────── opus 5.5 ─╮\n│ draft            │\n│                  │\n╰──── project ─╯"
        ));
        assert!(!screen(
            ActorRuntime::Amp,
            "ctrl+o for commands · ? for shortcuts\n╭──────── opus 5.5 ─╮\n│                  │\n│                  │"
        ));
    }

    #[test]
    fn cline_plan_mode_input_is_ready_unless_a_promotion_covers_it() {
        let plan = "──────────\n❯ Plan something...\n──────────";
        assert!(screen(ActorRuntime::Cline, plan));
        assert!(!screen(
            ActorRuntime::Cline,
            &format!("{plan}\nPress Enter to open, any other key to close")
        ));
    }

    #[test]
    fn hermes_terminal_is_a_viewer_that_holds_no_input() {
        assert!(!required(ActorRuntime::Hermes));
    }

    #[test]
    fn copilot_empty_input_waits_until_the_sign_in_notice_clears() {
        let terminal = crate::session_history::SessionHistory::new(None).expect("terminal");
        let ready = || {
            terminal
                .startup_input_ready(ActorRuntime::Copilot)
                .expect("screen")
        };
        terminal
            .push(
                "Please use /login to sign in to use Copilot\r\nRun on: This computer\r\n──────────\r\n❯\r\n──────────"
                    .as_bytes(),
            )
            .expect("signed out");
        assert!(!ready());
        // Erase only the notice. The empty input on the same terminal is now usable.
        terminal.push(b"\x1b[H\x1b[2K").expect("erase notice");
        assert!(ready());
    }

    #[test]
    fn copilot_signed_in_block_input_is_ready_only_when_whole_and_empty() {
        // Copilot 1.0.120 signed in at 120 columns: "╻" and 119 "▄", a lone "┃",
        // "╹" and 119 "▀" (12-05 screen).
        let top = format!("╻{}", "▄".repeat(119));
        let bottom = format!("╹{}", "▀".repeat(119));
        let ready_screen = format!(
            " ~/ws  Run on: This computer ctrl+e change environment\n{top}\n┃\n{bottom}\n \
             ← open sidebar · Interactive · Allow All · / commands · ? help · tab next tab"
        );
        assert!(screen(ActorRuntime::Copilot, &ready_screen));
        assert!(!screen(
            ActorRuntime::Copilot,
            &format!("Confirm folder trust\n{ready_screen}")
        ));
        assert!(!screen(
            ActorRuntime::Copilot,
            &format!("Please use /login to sign\nin to use Copilot\n{ready_screen}")
        ));
        assert!(!screen(
            ActorRuntime::Copilot,
            &format!("{top}\n┃ hello\n{bottom}")
        ));
        assert!(!screen(
            ActorRuntime::Copilot,
            &format!("{top}\n┃\n╹{}", "▀".repeat(60))
        ));
        assert!(!screen(ActorRuntime::Copilot, &format!("{top}\n┃")));
        assert!(!screen(ActorRuntime::Cline, &ready_screen));
        assert!(!screen(ActorRuntime::Custom, &ready_screen));
    }

    #[test]
    fn a_wrapped_native_confirmation_still_covers_the_chat_input() {
        assert!(!screen(
            ActorRuntime::Copilot,
            "Confirm folder\ntrust\n──────────\n❯\n──────────"
        ));
        assert!(!screen(
            ActorRuntime::Cline,
            "──────────\n❯ What can I do for you?\n──────────\nPress Enter to open,\nany other key to close"
        ));
    }

    #[test]
    fn a_promotion_over_a_ready_input_still_holds_every_business_byte() {
        assert!(!screen(
            ActorRuntime::Cline,
            "──────────\n❯ What can I do for you?\n──────────\nPress Enter to open, any other key to close"
        ));
        assert!(!screen(
            ActorRuntime::Copilot,
            "Confirm folder trust\n──────────\n❯\n──────────"
        ));
        assert!(!screen(ActorRuntime::Custom, "──────────\n❯\n──────────"));
    }

    #[test]
    fn antigravity_onboarding_path_respects_overrides_platform_precedence_and_relative_home() {
        let cwd = Path::new("/workspace/project");
        let inherited = vec![
            ("HOME".to_owned(), "/inherited/home".to_owned()),
            ("USERPROFILE".to_owned(), "/inherited/profile".to_owned()),
        ];

        // Unix prefers HOME over USERPROFILE and allows spec.env overrides.
        let mut env = BTreeMap::new();
        assert_eq!(
            resolve_antigravity_home_from(cwd, &env, inherited.clone(), false),
            Some(PathBuf::from("/inherited/home"))
        );
        env.insert("HOME".into(), "actor-home".into());
        assert_eq!(
            resolve_antigravity_home_from(cwd, &env, inherited.clone(), false),
            Some(PathBuf::from("/workspace/project/actor-home"))
        );

        // Windows prefers USERPROFILE over HOME and matches keys case-insensitively.
        let mut win_env = BTreeMap::new();
        win_env.insert("userprofile".into(), "/override/win-profile".into());
        assert_eq!(
            resolve_antigravity_home_from(cwd, &win_env, inherited.clone(), true),
            Some(PathBuf::from("/override/win-profile"))
        );

        // Empty override falls through; missing env yields None (fail-closed).
        let mut empty_home = BTreeMap::new();
        empty_home.insert("HOME".into(), String::new());
        assert_eq!(
            resolve_antigravity_home_from(cwd, &empty_home, Vec::new(), false),
            None
        );
    }

    #[test]
    fn antigravity_onboarding_complete_requires_regular_file_and_explicit_true() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("onboarding.json");
        assert!(!antigravity_onboarding_complete(&path));
        assert!(
            !path.exists(),
            "checking onboarding state must never create onboarding.json"
        );

        // Directories are not regular files and must fail closed.
        let dir_path = temp.path().join("dir-onboarding.json");
        std::fs::create_dir_all(&dir_path).expect("dir");
        assert!(!antigravity_onboarding_complete(&dir_path));

        for invalid in [
            "{}",
            r#"{"onboardingComplete": false}"#,
            r#"{"onboardingComplete": "true"}"#,
            r#"{"consumerOnboardingComplete": true}"#,
            "not json",
            "[]",
        ] {
            std::fs::write(&path, invalid).expect("write fixture");
            assert!(
                !antigravity_onboarding_complete(&path),
                "must reject {invalid}"
            );
        }

        // Oversized files are rejected safely.
        std::fs::write(&path, vec![b' '; (MAX_ONBOARDING_BYTES + 16) as usize])
            .expect("write oversized");
        assert!(!antigravity_onboarding_complete(&path));

        std::fs::write(
            &path,
            r#"{"consumerOnboardingComplete": true, "enterpriseOnboardingComplete": false, "onboardingComplete": true}"#,
        )
        .expect("write complete");
        assert!(antigravity_onboarding_complete(&path));
    }

    #[cfg(unix)]
    #[test]
    fn antigravity_onboarding_complete_never_blocks_on_a_fifo() {
        let temp = tempfile::tempdir().expect("tempdir");
        let fifo = temp.path().join("onboarding.json");
        let status = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("mkfifo");
        assert!(status.success(), "mkfifo failed");
        assert!(
            !antigravity_onboarding_complete(&fifo),
            "FIFO must fail closed immediately without blocking"
        );
    }

    #[test]
    fn antigravity_context_meter_belongs_only_on_the_complete_lower_divider() {
        // Existing profile, 1.5.31 at 100 columns. Omit identifying banner rows.
        let rule = "─".repeat(100);
        for bottom in [
            rule.clone(),
            format!("{} ctx 0% ──", "─".repeat(90)),
            format!("{} ctx 3% ──", "─".repeat(90)),
            // Earlier versions display token counts in the same slot.
            format!("{} ctx 420k/1M ──", "─".repeat(85)),
        ] {
            let rows = vec![
                "Antigravity CLI 1.5.31".to_owned(),
                rule.clone(),
                ">".to_owned(),
                bottom,
                "? for shortcuts".to_owned(),
            ];
            assert!(antigravity_screen_ready(&rows));
            let mut trust = rows;
            trust[0] = "Yes, I trust this folder".to_owned();
            assert!(!antigravity_screen_ready(&trust));
        }
    }

    #[test]
    fn antigravity_screen_ready_requires_bordered_chat_input_without_wizard_or_trust() {
        let to_rows = |text: &str| text.lines().map(str::to_owned).collect::<Vec<_>>();
        assert!(!antigravity_screen_ready(&[]));
        assert!(!antigravity_screen_ready(&to_rows("   \n\t\n")));
        for held in [
            // Onboarding wizard screens (normal and wrapped)
            "Welcome to Antigravity CLI\nChoose your color scheme\n[Next]",
            "Welcome to\nAntigravity CLI\n[Next]",
            "Choose your\ncolor scheme\nDark  Light",
            "Terms of Service & Data Use\n[Previous] [Done]",
            "Terms of Service\n& Data Use\n[Done]",
            // Workspace trust screens (without or with bordered selection)
            "Trust this workspace?\n> 1. Yes, trust\n2. No, exit",
            "Do you trust the authors of this folder?\n──────────\n> 1. Yes\n──────────",
            "Trust this workspace?\n──────────\n>\n──────────",
            "Trust this folder?\n──────────\n>\n──────────",
            "Yes, I trust this folder\n──────────\n>\n──────────",
            "I trust this folder\n──────────\n>\n──────────",
            "Do you trust this workspace?\n──────────\n>\n──────────",
            "────────── ctx 0% ──\n>\n──────────",
            "──────────\n>\n────────── ctx 0% ─",
            "──────────\n>\n────────── ctx 101% ──",
            "──────────\n>\n────────── ctx /1M ──",
            "──────────\n>\n────────── ctx unknown ──",
            // Banner-only, buttons, or partial redraws
            "Antigravity CLI 1.5.16\n[Done]",
            "Antigravity CLI 1.5.16\n>\n? for shortcuts",
            "──────────\n>",
            "An entirely different UI\n>",
            // Wizard lingering above a bordered input
            "Terms of Service & Data Use\n──────────\n>\n──────────",
        ] {
            assert!(
                !antigravity_screen_ready(&to_rows(held)),
                "must hold non-chat screen: {held}"
            );
        }
        for ready_screen in [
            "Antigravity CLI 1.5.16\n──────────\n>\n──────────\n? for shortcuts",
            "━━━━━━━━━━━━━━━━━━━━\n  >  \n━━━━━━━━━━━━━━━━━━━━",
        ] {
            assert!(
                antigravity_screen_ready(&to_rows(ready_screen)),
                "expected ready bordered input for: {ready_screen}"
            );
        }
        assert!(required(ActorRuntime::Antigravity));
        assert!(supports_gate(ActorRuntime::Antigravity));
    }
}
