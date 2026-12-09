use super::{receipt, render};
use crate::host_state::{
    AgentsResult, DaemonState, HostPhase, ShutdownReport, StopResult, WebState,
};
use crate::tui::app::{App, Notice, Screen};
use crate::tui::groups::{GroupList, GroupStatus, GroupSummary};
use crate::tui::test_support::{context, running, source};
use cccc_contracts::local_session::{LocalSessionRuntime, LocalSessionSource};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthStr;

fn app() -> App {
    App::new(context(), running())
}

fn with_sessions(app: &mut App, sources: Vec<LocalSessionSource>, now: Instant) {
    app.sessions.record(Ok(sources), now);
}

fn group(group_id: &str, title: &str, status: GroupStatus, running: u64) -> GroupSummary {
    GroupSummary {
        group_id: group_id.into(),
        title: title.into(),
        status,
        state: "active".into(),
        running_actors: Some(running),
    }
}

fn with_groups(app: &mut App, groups: Vec<GroupSummary>, now: Instant) {
    let mut list = GroupList::default();
    list.record(Ok(groups), now);
    app.set_groups(list);
}

fn draw(app: &App, width: u16, height: u16, now: Instant) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("test terminal");
    terminal
        .draw(|frame| render(frame, app, now))
        .expect("draw");
    terminal
}

/// Screen rows as text, with the cell after a wide character dropped so a row
/// reads the way it looks.
fn screen_rows(terminal: &Terminal<TestBackend>) -> Vec<String> {
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            let mut row = String::new();
            let mut x = 0;
            while x < buffer.area.width {
                let symbol = buffer[(x, y)].symbol();
                row.push_str(symbol);
                x += u16::try_from(symbol.width().max(1)).expect("cell width");
            }
            row.trim_end().to_owned()
        })
        .collect()
}

fn row_with<'a>(rows: &'a [String], needle: &str) -> &'a str {
    rows.iter()
        .find(|row| row.contains(needle))
        .unwrap_or_else(|| panic!("no row contains {needle:?}: {rows:#?}"))
}

#[test]
fn main_screen_groups_host_facts_and_aligned_tables() {
    let now = Instant::now();
    let mut app = app();
    with_groups(
        &mut app,
        vec![
            group("g_docs", "docs", GroupStatus::Offline, 0),
            group("g_dev", "cccc-dev", GroupStatus::Running, 2),
        ],
        now,
    );
    with_sessions(
        &mut app,
        vec![
            source(LocalSessionRuntime::Codex, "/home/me/dev/app-a", "A", true),
            source(
                LocalSessionRuntime::Claude,
                "/home/me/dev/app-b",
                "B",
                false,
            ),
        ],
        now,
    );
    let rows = screen_rows(&draw(&app, 80, 24, now));
    assert_eq!(rows[0], " CCCC 0.4.45   Daemon started here; stops on quit");
    assert_eq!(rows[1], " Web   http://127.0.0.1:8848");
    assert_eq!(rows[2], " Home  ~/.cccc");
    assert_eq!(rows[4], " Groups  2 groups, 1 running");
    let heading = row_with(&rows, "NAME");
    assert!(heading.contains("STATUS") && heading.ends_with("RUNNING"));
    let selected = row_with(&rows, "cccc-dev");
    assert!(selected.starts_with(" > ") && selected.contains("Running") && selected.ends_with('2'));
    let offline = row_with(&rows, "docs");
    assert!(offline.contains("Offline") && offline.ends_with('0'));
    assert!(row_with(&rows, "Native sessions").contains("2 known, 1 can receive"));
    let columns = row_with(&rows, "DIRECTORY");
    assert!(columns.starts_with("   APP") && columns.ends_with("ID"));
    let ready = row_with(&rows, "app-a");
    let not_receiving = row_with(&rows, "app-b");
    assert!(ready.contains("Codex CLI"));
    assert!(ready.contains("ready") && not_receiving.contains("not receiving"));
    for row in [ready, not_receiving] {
        let last = row.rsplit(' ').next().expect("last column");
        assert!(last.starts_with('#'), "the session id ends the row: {row}");
    }
    // Both tables put their status in one column and end where the separator does.
    let status = heading.find("STATUS");
    for (row, word) in [
        (selected, "Running"),
        (offline, "Offline"),
        (columns, "STATUS"),
        (ready, "ready"),
        (not_receiving, "not receiving"),
    ] {
        assert_eq!(row.find(word), status, "{row}");
    }
    let edge = row_with(&rows, "----").width();
    for row in [heading, selected, offline, columns, ready, not_receiving] {
        assert_eq!(row.width(), edge, "{row}");
    }
    assert!(rows[21].contains("Enter open") && rows[23].contains("Tab for menu"));
}

