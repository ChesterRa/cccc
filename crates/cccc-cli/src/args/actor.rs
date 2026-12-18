use clap::{Args, Subcommand};

#[derive(Debug, Args)]
pub struct ActorArgs {
    #[command(subcommand)]
    pub action: ActorAction,
}

#[derive(Debug, Subcommand)]
pub enum ActorAction {
    /// List agents and their effective workspaces.
    List {
        /// Target Group ID; omit to use the current Group.
        #[arg(long = "group")]
        group_id: Option<String>,
    },
    /// Add an agent to a Group.
    Add {
        /// Agent ID within the Group.
        actor_id: String,
        /// Display title.
        #[arg(long, default_value = "")]
        title: String,
        /// Optional operator-maintained model declaration; does not configure launch.
        #[arg(long, default_value = "")]
        model_label: String,
        /// Agent runtime to configure or launch.
        #[arg(long, default_value = "codex")]
        runtime: String,
        /// Runtime adapter mode: default or acp.
        #[arg(long, default_value = "default", value_parser = ["default", "acp"])]
        runtime_mode: String,
        /// Launch command with arguments, parsed as one quoted command line.
        #[arg(long, default_value = "")]
        command: String,
        /// Runtime environment entry KEY=VALUE; repeat for multiple entries.
        #[arg(long = "env")]
        env: Vec<String>,
        /// Attached project directory for the default workspace; empty inherits the Group scope.
        #[arg(long, default_value = "")]
        scope: String,
        /// Terminal submission: enter, newline or none.
        #[arg(long, default_value = "enter")]
        submit: String,
        /// Target Group ID; omit to use the current Group.
        #[arg(long = "group")]
        group_id: Option<String>,
        /// Author identity: user or an agent ID.
        #[arg(long, default_value = "user")]
        by: String,
    },
    /// Remove an agent from the Group.
    Remove(ActorTarget),
    /// Start a managed agent, or restore native Group access.
    Start(ActorTarget),
    /// Stop a managed agent, or pause native Group access.
    Stop(ActorTarget),
    /// Restart a managed agent.
    Restart(ActorTarget),
    /// Restart an agent on a new session instead of resuming its saved one.
    NewSession {
        #[command(flatten)]
        target: ActorTarget,
        /// Cut only at the idle turn generation reported by actor list.
        #[arg(long)]
        if_idle_at: Option<String>,
    },
    /// Update agent settings; running managed sessions apply launch settings on restart.
    Update {
        /// Agent ID within the Group.
        actor_id: String,
        /// Target Group ID; omit to use the current Group.
        #[arg(long = "group")]
        group_id: Option<String>,
        /// Display title.
        #[arg(long)]
        title: Option<String>,
        /// Operator-maintained model declaration; an empty value clears it.
        #[arg(long)]
        model_label: Option<String>,
        /// Agent runtime to configure or launch.
        #[arg(long)]
        runtime: Option<String>,
        /// Runtime adapter mode: default or acp.
        #[arg(long, value_parser = ["default", "acp"])]
        runtime_mode: Option<String>,
        /// Attached project directory for the default workspace; empty inherits the Group scope.
        #[arg(long)]
        scope: Option<String>,
        /// Launch command with arguments, parsed as one quoted command line.
        #[arg(long)]
        command: Option<String>,
        /// Runtime environment entry KEY=VALUE; repeat for multiple entries.
        #[arg(long = "env")]
        env: Vec<String>,
        /// Terminal submission: enter, newline or none.
        #[arg(long)]
        submit: Option<String>,
        /// Enable or disable this agent.
        #[arg(long)]
        enabled: Option<bool>,
        /// Author identity: user or an agent ID.
        #[arg(long, default_value = "user")]
        by: String,
    },
    /// Set an agent's avatar: initials on a palette color, an image file, or the runtime icon.
    Avatar {
        /// Agent ID within the Group.
        actor_id: String,
        /// Target Group ID; omit to use the current Group.
        #[arg(long = "group")]
        group_id: Option<String>,
        /// One or two characters shown on the color; omitted, the first two of the title.
        #[arg(long, conflicts_with_all = ["image", "reset"])]
        initials: Option<String>,
        /// Palette color for the initials; omitted, one chosen from the agent ID.
        #[arg(long, conflicts_with_all = ["image", "reset"], value_parser = [
            "slate", "rust", "amber", "olive", "teal", "cobalt", "plum", "rose",
        ])]
        color: Option<String>,
        /// Image file (PNG, JPEG, GIF, WebP, BMP, AVIF or ICO, at most 2 MiB).
        #[arg(long, conflicts_with = "reset")]
        image: Option<std::path::PathBuf>,
        /// Return to the runtime icon.
        #[arg(long)]
        reset: bool,
        /// Author identity: user or an agent ID; omitted, the agent this shell runs for, else user.
        #[arg(long)]
        by: Option<String>,
    },
    /// Switch the runtime that runs an agent: another connected native session, a
    /// CCCC-managed runtime or a Web Model. The agent keeps its identity, tasks
    /// and history.
    Switch {
        /// Agent ID within the Group.
        actor_id: String,
        /// Target Group ID; omit to use the current Group.
        #[arg(long = "group")]
        group_id: Option<String>,
        /// Source ID of a connected session on this computer or a paired device.
        /// Find it with `cccc sessions list` or `cccc sessions node sources` on the hub.
        #[arg(long, conflicts_with_all = [
            "runtime", "profile", "finish", "runtime_mode", "command", "env", "submit", "scope",
            "no_start",
        ])]
        session: Option<String>,
        /// Managed runtime or Web Model that will run this agent. A Web Model
        /// connects to its conversation afterwards.
        #[arg(long, conflicts_with = "finish")]
        runtime: Option<String>,
        /// Global Runtime Profile ID for the managed runtime. The Profile sets the
        /// runtime, mode, command, environment and submission.
        #[arg(long, conflicts_with_all = [
            "finish", "runtime", "runtime_mode", "command", "env", "submit",
        ])]
        profile: Option<String>,
        /// Runtime adapter mode: default or acp.
        #[arg(long, value_parser = ["default", "acp"])]
        runtime_mode: Option<String>,
        /// Launch command with arguments, parsed as one quoted command line.
        #[arg(long)]
        command: Option<String>,
        /// Public environment entry KEY=VALUE stored in the agent configuration;
        /// repeat for multiple entries. Use `cccc actor secrets` for private values.
        #[arg(long = "env")]
        env: Vec<String>,
        /// Terminal submission: enter, newline or none.
        #[arg(long)]
        submit: Option<String>,
        /// Attached project directory for the default workspace; empty inherits the Group scope.
        #[arg(long)]
        scope: Option<String>,
        /// Leave the managed runtime stopped, for example to add private env first.
        #[arg(long)]
        no_start: bool,
        /// Retry an unfinished switch completion for this agent.
        #[arg(long, conflicts_with_all = [
            "runtime_mode", "command", "env", "submit", "scope", "no_start",
        ])]
        finish: bool,
    },
    /// Manage runtime-only secrets without writing them to agent configuration.
    Secrets {
        /// Agent ID within the Group.
        actor_id: String,
        /// Target Group ID; omit to use the current Group.
        #[arg(long = "group")]
        group_id: Option<String>,
        /// Set a runtime-only secret KEY=VALUE; repeat for multiple secrets.
        #[arg(long = "set")]
        set: Vec<String>,
        /// Remove a runtime-only secret by key; repeat for multiple keys.
        #[arg(long = "unset")]
        unset: Vec<String>,
        /// Remove all runtime-only secrets for this agent.
        #[arg(long)]
        clear: bool,
        /// List secret keys without their values.
        #[arg(long)]
        keys: bool,
        /// Restart the agent after updating its secrets.
        #[arg(long)]
        restart: bool,
        /// Author identity: user or an agent ID.
        #[arg(long, default_value = "user")]
        by: String,
    },
}

#[derive(Debug, Args)]
pub struct ActorTarget {
    /// Agent ID within the Group.
    pub actor_id: String,
    /// Target Group ID; omit to use the current Group.
    #[arg(long = "group")]
    pub group_id: Option<String>,
    /// Author identity: user or an agent ID.
    #[arg(long, default_value = "user")]
    pub by: String,
}
