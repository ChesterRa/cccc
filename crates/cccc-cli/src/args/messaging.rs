use clap::{Args, Subcommand};

#[derive(Debug, Args)]
pub struct SendArgs {
    /// Message text.
    pub text: String,
    /// Target Group ID; omit to use the current Group.
    #[arg(long = "group")]
    pub group_id: Option<String>,
    /// Sender identity; defaults to CCCC_ACTOR_ID, then user.
    #[arg(long)]
    pub by: Option<String>,
    #[arg(long = "to")]
    /// Agent recipients/selectors or user. One message cannot mix both domains.
    pub recipients: Vec<String>,
    #[arg(long, default_value = "send", value_parser = ["send", "request-reply", "mail"])]
    /// Delivery mode. Mail is available only for agent recipients.
    pub mode: String,
    #[arg(
        long = "dst-instance",
        requires = "dst_group_id",
        conflicts_with = "path"
    )]
    /// Exact remote instance ID from `cccc connect`; always pair with --dst-group.
    pub dst_instance_id: Option<String>,
    #[arg(long = "dst-group", requires = "dst_instance_id")]
    /// Remote Group ID, qualified by --dst-instance.
    pub dst_group_id: Option<String>,
    #[arg(long)]
    /// Visible perspective accompanying this message.
    pub insight: Option<String>,
    #[arg(long)]
    /// Stable retry key; reuse with unchanged content after an uncertain response.
    pub idempotency_key: Option<String>,
    /// Project path used to choose the message scope.
    #[arg(long, default_value = "")]
    pub path: String,
}

#[derive(Debug, Args)]
pub struct TrackedSendArgs {
    /// Message text.
    pub text: String,
    /// Target Group ID; omit to use the current Group.
    #[arg(long = "group")]
    pub group_id: Option<String>,
    /// Sender identity; defaults to CCCC_ACTOR_ID, then user.
    #[arg(long)]
    pub by: Option<String>,
    #[arg(long = "to")]
    /// Recipients. One message cannot mix user and agents.
    pub recipients: Vec<String>,
    /// Priority of the linked task.
    #[arg(long, default_value = "normal")]
    pub task_priority: String,
    /// Title of the linked task.
    #[arg(long)]
    pub title: String,
    /// Expected outcome of the linked task.
    #[arg(long, default_value = "")]
    pub outcome: String,
    /// Task checklist items, one per line.
    #[arg(long, default_value = "")]
    pub checklist: String,
    /// ID of the linked task's assignee.
    #[arg(long, default_value = "")]
    pub assignee: String,
    /// Who the linked task is waiting on.
    #[arg(long, default_value = "")]
    pub waiting_on: String,
    /// ID of the linked task's handoff target.
    #[arg(long, default_value = "")]
    pub handoff_to: String,
    /// Notes for the linked task.
    #[arg(long, default_value = "")]
    pub notes: String,
    /// Stable request key; reuse only with the same content.
    #[arg(long, default_value = "")]
    pub idempotency_key: String,
}

#[derive(Debug, Args)]
pub struct ReplyArgs {
    /// Event ID of the message to reply to.
    pub reply_to: String,
    /// Message text.
    pub text: String,
    /// Target Group ID; omit to use the current Group.
    #[arg(long = "group")]
    pub group_id: Option<String>,
    /// Sender identity; defaults to CCCC_ACTOR_ID, then user.
    #[arg(long)]
    pub by: Option<String>,
    /// Reply recipients: agent IDs/selectors or user; omit to retain the original audience.
    #[arg(long = "to")]
    pub recipients: Vec<String>,
    #[arg(long)]
    /// Visible perspective accompanying this reply.
    pub insight: Option<String>,
    #[arg(long)]
    /// Stable retry key for this reply.
    pub idempotency_key: Option<String>,
    #[arg(long, default_value = "send", value_parser = ["send", "mail"])]
    /// Reply delivery mode. Mail is available only for agent recipients.
    pub mode: String,
}

#[derive(Debug, Args)]
pub struct DeliverArgs {
    /// Event ID of the message.
    pub event_id: String,
    /// Target Group ID; omit to use the current Group.
    #[arg(long = "group")]
    pub group_id: Option<String>,
    /// Sender identity; defaults to CCCC_ACTOR_ID, then user.
    #[arg(long)]
    pub by: Option<String>,
    /// Recipient agent IDs to deliver to; repeat for multiple agents.
    #[arg(long = "to", required = true)]
    pub actor_ids: Vec<String>,
    /// Explicitly allow redelivery when a previous attempt may already have arrived.
    #[arg(long)]
    pub force_ambiguous: bool,
}

#[derive(Debug, Args)]
pub struct CancelReplyArgs {
    /// Event ID of the message.
    pub event_id: String,
    /// Target Group ID; omit to use the current Group.
    #[arg(long = "group")]
    pub group_id: Option<String>,
    /// Sender identity; defaults to CCCC_ACTOR_ID, then user.
    #[arg(long)]
    pub by: Option<String>,
}