#[test]
fn wide_screens_keep_metadata_and_actions_in_one_bounded_canvas() {
    let now = Instant::now();
    let mut app = app();
    with_groups(
        &mut app,
        vec![group("g", "日本語プロジェクト", GroupStatus::Running, 2)],
        now,
    );
    with_sessions(
        &mut app,
        vec![source(LocalSessionRuntime::Pi, "/home/me/日本語", "", true)],
        now,
    );
    for width in [100, 122, 180] {
        let rows = screen_rows(&draw(&app, width, 24, now));
        let margin = usize::from(width.saturating_sub(100) / 2);
        assert_eq!(rows[0].find("CCCC"), Some(margin + 1));
        assert!(rows.iter().all(|row| row.width() <= margin + 100));
        // Tables fill the canvas: their rows end where the separator and the
        // prompt's line do, however wide the terminal.
        let edge = row_with(&rows, "----").width();
        assert_eq!(edge, margin + 99);
        for word in ["NAME", "Running", "DIRECTORY", "ready"] {
            assert_eq!(row_with(&rows, word).width(), edge, "{word}");
        }
        let column = |row: &str, word: &str| row[..row.find(word).expect("word")].width();
        assert_eq!(
            column(row_with(&rows, "Running"), "Running"),
            column(row_with(&rows, "ready"), "ready")
        );
    }
}

#[test]
fn readiness_color_and_selected_marker_work_without_color() {
    let now = Instant::now();
    let mut app = app();
    with_groups(
        &mut app,
        vec![group("g", "alpha", GroupStatus::Running, 2)],
        now,
    );
    with_sessions(
        &mut app,
        vec![source(LocalSessionRuntime::Pi, "/srv/app", "", true)],
        now,
    );
    for color in [true, false] {
        app.context.color = color;
        let terminal = draw(&app, 60, 16, now);
        let rows = screen_rows(&terminal);
        let y = rows
            .iter()
            .position(|row| row.contains("ready"))
            .expect("ready row");
        let x = rows[y].find("ready").expect("readiness cell");
        assert_eq!(
            terminal.backend().buffer()[(x as u16, y as u16)].fg,
            if color { Color::Green } else { Color::Reset }
        );
        let y = rows
            .iter()
            .position(|row| row.contains("alpha"))
            .expect("selected row");
        assert!(rows[y].starts_with(" > "));
        assert!(
            terminal.backend().buffer()[(3, y as u16)]
                .modifier
                .contains(ratatui::style::Modifier::REVERSED)
        );
    }
}

#[test]
fn overflowing_lists_keep_routes_and_controls_on_the_smallest_screen() {
    let now = Instant::now();
    let mut app = app();
    with_groups(
        &mut app,
        (0..10)
            .map(|i| {
                group(
                    &format!("g_{i}"),
                    &format!("group-{i}"),
                    GroupStatus::Stopped,
                    0,
                )
            })
            .collect(),
        now,
    );
    with_sessions(
        &mut app,
        (0..10)
            .map(|i| source(LocalSessionRuntime::Pi, &format!("/srv/{i}"), "", true))
            .collect(),
        now,
    );
    let rows = screen_rows(&draw(&app, 60, 16, now));
    assert!(
        rows.iter()
            .any(|row| row.contains("more") && !row.contains("/sessions"))
    );
    assert!(row_with(&rows, "/sessions shows all").contains("more"));
    assert!(row_with(&rows, "group-0").starts_with(" > "));
    assert!(rows[13].contains("Enter open"));
    assert!(rows[15].starts_with(" >"));
    for _ in 0..8 {
        app.handle(press(KeyCode::Down));
    }
    let rows = screen_rows(&draw(&app, 60, 16, now));
    assert!(row_with(&rows, "group-8").starts_with(" > "), "{rows:#?}");
}

#[test]
fn empty_lists_offer_setup_and_collaboration_without_faking_readiness() {
    let now = Instant::now();
    let mut app = app();
    with_groups(&mut app, Vec::new(), now);
    with_sessions(&mut app, Vec::new(), now);
    for width in [60, 80] {
        let rows = screen_rows(&draw(&app, width, 16, now));
        assert!(row_with(&rows, "Groups").contains("0 groups, 0 running"));
        assert!(row_with(&rows, "No groups yet").contains("Web"));
        assert!(row_with(&rows, "Native sessions").contains("0 known, 0 can receive"));
        assert!(row_with(&rows, "No sessions yet").contains("Tab menu"));
        assert!(rows[15].contains("Tab for menu"));
    }
    app.screen = Screen::Sessions;
    for width in [60, 80] {
        let rows = screen_rows(&draw(&app, width, 16, now));
        assert!(row_with(&rows, "No sessions yet").contains("Tab menu"));
        assert!(
            !rows.iter().any(|row| row.contains("Choose a session")),
            "{rows:#?}"
        );
        assert_eq!(rows[15], " Esc back");
    }
}

#[test]
fn unavailable_and_stale_lists_expose_freshness_and_keep_old_data() {
    let first = Instant::now();
    let mut app = app();
    app.groups.record(Err("daemon unavailable".into()), first);
    app.sessions.record(Err("daemon unavailable".into()), first);
    let rows = screen_rows(&draw(&app, 80, 24, first));
    assert!(row_with(&rows, "Groups").ends_with("not available"));
    assert!(row_with(&rows, "Native sessions").ends_with("not available"));
    assert!(row_with(&rows, "Could not read groups").contains("daemon unavailable"));
    assert!(row_with(&rows, "Could not read sessions").contains("daemon unavailable"));
    assert!(!rows.iter().any(|row| row.contains("known")));
    with_groups(
        &mut app,
        vec![group("g", "alpha", GroupStatus::Running, 1)],
        first,
    );
    with_sessions(
        &mut app,
        vec![source(LocalSessionRuntime::Claude, "/srv/app", "", true)],
        first,
    );
    app.groups.record(Err("offline".into()), first);
    app.sessions.record(Err("offline".into()), first);
    let rows = screen_rows(&draw(&app, 80, 24, first + Duration::from_secs(12)));
    assert!(row_with(&rows, "Groups").contains("last ok 12s ago"));
    assert!(row_with(&rows, "Native sessions").contains("last ok 12s ago"));
    assert!(
        rows.iter().any(|row| row.contains("alpha"))
            && rows.iter().any(|row| row.contains("/srv/app"))
    );
    assert!(super::shows_age(&app));
}

#[test]
fn initial_reads_do_not_look_like_empty_lists() {
    let now = Instant::now();
    let rows = screen_rows(&draw(&app(), 80, 16, now));
    assert!(row_with(&rows, "Groups").ends_with("reading..."));
    assert!(row_with(&rows, "Native sessions").ends_with("reading..."));
    assert!(
        !rows
            .iter()
            .any(|row| row.contains("No sessions") || row.contains("No groups"))
    );
}

#[test]
fn unicode_and_terminal_controls_do_not_escape_their_columns() {
    let now = Instant::now();
    let mut app = app();
    with_sessions(
        &mut app,
        vec![
            source(
                LocalSessionRuntime::Codex,
                "/srv/日本語のとても長いプロジェクト名前/さらに深いディレクトリ",
                "",
                true,
            ),
            source(
                LocalSessionRuntime::Claude,
                "/srv/x\u{1b}[2J",
                "red\u{1b}[31m title\nnext",
                false,
            ),
        ],
        now,
    );
    let rows = screen_rows(&draw(&app, 60, 16, now));
    let wide = row_with(&rows, "/srv/日本語");
    assert!(wide.contains("...") && wide.contains("ready"));
    assert_eq!(wide.width(), row_with(&rows, "----").width());
    assert!(!rows.join("\n").contains('\u{1b}'));
    for ch in "/sessions".chars() {
        app.handle(press(KeyCode::Char(ch)));
    }
    app.handle(press(KeyCode::Enter));
    app.handle(press(KeyCode::Down));
    app.handle(press(KeyCode::Enter));
    let rows = screen_rows(&draw(&app, 60, 24, now));
    assert!(row_with(&rows, "red[31m title next").contains("title"));
    assert!(!rows.join("\n").contains('\u{1b}'));
}