#[derive(Debug, Args)]
pub struct TailArgs {
    /// Target Group ID; omit to use the current Group.
    #[arg(long = "group")]
    pub group_id: Option<String>,
    /// Maximum number of items to return.
    #[arg(short = 'n', long = "lines", alias = "limit", default_value_t = 50)]
    pub limit: u64,
    /// Keep following new entries until interrupted.
    #[arg(short = 'f', long)]
    pub follow: bool,
}

#[derive(Debug, Args)]
pub struct InboxSummaryArgs {
    /// Target Group ID; omit to use the current Group.
    #[arg(long = "group")]
    pub group_id: Option<String>,
    /// Inclusive original-Mail timestamp boundary (RFC3339, not in the future).
    #[arg(long)]
    pub cutoff: String,
    /// Author identity: user or the Group's Foreman.
    #[arg(long, default_value = "user")]
    pub by: String,
}

#[derive(Debug, Args)]
pub struct InboxArgs {
    /// Target Group ID; omit to use the current Group.
    #[arg(long = "group")]
    pub group_id: Option<String>,
    /// Agent ID within the Group.
    #[arg(long)]
    pub actor_id: String,
    /// Maximum number of items to return.
    #[arg(long, default_value_t = 50)]
    pub limit: u64,
    /// Author identity: user or an agent ID.
    #[arg(long, default_value = "user")]
    pub by: String,
}

#[derive(Debug, Args)]
pub struct LedgerArgs {
    #[command(subcommand)]
    pub action: LedgerAction,
}

#[derive(Debug, Args)]
pub struct SearchArgs {
    /// Target Group ID; omit to use the current Group.
    #[arg(long = "group")]
    pub group_id: Option<String>,
    /// Exact sender identity stored on the event.
    #[arg(long)]
    pub by: Option<String>,
    /// Sender identity to include; repeat to match any one of them.
    #[arg(long = "by-any")]
    pub by_any: Vec<String>,
    /// Exact recipient identity stored in the event's recipient list.
    #[arg(long)]
    pub to: Option<String>,
    /// Inclusive RFC3339 lower bound on event time.
    #[arg(long, value_name = "RFC3339")]
    pub since: Option<String>,
    /// Inclusive RFC3339 upper bound on event time.
    #[arg(long, value_name = "RFC3339")]
    pub until: Option<String>,
    /// Event kind to include: all, chat, notify, or messages (chat and notify together).
    #[arg(long, default_value = "all", value_parser = ["all", "chat", "notify", "messages"])]
    pub kind: String,
    /// Words that must all appear, ignoring case, in what a reader sees: message text,
    /// sender perspective, attachment names and linked tasks, or a notice's kind, target,
    /// title and message. Other events never match a non-empty query.
    #[arg(short = 'q', long = "query", alias = "q")]
    pub query: Option<String>,
    /// Exclusive event ID to search before.
    #[arg(long)]
    pub before: Option<String>,
    /// Exclusive event ID to search after.
    #[arg(long)]
    pub after: Option<String>,
    /// Maximum number of matching events to return; the daemon clamps to 1-200.
    #[arg(short = 'n', long = "limit", default_value_t = 50)]
    pub limit: u64,
    /// Include reply and delivery status on matching messages.
    #[arg(long)]
    pub with_obligation_status: bool,
}

#[derive(Debug, Subcommand)]
pub enum LedgerAction {
    /// Search the ledger with sender, recipient, time, kind, text and cursor filters.
    Search(SearchArgs),
    /// Record a snapshot of the Group's ledger with counts and a hash.
    Snapshot {
        /// Target Group ID; omit to use the current Group.
        #[arg(long = "group")]
        group_id: Option<String>,
        /// Author identity: user or an agent ID.
        #[arg(long, default_value = "user")]
        by: String,
        /// Reason recorded with this ledger operation.
        #[arg(long, default_value = "manual")]
        reason: String,
    },
    /// Snapshot and rotate the active ledger into a retained segment.
    Compact {
        /// Target Group ID; omit to use the current Group.
        #[arg(long = "group")]
        group_id: Option<String>,
        /// Author identity: user or an agent ID.
        #[arg(long, default_value = "user")]
        by: String,
        /// Reason recorded with this ledger operation.
        #[arg(long, default_value = "manual")]
        reason: String,
        /// Accepted for compatibility; the current daemon does not use this flag.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Args)]
pub struct ConnectArgs {
    #[arg(long = "group")]
    /// Your local Group; defaults to the current session's Group or active Group.
    pub group_id: Option<String>,
    /// Sender identity; defaults to CCCC_ACTOR_ID, then user.
    #[arg(long)]
    pub by: Option<String>,
    #[arg(long)]
    /// Remote instance from the directory. Omit to list accessible connections.
    pub instance: Option<String>,
    #[arg(long, requires = "instance")]
    /// Exact remote Group; required for a Group-scoped connection.
    pub target_group: Option<String>,
    /// Directory cursor returned by the previous page.
    #[arg(long, requires = "instance")]
    pub after: Option<String>,
    /// Maximum number of items to return.
    #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=64))]
    pub limit: u32,
}