#[test]
fn external_ownership_and_web_errors_remain_visible() {
    let now = Instant::now();
    let mut app = app();
    app.host.daemon = DaemonState::External { pid: Some(31337) };
    let rows = screen_rows(&draw(&app, 80, 16, now));
    assert!(rows[0].contains("external pid 31337; kept on quit"));
    app.host.daemon = DaemonState::External { pid: None };
    let rows = screen_rows(&draw(&app, 80, 16, now));
    assert!(rows[0].contains("external; kept on quit"));
    for (state, shown) in [
        (WebState::Starting, "starting..."),
        (WebState::Restarting, "restarting..."),
        (WebState::Stopped, "stopped"),
    ] {
        app.host.web = state;
        assert!(screen_rows(&draw(&app, 80, 16, now))[1].ends_with(shown));
    }
    app.host.web = WebState::Error {
        message: "port 8848 is in use".into(),
    };
    let rows = screen_rows(&draw(&app, 80, 16, now));
    assert!(rows[1].ends_with("error"));
    assert_eq!(rows[13], " Web error: port 8848 is in use");
}

#[test]
fn stopping_shows_the_existing_force_exit_rules() {
    let now = Instant::now();
    let mut app = app();
    app.host.phase = HostPhase::Stopping;
    let rows = screen_rows(&draw(&app, 80, 16, now));
    assert_eq!(
        rows[13],
        " Stopping CCCC... press Ctrl+C twice to force exit."
    );
    assert_eq!(rows[15], " >");
    app.interrupts = 1;
    let rows = screen_rows(&draw(&app, 80, 16, now));
    assert_eq!(
        rows[13],
        " Stopping CCCC... press Ctrl+C again to force exit."
    );
}

#[test]
fn command_menu_has_descriptions_and_keeps_the_notice_and_prompt() {
    let now = Instant::now();
    let mut app = app();
    app.notice = Some(Notice::Error("Unknown command /x. Try /help.".into()));
    for ch in "/s".chars() {
        app.handle(press(KeyCode::Char(ch)));
    }
    let mut terminal = draw(&app, 60, 16, now);
    let rows = screen_rows(&terminal);
    assert!(row_with(&rows, "/sessions").contains("Browse native sessions"));
    assert!(row_with(&rows, "/setup").contains("Connect Codex"));
    assert_eq!(rows[13], " Unknown command /x. Try /help.");
    assert_eq!(rows[15], " > /s");
    terminal.backend_mut().assert_cursor_position((5, 15));
}

#[test]
fn long_input_scrolls_to_the_cursor_not_just_the_end() {
    let now = Instant::now();
    let mut app = app();
    app.handle(Event::Paste(format!("/{}", "x".repeat(100))));
    let rows = screen_rows(&draw(&app, 60, 16, now));
    assert_eq!(rows[15], format!(" > {}", "x".repeat(56)));
    app.handle(press(KeyCode::Home));
    let mut terminal = draw(&app, 60, 16, now);
    assert!(screen_rows(&terminal)[15].starts_with(" > /xxx"));
    terminal.backend_mut().assert_cursor_position((3, 15));
}

#[test]
fn help_lists_commands_and_scrolls_to_the_headless_exit() {
    let now = Instant::now();
    let mut app = app();
    app.screen = Screen::Help;
    let rows = screen_rows(&draw(&app, 60, 16, now));
    assert!(row_with(&rows, "/groups").contains("Open the selected group"));
    assert!(row_with(&rows, "/sessions").contains("Browse native sessions"));
    assert!(!rows.iter().any(|row| row.contains("/restart")));
    app.context.local_restart = true;
    let with_restart = screen_rows(&draw(&app, 60, 16, now));
    assert!(row_with(&with_restart, "/restart").contains("Restart CCCC"));
    assert_eq!(rows[15], " Up/Down scroll   Esc back");
    app.handle(press(KeyCode::End));
    let rows = screen_rows(&draw(&app, 60, 16, now));
    assert_eq!(
        row_with(&rows, "cccc --headless"),
        "   cccc --headless (or cccc web)"
    );
    assert!(rows.iter().any(|row| row.contains("cccc sessions disable")));
    app.handle(press(KeyCode::Char('b')));
    assert_eq!(app.screen, Screen::Main);
}

#[test]
fn small_terminal_retains_an_explicit_way_out() {
    let now = Instant::now();
    let mut app = app();
    let rows = screen_rows(&draw(&app, 40, 10, now));
    assert_eq!(rows[0], "Terminal too small (need 60x16). Ctrl+C");
    assert_eq!(rows[1], "stops CCCC.");
    assert_eq!(rows[9], "Resize to continue.");
    assert!(screen_rows(&draw(&app, 80, 15, now))[0].starts_with("Terminal too small"));
    for screen in [
        Screen::Groups,
        Screen::Sessions,
        Screen::Tasks,
        Screen::Help,
        Screen::Setup,
    ] {
        app.screen = screen;
        let rows = screen_rows(&draw(&app, 40, 10, now));
        assert!(rows[0].contains("Ctrl+C"));
        assert!(
            !rows[9].starts_with(" >"),
            "a secondary page has no command input"
        );
    }
}

fn press(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new_with_kind(
        code,
        KeyModifiers::NONE,
        KeyEventKind::Press,
    ))
}

#[test]
fn the_receipt_counts_group_terminals_on_their_own_line() {
    let log = std::path::PathBuf::from("/home/me/.cccc/daemon/ccccd.log");
    let with = |plain, group_terminals| ShutdownReport {
        web: StopResult::Stopped,
        daemon: StopResult::Stopped,
        agents: AgentsResult::Confirmed {
            plain,
            stopped: 0,
            kept: 0,
            uncertain: 0,
            review_owners: vec!["3d4d5d6d7d8d4d9d0d1d2d3d4d5d6d7d".into()],
            group_terminals,
        },
        log_path: log.clone(),
    };
    let kept = receipt(&with(
        false,
        crate::host_state::GroupTerminalCounts {
            stopped: 0,
            kept: 1,
            uncertain: 0,
        },
    ));
    assert_eq!(
        kept,
        "CCCC stopped.\n  Web     stopped\n  Daemon  stopped\n  Terminals kept 1 running; start CCCC again to return to them"
    );
    // A Group terminal that may still run is a problem, with the owner's review after a retry.
    let left = receipt(&with(
        true,
        crate::host_state::GroupTerminalCounts {
            stopped: 0,
            kept: 0,
            uncertain: 1,
        },
    ));
    assert!(left.starts_with("CCCC stopped with problems."), "{left}");
    assert!(
        left.contains("  Terminals 1 may still be running; run `cccc daemon stop` to stop them; if it cannot confirm them, run `cccc daemon process-recovery --owner session --owner-id 3d4d5d6d7d8d4d9d0d1d2d3d4d5d6d7d list`"),
        "{left}"
    );
}

#[test]
fn the_receipt_reports_what_actually_stopped() {
    let log = std::path::PathBuf::from("/home/me/.cccc/daemon/ccccd.log");
    assert_eq!(
        receipt(&ShutdownReport {
            web: StopResult::Stopped,
            daemon: StopResult::Stopped,
            agents: AgentsResult::Confirmed {
                plain: true,
                stopped: 3,
                kept: 0,
                uncertain: 0,
                review_owners: vec![],
                group_terminals: Default::default(),
            },
            log_path: log.clone(),
        }),
        "CCCC stopped.\n  Web     stopped\n  Daemon  stopped\n  Agents  stopped 3"
    );
    assert_eq!(
        receipt(&ShutdownReport {
            web: StopResult::Stopped,
            daemon: StopResult::Stopped,
            agents: AgentsResult::Confirmed {
                plain: false,
                stopped: 0,
                kept: 2,
                uncertain: 0,
                review_owners: vec![],
                group_terminals: Default::default(),
            },
            log_path: log.clone(),
        }),
        "CCCC stopped.\n  Web     stopped\n  Daemon  stopped\n  Agents  kept 2 running; start CCCC again to reattach them"
    );
    assert_eq!(
        receipt(&ShutdownReport {
            web: StopResult::Stopped,
            daemon: StopResult::Stopped,
            agents: AgentsResult::Confirmed {
                plain: true,
                stopped: 0,
                kept: 0,
                uncertain: 0,
                review_owners: vec![],
                group_terminals: Default::default(),
            },
            log_path: log.clone(),
        }),
        "CCCC stopped.\n  Web     stopped\n  Daemon  stopped"
    );
    // Uncertain agents are a problem worth the log path, and are never counted as stopped.
    assert_eq!(
        receipt(&ShutdownReport {
            web: StopResult::Stopped,
            daemon: StopResult::Stopped,
            agents: AgentsResult::Confirmed {
                plain: true,
                stopped: 1,
                kept: 0,
                uncertain: 2,
                review_owners: vec![],
                group_terminals: Default::default(),
            },
            log_path: log.clone(),
        }),
        format!(
            "CCCC stopped with problems.\n  Web     stopped\n  Daemon  stopped\n  Agents  stopped 1; 2 may still be running; run `cccc daemon stop` to stop them\n  Log     {}",
            std::path::Path::new("/home/me/.cccc/daemon/ccccd.log").display()
        )
    );
    // An agent a session owner still holds: another stop first, the owner's review command
    // as the fallback.
    assert_eq!(
        receipt(&ShutdownReport {
            web: StopResult::Stopped,
            daemon: StopResult::Stopped,
            agents: AgentsResult::Confirmed {
                plain: true,
                stopped: 1,
                kept: 0,
                uncertain: 1,
                review_owners: vec!["2cabc7edcb3940eaa8e2c06dd258b4a1".into()],
                group_terminals: Default::default(),
            },
            log_path: log.clone(),
        }),
        format!(
            "CCCC stopped with problems.\n  Web     stopped\n  Daemon  stopped\n  Agents  stopped 1; 1 may still be running; run `cccc daemon stop` to stop them; if it cannot confirm them, run `cccc daemon process-recovery --owner session --owner-id 2cabc7edcb3940eaa8e2c06dd258b4a1 list`\n  Log     {}",
            std::path::Path::new("/home/me/.cccc/daemon/ccccd.log").display()
        )
    );
    // The same counts after a kept stop, which another terminal may have asked for: another
    // plain stop would also stop the agents kept, so only the review command is named.
    let owner = "2cabc7edcb3940eaa8e2c06dd258b4a1";
    for kept in [0, 1] {
        let kept_line = if kept > 0 {
            "kept 1 running; start CCCC again to reattach them; "
        } else {
            ""
        };
        assert_eq!(
            receipt(&ShutdownReport {
                web: StopResult::Stopped,
                daemon: StopResult::Stopped,
                agents: AgentsResult::Confirmed {
                    plain: false,
                    stopped: 1,
                    kept,
                    uncertain: 1,
                    review_owners: vec![owner.into()],
                    group_terminals: Default::default(),
                },
                log_path: log.clone(),
            }),
            format!(
                "CCCC stopped with problems.\n  Web     stopped\n  Daemon  stopped\n  Agents  stopped 1; {kept_line}1 may still be running; to review, run `cccc daemon process-recovery --owner session --owner-id {owner} list`\n  Log     {}",
                std::path::Path::new("/home/me/.cccc/daemon/ccccd.log").display()
            )
        );
        assert_eq!(
            receipt(&ShutdownReport {
                web: StopResult::Stopped,
                daemon: StopResult::Stopped,
                agents: AgentsResult::Confirmed {
                    plain: false,
                    stopped: 1,
                    kept,
                    uncertain: 1,
                    review_owners: vec![],
                    group_terminals: Default::default(),
                },
                log_path: log.clone(),
            }),
            format!(
                "CCCC stopped with problems.\n  Web     stopped\n  Daemon  stopped\n  Agents  stopped 1; {kept_line}1 may still be running\n  Log     {}",
                std::path::Path::new("/home/me/.cccc/daemon/ccccd.log").display()
            )
        );
    }
    assert_eq!(
        receipt(&ShutdownReport {
            web: StopResult::Stopped,
            daemon: StopResult::Stopped,
            agents: AgentsResult::Unconfirmed,
            log_path: log.clone(),
        }),
        format!(
            "CCCC stopped with problems.\n  Web     stopped\n  Daemon  stopped\n  Agents  not confirmed; some may still be running; start CCCC again to reattach any that are, or stop them with `cccc daemon stop`\n  Log     {}",
            std::path::Path::new("/home/me/.cccc/daemon/ccccd.log").display()
        )
    );
    assert_eq!(
        receipt(&ShutdownReport {
            web: StopResult::Stopped,
            daemon: StopResult::KeptExternal { pid: Some(7) },
            agents: AgentsResult::NotOwned,
            log_path: log.clone(),
        }),
        "CCCC stopped.\n  Web     stopped\n  Daemon  kept running (external, pid 7)"
    );
    assert_eq!(
        receipt(&ShutdownReport {
            web: StopResult::Stopped,
            daemon: StopResult::Failed {
                message: "did not stop\nin time".into(),
            },
            agents: AgentsResult::NotOwned,
            log_path: log,
        }),
        format!(
            "CCCC stopped with problems.\n  Web     stopped\n  Daemon  failed: did not stop in time\n  Log     {}",
            std::path::Path::new("/home/me/.cccc/daemon/ccccd.log").display()
        )
    );
}

#[test]
fn source_details_scroll_to_the_complete_id_without_truncating_it() {
    let now = Instant::now();
    let mut app = app();
    let mut native = source(
        LocalSessionRuntime::Claude,
        "/srv/a very long directory name/日本語のパス/another/segment",
        "A native conversation",
        true,
    );
    native.source_id = format!("claude:{}:1114701:30037069", "long-identity".repeat(8));
    native.native_session_id = "conversation-final-sentinel".into();
    let mut list = crate::tui::sessions::SessionList::default();
    list.record(Ok(vec![native]), now);
    app.set_sessions(list);
    for ch in "/sessions".chars() {
        app.handle(press(KeyCode::Char(ch)));
    }
    app.handle(press(KeyCode::Enter));
    app.handle(press(KeyCode::Enter));
    let rows = screen_rows(&draw(&app, 60, 16, now));
    assert!(row_with(&rows, "A native conversation").contains("conversation"));
    app.handle(press(KeyCode::End));
    let rows = screen_rows(&draw(&app, 60, 16, now));
    assert!(row_with(&rows, "conversation-final-sentinel").contains("sentinel"));
    assert!(rows[15].contains("Esc back"));
}

#[test]
fn a_session_title_wraps_between_words_and_its_directory_wraps_exactly() {
    let now = Instant::now();
    let mut app = app();
    let cwd = "/srv/a very long directory name/with spaces inside the next segment";
    let native = source(
        LocalSessionRuntime::Codex,
        cwd,
        "Refactor the authentication middleware so expired tokens refresh quietly",
        true,
    );
    let mut list = crate::tui::sessions::SessionList::default();
    list.record(Ok(vec![native]), now);
    app.set_sessions(list);
    for ch in "/sessions".chars() {
        app.handle(press(KeyCode::Char(ch)));
    }
    app.handle(press(KeyCode::Enter));
    app.handle(press(KeyCode::Enter));
    let rows = screen_rows(&draw(&app, 60, 16, now));
    let title = rows
        .iter()
        .position(|row| row.starts_with(" Title "))
        .expect("title row");
    assert_eq!(
        rows[title],
        " Title      Refactor the authentication middleware so"
    );
    assert_eq!(
        rows[title + 1],
        "            expired tokens refresh quietly"
    );
    let directory = rows
        .iter()
        .position(|row| row.starts_with(" Directory "))
        .expect("directory row");
    // The exact wrap cuts inside "inside" at column 47; a word wrap would
    // start the second line with "inside" instead.
    assert_eq!(
        rows[directory],
        " Directory  /srv/a very long directory name/with spaces ins"
    );
    assert_eq!(rows[directory + 1], "            ide the next segment");
}
